import CryptoKit
import Foundation
import Testing
@testable import FlicksKit

@Suite struct WireFormat {
    @Test func base64URLIsUnpaddedAndBounded() {
        let bytes = Data([0xFB, 0xFF, 0xBF, 0x00, 0x01])
        let text = Base64URL.encode(bytes)
        #expect(text == "-_-_AAE")
        #expect(Base64URL.decode(text, max: 5) == bytes)
        #expect(Base64URL.decode(text, max: 4) == nil)
        #expect(Base64URL.decode("ab+c", max: 8) == nil)
        #expect(Base64URL.decode("abcde", max: 8) == nil)
    }

    @Test func messagesAreLabelledAndLengthPrefixed() {
        let message = SignedMessage("flicks-x-v1").field(Data([1, 2])).fixed(Data([9])).bytes
        #expect(message == Data("flicks-x-v1".utf8) + Data([0, 0, 0, 0, 2, 1, 2, 9]))
    }

    @Test func requestMessageMatchesTheRustLayout() {
        let server = Data(repeating: 2, count: 33)
        let nonce = Data(repeating: 7, count: 16)
        let message = RequestSigning.message(
            serverKey: server, method: "GET", pathAndQuery: "/x?y=1", range: "", body: Data(), timestamp: 1_800_000_000,
            nonce: nonce
        )
        var expected = Data("flicks-req-v1".utf8) + Data([0])
        expected += Data([0, 0, 0, 33]) + server
        expected += Data([0, 0, 0, 3]) + Data("GET".utf8)
        expected += Data([0, 0, 0, 6]) + Data("/x?y=1".utf8)
        expected += Data([0, 0, 0, 0])
        expected += Data(SHA256.hash(data: Data()))
        expected += Data([0, 0, 0, 0, 0x6B, 0x49, 0xD2, 0x00]) + nonce
        #expect(message == expected)
    }

    @Test func signaturesVerifyWithTheCompressedKey() throws {
        let device = DeviceIdentity()
        #expect(device.publicKey.count == 33)
        let signature = try device.sign(Data("hello".utf8))
        #expect(signature.count == 64)
        let key = try #require(ServerKey.parse(device.publicKey))
        #expect(ServerKey.verify(key, Data("hello".utf8), signature: signature))
        #expect(!ServerKey.verify(key, Data("hellO".utf8), signature: signature))
    }

    @Test func pairingProofBindsTheDeviceKey() throws {
        let server = P256.Signing.PrivateKey()
        let serverKey = server.publicKey.compressedRepresentation
        let code = Data(repeating: 7, count: 16)
        let device = DeviceIdentity()
        let request = try Pairing.request(device: device, serverKey: serverKey, code: code, name: "iPhone")
        let transcript = Pairing.transcript(serverKey: serverKey, deviceKey: device.publicKey, name: "iPhone")
        let proof = try #require(Base64URL.decode(request.proof, max: 32))
        #expect(proof == Pairing.proof(serverKey: serverKey, code: code, transcript: transcript))
        #expect(proof != Pairing.proof(serverKey: serverKey, code: Data(repeating: 8, count: 16), transcript: transcript))
        let ok = Pairing.okMessage(transcript: transcript, user: "ryan", admin: true)
        let reply = Pairing.Reply(
            user: "ryan", admin: true, signature: Base64URL.encode(try server.signature(for: ok).rawRepresentation)
        )
        #expect(Pairing.verify(reply: reply, serverKey: server.publicKey, transcript: transcript))
        let forged = Pairing.Reply(user: "ryan", admin: false, signature: reply.signature)
        #expect(!Pairing.verify(reply: forged, serverKey: server.publicKey, transcript: transcript))
    }

    @Test func linksParseLikeTheRustParser() throws {
        let key = Base64URL.encode(P256.Signing.PrivateKey().publicKey.compressedRepresentation)
        let code = Base64URL.encode(Data(repeating: 3, count: 16))
        let link = try #require(PairLink("flicks://pair?key=\(key)&code=\(code)&addr=192.168.1.5:7686&addr=[fd7a::1]:7686&addr=nas.ts.net:7686"))
        #expect(link.addrs == ["192.168.1.5:7686", "[fd7a::1]:7686", "nas.ts.net:7686"])
        #expect(PairLink("flicks://pair?key=\(key)&code=\(code)") == nil)
        #expect(PairLink("flicks://pair?key=\(key)&code=\(code)&addr=host/path:443") == nil)
        for bad in ["", "nas", "nas:", ":7686", "nas:99999", "a b:1", "a&b=c:1", "a#b:1", "a'b:1", "fd7a::1:7686",
                    "[host:other]:443", "[::1:443", "::1]:443", "host:443/path"] {
            #expect(!Address.isValid(bad), "\(bad)")
        }
        #expect(Address.normalize("https://flicks.example.com") == "flicks.example.com:443")
        #expect(Address.normalize("nas.local") == "nas.local:7686")
        #expect(Address.normalize("10.0.0.2:9000") == "10.0.0.2:9000")
    }

    @Test func localFilenamesParse() {
        #expect(NameParser.parse("VisionQuest.2026.S01E02.Theseus.mp4") == ParsedName(title: "VisionQuest", year: 2026, season: 1, episode: 2, episodeTitle: "Theseus"))
        #expect(NameParser.parse("The Bear - 2x07 - Forks.mkv") == ParsedName(title: "The Bear", season: 2, episode: 7, episodeTitle: "Forks"))
        #expect(NameParser.parse("Severance.S02E01.1080p.WEB.mkv") == ParsedName(title: "Severance", season: 2, episode: 1))
        #expect(NameParser.parse("Arrival (2016).mov") == ParsedName(title: "Arrival", year: 2016))
        #expect(NameParser.parse("home video.mp4") == ParsedName(title: "home video"))
    }

    @Test func mergeJoinsServersAndKeepsNewestProgress() {
        func entry(_ id: Int64, _ title: String, tmdb: UInt64?, progress: Int64?) -> Entry {
            var item = Item(id: id, title: title, year: 2026, season: 1, episode: 2)
            item.tmdbId = tmdb
            item.tmdbMedia = tmdb.map { _ in "tv" }
            return Entry(item: item, progress: progress.map { PlaybackProgress(position: $0 * 1000, played: false, updatedAt: $0) })
        }
        let servers = [
            ServerRecord(key: "a", name: "A", addrs: [], user: "u", admin: false),
            ServerRecord(key: "b", name: "B", addrs: [], user: "u", admin: false),
        ]
        let titles = Merge.merge(
            servers: servers,
            catalogs: ["a": [entry(1, "Vision Quest", tmdb: 9, progress: 5)], "b": [entry(7, "VisionQuest", tmdb: nil, progress: 9)]],
            latencies: ["a": .milliseconds(3)]
        )
        #expect(titles.count == 1)
        #expect(titles.first?.sources.map(\.server) == ["a", "b"])
        #expect(titles.first?.progress?.updatedAt == 9)
        #expect(titles.first?.bestSource?.server == "a")
    }
}

/// End to end against a real `flicks serve` (apps/apple/scripts/live-test.sh starts one, opens a
/// pairing window and passes its link in FLICKS_PAIR_LINK). Skipped without it.
@Suite(.enabled(if: ProcessInfo.processInfo.environment["FLICKS_PAIR_LINK"] != nil))
struct LiveServer {
    @Test func pairsFetchesItemsArtworkAndHLS() async throws {
        let env = ProcessInfo.processInfo.environment
        let link = try #require(PairLink(env["FLICKS_PAIR_LINK"] ?? ""))
        let device = DeviceIdentity()
        let client = FlicksClient(device: device)

        // Pairing: the signed /info probe, the HKDF/HMAC proof and the server-signed reply.
        let connection = try await client.pair(link: link, deviceName: "Swift test")
        print("paired with \(connection.server.name) at \(connection.addr) as \(connection.server.user) (admin \(connection.server.admin)), probe \(connection.latency)")
        #expect(connection.needsLoopback)

        // Reconnecting races the saved addresses with a fresh probe.
        let again = try await client.connect(connection.server)
        #expect(again.addr == connection.addr)

        // Signed catalog.
        let entries = try await again.items()
        print("items: \(entries.count): " + entries.map { "\($0.item.title) S\($0.item.season ?? 0)E\($0.item.episode ?? 0)" }.joined(separator: ", "))
        #expect(!entries.isEmpty)
        let item = try #require(entries.first?.item)

        // Signed artwork.
        let names = entries.flatMap { [$0.item.still, $0.item.backdrop, $0.item.poster, $0.item.logo].compactMap { $0 } }
        if let name = names.first {
            let bytes = try await again.artwork(name)
            print("artwork \(name): \(bytes.count) bytes")
            #expect(bytes.count > 100)
        } else {
            Issue.record("the server has no artwork for any item yet")
        }

        // A signed Range read of the file.
        let (head, total) = try await again.read(file: item.id, start: 0, end: 1023)
        print("file \(item.id): first \(head.count) bytes of \(total ?? 0)")
        #expect(head.count == 1024)

        // HLS grant, then the tokenized playlist without a signature, as AVPlayer fetches it.
        let grant = try await again.hlsToken(item.id)
        print("hls: \(grant.url.prefix(40))… expires \(grant.expires)")
        #expect(grant.url.hasPrefix("/hls/\(item.id)/master.m3u8?token="))
        let (master, _) = try await again.send("GET", grant.url, signed: false)
        let playlist = String(decoding: master, as: UTF8.self)
        print("master.m3u8:\n\(playlist)")
        #expect(playlist.hasPrefix("#EXTM3U"))

        // PlaybackProgress round trip.
        let stored = try await again.putProgress(item.id, .now(position: 12_000, played: false))
        #expect(stored?.position == 12_000)

        // Admin edits: a category and tags survive in the catalog. TMDB search needs a key on the
        // server; without one it answers 503, which the app shows as is.
        #expect(again.server.admin)
        var patch = ItemPatch()
        patch.category = .set("Sci-Fi")
        patch.tags = ["marvel", "test"]
        let edited = try await again.patch(item: item.id, patch)
        #expect(edited.category == "Sci-Fi")
        #expect(edited.manualOverride == true)
        let listed = try await again.items().first { $0.item.id == item.id }?.item
        print("edited item \(item.id): category \(listed?.category ?? "-"), tags \(listed?.tags ?? []), manual \(listed?.manualOverride ?? false)")
        #expect(listed?.tags == ["marvel", "test"])
        do {
            let found = try await again.searchMatches("VisionQuest", media: "tv")
            print("tmdb search: \(found.count) candidates")
        } catch FlicksError.status(let code, let message) {
            print("tmdb search: \(code) \(message)")
            #expect(code == 503)
        }

        // A request signed by a device the server doesn't know is refused.
        let stranger = Connection(
            server: again.server, addr: again.addr, device: DeviceIdentity(), serverKey: again.serverKey,
            trust: again.trust, session: again.session, latency: again.latency
        )
        await #expect(throws: FlicksError.status(401, "Unauthorized")) { _ = try await stranger.items() }
    }
}
