import FlicksKit
import Foundation
import Network
import Synchronization

/// AVPlayer trusts only the system roots, but a Flicks server reached directly presents its own
/// certificate (pinned to its key). This serves the tokenized HLS playlists and segments on
/// `127.0.0.1` and fetches each from the server over the pinned session, so streaming,
/// adaptive bitrate, PiP and hardware decode all stay native. Servers behind a real certificate
/// (a tunnel or proxy name) are played directly instead, which also keeps AirPlay working.
nonisolated final class LoopbackProxy: Sendable {
    private struct State {
        var listener: NWListener?
        var port: UInt16 = 0
        var routes: [String: Connection] = [:]
    }

    private let state = Mutex(State())
    private let queue = DispatchQueue(label: "flicks.loopback")

    /// The loopback URL for a path on this server (the HLS grant's `/hls/…?token=…`).
    func url(for connection: Connection, pathAndQuery: String) async throws -> URL {
        let port = try await start()
        let route = String(connection.server.key.unicodeScalars.filter { CharacterSet.alphanumerics.contains($0) }.prefix(16).map(Character.init))
        state.withLock { $0.routes[route] = connection }
        guard let url = URL(string: "http://127.0.0.1:\(port)/r/\(route)\(pathAndQuery)") else { throw FlicksError.badAddress }
        return url
    }

    private func start() async throws -> UInt16 {
        if let port = state.withLock({ $0.listener != nil ? $0.port : nil }), port != 0 { return port }
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = NWEndpoint.hostPort(host: "127.0.0.1", port: .any)
        let listener = try NWListener(using: parameters)
        listener.newConnectionHandler = { [weak self] connection in self?.accept(connection) }
        let port: UInt16 = try await withCheckedThrowingContinuation { continuation in
            let resumed = Mutex(false)
            listener.stateUpdateHandler = { state in
                let first = resumed.withLock { done in
                    defer { done = true }
                    return !done
                }
                switch state {
                case .ready where first: continuation.resume(returning: listener.port?.rawValue ?? 0)
                case let .failed(error) where first: continuation.resume(throwing: error)
                default: if first { resumed.withLock { $0 = false } }
                }
            }
            listener.start(queue: queue)
        }
        state.withLock {
            $0.listener = listener
            $0.port = port
        }
        return port
    }

    private func accept(_ connection: NWConnection) {
        connection.start(queue: queue)
        receiveHead(connection, buffer: Data())
    }

    /// Reads up to the end of the request head (16 KiB at most).
    private func receiveHead(_ connection: NWConnection, buffer: Data) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 16 << 10) { [weak self] data, _, complete, error in
            guard let self else { return connection.cancel() }
            var buffer = buffer
            if let data { buffer.append(data) }
            if let end = buffer.range(of: Data("\r\n\r\n".utf8)) {
                let head = String(decoding: buffer[..<end.lowerBound], as: UTF8.self)
                self.respond(connection, head: head)
            } else if complete || error != nil || buffer.count > 16 << 10 {
                connection.cancel()
            } else {
                self.receiveHead(connection, buffer: buffer)
            }
        }
    }

    private func respond(_ connection: NWConnection, head: String) {
        let requestLine = head.split(separator: "\r\n").first.map(String.init) ?? ""
        let parts = requestLine.split(separator: " ")
        guard parts.count == 3, parts[0] == "GET" || parts[0] == "HEAD" else {
            return send(connection, status: 405, type: nil, body: Data())
        }
        let target = String(parts[1])
        // /r/<route>/hls/<id>/<resource>?token=…
        let pieces = target.split(separator: "/", maxSplits: 2, omittingEmptySubsequences: true)
        guard pieces.count == 3, pieces[0] == "r", pieces[2].hasPrefix("hls/"),
              let upstream = state.withLock({ $0.routes[String(pieces[1])] })
        else { return send(connection, status: 404, type: nil, body: Data()) }
        let path = "/" + pieces[2]
        let isHead = parts[0] == "HEAD"
        Task {
            do {
                let (data, response) = try await upstream.send("GET", path, signed: false, timeout: 30)
                self.send(connection, status: response.statusCode, type: response.value(forHTTPHeaderField: "Content-Type"),
                          body: isHead ? Data() : data, length: data.count)
            } catch FlicksError.status(let code, _) {
                self.send(connection, status: code, type: nil, body: Data())
            } catch {
                self.send(connection, status: 502, type: nil, body: Data())
            }
        }
    }

    private func send(_ connection: NWConnection, status: Int, type: String?, body: Data, length: Int? = nil) {
        var head = "HTTP/1.1 \(status) \(HTTPURLResponse.localizedString(forStatusCode: status).capitalized)\r\n"
        if let type { head += "Content-Type: \(type)\r\n" }
        head += "Content-Length: \(length ?? body.count)\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
        connection.send(content: Data(head.utf8) + body, completion: .contentProcessed { _ in connection.cancel() })
    }
}
