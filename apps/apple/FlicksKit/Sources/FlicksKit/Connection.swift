import CryptoKit
import Foundation

/// A server reached at one address that proved it holds the server key (`flicks_client::Connection`).
public struct Connection: Sendable {
    public let server: ServerRecord
    /// The winning `host:port`.
    public let addr: String
    public let device: DeviceIdentity
    public let serverKey: Data
    public let trust: PinnedTrust
    public let session: URLSession
    /// How long the `/info` probe took.
    public let latency: Duration

    /// `https://host:port`.
    public var origin: String {
        addr.hasSuffix(":443") ? "https://\(addr.dropLast(4))" : "https://\(addr)"
    }

    /// Whether this address presented the server's own (self-signed) certificate, so AVPlayer,
    /// which only trusts the system roots, must reach it through the app.
    public var needsLoopback: Bool { trust.presentedPinnedCertificate(host: Address.host(addr)) || Address.isIP(addr) }

    public func url(_ pathAndQuery: String) -> URL? { URL(string: origin + pathAndQuery) }

    public func request(
        _ method: String, _ pathAndQuery: String, range: String? = nil, body: Data = Data(), signed: Bool = true,
        timeout: TimeInterval = 15
    ) throws -> URLRequest {
        guard let url = url(pathAndQuery) else { throw FlicksError.badAddress }
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: timeout)
        request.httpMethod = method
        if signed {
            request.setValue(
                try RequestSigning.authorization(
                    device: device, serverKey: serverKey, method: method, pathAndQuery: pathAndQuery, range: range ?? "",
                    body: body
                ),
                forHTTPHeaderField: "Authorization"
            )
        }
        if let range { request.setValue(range, forHTTPHeaderField: "Range") }
        if !body.isEmpty {
            request.httpBody = body
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        return request
    }

    public func send(
        _ method: String, _ pathAndQuery: String, range: String? = nil, body: Data = Data(), signed: Bool = true,
        timeout: TimeInterval = 15
    ) async throws -> (Data, HTTPURLResponse) {
        let request = try request(method, pathAndQuery, range: range, body: body, signed: signed, timeout: timeout)
        let (data, response) = try await session.data(for: request)
        guard let http = response as? HTTPURLResponse else { throw FlicksError.badResponse }
        guard (200..<300).contains(http.statusCode) else { throw Self.statusError(http, data) }
        return (data, http)
    }

    static func statusError(_ response: HTTPURLResponse, _ data: Data) -> FlicksError {
        struct Message: Decodable { let error: String }
        let message = (try? JSONDecoder().decode(Message.self, from: data))?.error
            ?? HTTPURLResponse.localizedString(forStatusCode: response.statusCode).capitalized
        return .status(response.statusCode, message)
    }

    /// A signed request with an optional JSON body, its answer decoded from JSON.
    public func call<T: Decodable>(
        _ method: String, _ pathAndQuery: String, body: (some Encodable)? = Optional<Int>.none
    ) async throws -> T {
        let data = try body.map { try JSON.encoder.encode($0) } ?? Data()
        let (reply, _) = try await send(method, pathAndQuery, body: data)
        do {
            return try JSON.decoder.decode(T.self, from: reply.isEmpty ? Data("null".utf8) : reply)
        } catch {
            throw FlicksError.badResponse
        }
    }

    /// Every item, 200 at a time.
    public func items() async throws -> [Entry] {
        var entries: [Entry] = []
        for page in 0..<10_000 {
            let batch: [Entry] = try await call("GET", "/items?limit=200&offset=\(page * 200)")
            entries += batch
            if batch.count < 200 { break }
        }
        return entries
    }

    /// The bytes of an artwork name (`w342-<id>.jpg`, `logo-w500-<id>.png`, a still) from `/artwork`.
    public func artwork(_ name: String) async throws -> Data {
        guard Self.isArtworkName(name) else { throw FlicksError.badResponse }
        return try await send("GET", "/artwork/\(name)").0
    }

    public static func isArtworkName(_ name: String) -> Bool {
        !name.isEmpty && name.utf8.count <= 80 && name.utf8.allSatisfy { $0 == 0x2D || $0 == 0x2E || $0.isASCIIAlnum }
    }

    /// A five-minute playlist grant for AVPlayer.
    public func hlsToken(_ item: Int64) async throws -> HLSGrant {
        try await call("POST", "/hls/\(item)/token")
    }

    /// Writes progress; the server keeps whichever is newer and answers with what it holds.
    @discardableResult
    public func putProgress(_ item: Int64, _ progress: PlaybackProgress) async throws -> PlaybackProgress? {
        try await call("PUT", "/progress/\(item)", body: progress)
    }

    /// Bytes `start...end` of a file (at most 8 MiB per request, like `Connection::read`).
    public func read(file: Int64, start: UInt64, end: UInt64) async throws -> (Data, total: UInt64?) {
        guard end >= start, end - start < 8 << 20 else { throw FlicksError.status(416, "ranges are 1 to 8 MiB") }
        let (data, response) = try await send("GET", "/files/\(file)", range: "bytes=\(start)-\(end)", timeout: 60)
        guard response.statusCode == 206, UInt64(data.count) <= end - start + 1 else { throw FlicksError.badResponse }
        let total = (response.value(forHTTPHeaderField: "Content-Range")?.split(separator: "/").last).flatMap { UInt64($0) }
        return (data, total)
    }

    /// TMDB candidates for Fix Match (admin devices). `media` is `movie`, `tv` or nil for both.
    public func searchMatches(_ query: String, media: String?, year: Int? = nil) async throws -> [MatchCandidate] {
        var allowed = CharacterSet.alphanumerics
        allowed.insert(charactersIn: "-._~")
        let q = query.addingPercentEncoding(withAllowedCharacters: allowed) ?? ""
        var path = "/admin/tmdb/search?q=\(q)&media=\(media ?? "all")"
        if let year { path += "&year=\(year)" }
        do {
            let reply: MatchResults = try await call("GET", path)
            return reply.results
        } catch FlicksError.status(404, _) {
            throw FlicksError.unsupported("\(server.name) doesn't support Fix Match yet. Update Flicks there.")
        }
    }

    /// Edits an item (admin devices) and returns it as the server now has it.
    @discardableResult
    public func patch(item: Int64, _ patch: ItemPatch) async throws -> Item {
        do {
            let reply: ItemReply = try await call("PATCH", "/admin/items/\(item)", body: patch)
            return reply.item
        } catch FlicksError.status(404, _) {
            throw FlicksError.unsupported("\(server.name) doesn't support editing items yet. Update Flicks there.")
        }
    }
}

extension UInt8 {
    var isASCIIAlnum: Bool { (0x30...0x39).contains(self) || (0x41...0x5A).contains(self) || (0x61...0x7A).contains(self) }
}

/// Reaching and pairing servers (`flicks_client::Client`): races addresses with the signed
/// `/info` probe and redeems pairing links.
public struct FlicksClient: Sendable {
    public let device: DeviceIdentity

    public init(device: DeviceIdentity) {
        self.device = device
    }

    private struct Info: Decodable {
        let key: String
        let name: String
        let signature: String
    }

    static func session(_ trust: PinnedTrust) -> URLSession {
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 15
        config.httpMaximumConnectionsPerHost = 6
        config.requestCachePolicy = .reloadIgnoringLocalCacheData
        config.tlsMinimumSupportedProtocolVersion = .TLSv13
        return URLSession(configuration: config, delegate: trust, delegateQueue: nil)
    }

    /// `GET /info?probe=<nonce>` at `addr`: the server's name, if the answer is signed by `serverKey`.
    static func probe(addr: String, serverKey: P256.Signing.PublicKey, session: URLSession) async throws -> String {
        let nonce = randomBytes(16)
        let origin = addr.hasSuffix(":443") ? "https://\(addr.dropLast(4))" : "https://\(addr)"
        guard let url = URL(string: "\(origin)/info?probe=\(Base64URL.encode(nonce))") else { throw FlicksError.badAddress }
        let (data, response) = try await session.data(for: URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 5))
        guard let http = response as? HTTPURLResponse else { throw FlicksError.badResponse }
        guard http.statusCode == 200 else { throw Connection.statusError(http, data) }
        guard let info = try? JSONDecoder().decode(Info.self, from: data) else { throw FlicksError.badResponse }
        let signed = Base64URL.decode(info.signature, max: 64).map {
            ServerKey.verify(serverKey, Pairing.infoMessage(probe: nonce, name: info.name), signature: $0)
        } ?? false
        guard info.key == Base64URL.encode(serverKey.compressedRepresentation), signed else { throw FlicksError.wrongServer }
        return Pairing.isValidName(info.name) ? info.name : Address.host(addr)
    }

    private enum Outcome: Sendable {
        case won(String, String, Duration)
        case failed(FlicksError)
        case headStart
    }

    /// The first address whose probe verifies, and the server's name. The first address gets a
    /// 250 ms head start; then the rest race alongside it.
    static func race(
        addrs: [String], serverKey: P256.Signing.PublicKey, session: URLSession
    ) async throws -> (addr: String, name: String, latency: Duration) {
        var rest = Array(addrs.prefix(64))
        guard !rest.isEmpty else { throw FlicksError.badAddress }
        let first = rest.removeFirst()
        let tried = rest.count + 1
        let clock = ContinuousClock()
        @Sendable func attempt(_ addr: String) async -> Outcome {
            let start = clock.now
            do {
                let name = try await probe(addr: addr, serverKey: serverKey, session: session)
                return .won(addr, name, clock.now - start)
            } catch let error as FlicksError {
                return .failed(error)
            } catch {
                return .failed(.unreachable(tried: 1, last: error.localizedDescription))
            }
        }
        let result: Result<(String, String, Duration), FlicksError> = await withTaskGroup(of: Outcome.self) { group in
            group.addTask { await attempt(first) }
            group.addTask {
                try? await Task.sleep(for: .milliseconds(250))
                return .headStart
            }
            var racing = false
            var last = FlicksError.badAddress
            for await outcome in group {
                switch outcome {
                case let .won(addr, name, latency):
                    group.cancelAll()
                    return .success((addr, name, latency))
                case let .failed(error):
                    if error.telling >= last.telling { last = error }
                case .headStart:
                    break
                }
                if !racing {
                    racing = true
                    for addr in rest { group.addTask { await attempt(addr) } }
                }
            }
            let detail: String = switch last {
            case let .unreachable(_, message): message
            default: last.localizedDescription
            }
            return .failure(.unreachable(tried: tried, last: detail))
        }
        let (addr, name, latency) = try result.get()
        return (addr, name, latency)
    }

    /// Pairs with the server a link names: races its addresses (`preferred` first), sends the
    /// code proof as `deviceName` to the first that proves it's that server, and checks the
    /// signed reply.
    public func pair(link: PairLink, deviceName: String, preferred: String? = nil) async throws -> Connection {
        guard let serverKey = ServerKey.parse(link.serverKey) else { throw FlicksError.badLink }
        let name = Pairing.isValidName(deviceName) ? deviceName : "Flicks device"
        var addrs = link.addrs
        if let preferred {
            addrs.removeAll { $0 == preferred }
            addrs.insert(preferred, at: 0)
        }
        let trust = PinnedTrust(serverKey: serverKey)
        let session = Self.session(trust)
        let won = try await Self.race(addrs: addrs, serverKey: serverKey, session: session)
        let request = try Pairing.request(device: device, serverKey: link.serverKey, code: link.code, name: name)
        let provisional = Connection(
            server: ServerRecord(key: Base64URL.encode(link.serverKey), name: won.name, addrs: addrs, user: "", admin: false),
            addr: won.addr, device: device, serverKey: link.serverKey, trust: trust, session: session, latency: won.latency
        )
        let (data, _) = try await provisional.send("POST", "/pair/redeem", body: JSONEncoder().encode(request), signed: false)
        guard let reply = try? JSONDecoder().decode(Pairing.Reply.self, from: data) else { throw FlicksError.badResponse }
        let transcript = Pairing.transcript(serverKey: link.serverKey, deviceKey: device.publicKey, name: name)
        guard Pairing.verify(reply: reply, serverKey: serverKey, transcript: transcript) else { throw FlicksError.wrongServer }
        addrs.removeAll { $0 == won.addr }
        addrs.insert(won.addr, at: 0)
        let record = ServerRecord(key: provisional.server.key, name: won.name, addrs: addrs, user: reply.user, admin: reply.admin)
        return Connection(
            server: record, addr: won.addr, device: device, serverKey: link.serverKey, trust: trust, session: session,
            latency: won.latency
        )
    }

    /// Races a saved server's addresses. The returned connection's `server` has the winning
    /// address first and its current name, to save if it changed.
    public func connect(_ server: ServerRecord) async throws -> Connection {
        guard let keyBytes = Base64URL.decode(server.key, max: 33), let serverKey = ServerKey.parse(keyBytes) else {
            throw FlicksError.badResponse
        }
        let trust = PinnedTrust(serverKey: serverKey)
        let session = Self.session(trust)
        let won = try await Self.race(addrs: server.addrs, serverKey: serverKey, session: session)
        var record = server
        record.name = won.name
        record.addrs.removeAll { $0 == won.addr }
        record.addrs.insert(won.addr, at: 0)
        return Connection(
            server: record, addr: won.addr, device: device, serverKey: keyBytes, trust: trust, session: session,
            latency: won.latency
        )
    }
}
