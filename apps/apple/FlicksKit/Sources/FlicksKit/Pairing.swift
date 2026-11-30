import CryptoKit
import Foundation

/// A parsed pairing link: `flicks://pair?key=<server key>&code=<code>&addr=<host:port>…`
/// (crates/client/src/pair.rs, `parse_link`).
public struct PairLink: Sendable, Equatable {
    public let serverKey: Data
    public let code: Data
    public var addrs: [String]

    public static let codeLength = 16

    public init?(_ text: String) {
        let link = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard link.hasPrefix("flicks://pair?") else { return nil }
        var key: Data?
        var code: Data?
        var addrs: [String] = []
        for pair in link.dropFirst("flicks://pair?".count).split(separator: "&", omittingEmptySubsequences: false).prefix(64) {
            guard let eq = pair.firstIndex(of: "=") else { return nil }
            let name = pair[..<eq]
            let value = String(pair[pair.index(after: eq)...])
            switch name {
            case "key": key = Base64URL.decode(value, max: 33).flatMap { ServerKey.parse($0) != nil ? $0 : nil }
            case "code": code = Base64URL.decode(value, max: Self.codeLength).flatMap { $0.count == Self.codeLength ? $0 : nil }
            case "addr":
                guard Address.isValid(value) else { return nil }
                addrs.append(value)
            default: break
            }
        }
        guard let key, let code, !addrs.isEmpty else { return nil }
        serverKey = key
        self.code = code
        self.addrs = addrs
    }
}

public enum Address {
    /// A `host:port` address (IPv6 bracketed), as `flicks_client::pair::valid_addr` takes it.
    public static func isValid(_ addr: String) -> Bool {
        guard let colon = addr.lastIndex(of: ":") else { return false }
        let host = addr[..<colon]
        let port = addr[addr.index(after: colon)...]
        guard addr.utf8.count <= 256, !host.isEmpty, UInt16(port) != nil else { return false }
        if host.contains(":") {
            guard host.hasPrefix("["), host.hasSuffix("]"), IPv6Literal.isValid(String(host.dropFirst().dropLast())) else {
                return false
            }
        }
        let banned: Set<Character> = ["&", "=", "#", "/", "?", "'"]
        return !addr.contains { $0.isWhitespace || $0.unicodeScalars.contains { $0.properties.generalCategory == .control } || banned.contains($0) }
    }

    /// Turns what a person typed (`nas.local`, `nas:7686`, `https://flicks.example.com`) into
    /// `host:port`, or nil.
    public static func normalize(_ input: String) -> String? {
        let text = input.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.contains("://") {
            guard let url = URL(string: text), let host = url.host(percentEncoded: false), !host.isEmpty else { return nil }
            let bracketed = host.contains(":") ? "[\(host)]" : host
            let addr = "\(bracketed):\(url.port ?? (url.scheme == "http" ? 80 : 443))"
            return isValid(addr) ? addr : nil
        }
        if isValid(text) { return text }
        let bracketed = text.contains(":") && !text.hasPrefix("[") ? "[\(text)]" : text
        return isValid("\(bracketed):7686") ? "\(bracketed):7686" : nil
    }

    /// Host and port, IPv6 brackets kept for URLs.
    static func split(_ addr: String) -> (host: String, port: String)? {
        guard let colon = addr.lastIndex(of: ":") else { return nil }
        return (String(addr[..<colon]), String(addr[addr.index(after: colon)...]))
    }

    /// The bare host, brackets removed.
    public static func host(_ addr: String) -> String {
        guard let host = split(addr)?.host else { return addr }
        return host.hasPrefix("[") ? String(host.dropFirst().dropLast()) : host
    }

    /// Whether the host is an IP literal (where only the pinned certificate is trusted).
    public static func isIP(_ addr: String) -> Bool { isIPHost(host(addr)) }

    public static func isIPHost(_ host: String) -> Bool {
        let parts = host.split(separator: ".", omittingEmptySubsequences: false)
        return IPv6Literal.isValid(host) || parts.count == 4 && parts.allSatisfy { UInt8($0) != nil }
    }
}

enum IPv6Literal {
    static func isValid(_ text: String) -> Bool {
        var addr = in6_addr()
        return text.withCString { inet_pton(AF_INET6, $0, &addr) } == 1
    }
}

/// The device's side of pairing (crates/client/src/pair.rs):
///
/// ```text
/// transcript = "flicks-pair-v1\0" ‖ lp(server key) ‖ lp(device key) ‖ lp(device name)
/// proof      = HMAC-SHA256(HKDF-SHA256(salt = "flicks pair v1" ‖ server key, ikm = code), transcript)
/// signature  = Sign(device key, "flicks-pair-req-v1\0" ‖ lp(transcript) ‖ proof)
/// reply      = Sign(server key, "flicks-pair-ok-v1\0" ‖ lp(transcript) ‖ lp(user) ‖ admin (1 byte))
/// ```
public enum Pairing {
    public struct Request: Codable, Sendable {
        public let key: String
        public let name: String
        public let proof: String
        public let signature: String
    }

    public struct Reply: Codable, Sendable {
        public let user: String
        public let admin: Bool
        public let signature: String
    }

    /// A user, device or server name: 1 to 64 bytes, no control characters, no surrounding spaces.
    public static func isValidName(_ name: String) -> Bool {
        !name.isEmpty && name.utf8.count <= 64 && name.trimmingCharacters(in: .whitespaces) == name
            && !name.unicodeScalars.contains { $0.properties.generalCategory == .control }
    }

    public static func transcript(serverKey: Data, deviceKey: Data, name: String) -> Data {
        SignedMessage("flicks-pair-v1").field(serverKey).field(deviceKey).field(name).bytes
    }

    public static func proof(serverKey: Data, code: Data, transcript: Data) -> Data {
        let key = HKDF<SHA256>.deriveKey(
            inputKeyMaterial: SymmetricKey(data: code),
            salt: Data("flicks pair v1".utf8) + serverKey,
            info: Data(),
            outputByteCount: 32
        )
        return Data(HMAC<SHA256>.authenticationCode(for: transcript, using: key))
    }

    public static func requestMessage(transcript: Data, proof: Data) -> Data {
        SignedMessage("flicks-pair-req-v1").field(transcript).fixed(proof).bytes
    }

    public static func okMessage(transcript: Data, user: String, admin: Bool) -> Data {
        SignedMessage("flicks-pair-ok-v1").field(transcript).field(user).fixed([admin ? 1 : 0]).bytes
    }

    public static func request(device: DeviceIdentity, serverKey: Data, code: Data, name: String) throws -> Request {
        let transcript = transcript(serverKey: serverKey, deviceKey: device.publicKey, name: name)
        let proof = proof(serverKey: serverKey, code: code, transcript: transcript)
        let signature = try device.sign(requestMessage(transcript: transcript, proof: proof))
        return Request(
            key: device.publicKeyText, name: name, proof: Base64URL.encode(proof), signature: Base64URL.encode(signature)
        )
    }

    /// Whether a reply, its user and admin flag included, was signed by the server for this transcript.
    public static func verify(reply: Reply, serverKey: P256.Signing.PublicKey, transcript: Data) -> Bool {
        guard let signature = Base64URL.decode(reply.signature, max: 64) else { return false }
        return ServerKey.verify(serverKey, okMessage(transcript: transcript, user: reply.user, admin: reply.admin), signature: signature)
    }

    /// What `/info?probe=` signs: `"flicks-info-v1\0" ‖ lp(nonce) ‖ lp(name)`.
    public static func infoMessage(probe: Data, name: String) -> Data {
        SignedMessage("flicks-info-v1").field(probe).field(name).bytes
    }
}

/// Signed requests (crates/client/src/auth.rs):
///
/// ```text
/// "flicks-req-v1\0" ‖ lp(server key) ‖ lp(method) ‖ lp(path and query) ‖ lp(Range)
///   ‖ SHA-256(body) ‖ timestamp (u64 BE) ‖ nonce (16 bytes)
/// ```
public enum RequestSigning {
    public static let nonceLength = 16

    public static func message(
        serverKey: Data, method: String, pathAndQuery: String, range: String, body: Data, timestamp: UInt64, nonce: Data
    ) -> Data {
        SignedMessage("flicks-req-v1")
            .field(serverKey)
            .field(method)
            .field(pathAndQuery)
            .field(range)
            .fixed(Data(SHA256.hash(data: body)))
            .fixed(timestamp.bigEndianBytes)
            .fixed(nonce)
            .bytes
    }

    /// `Flicks <device key> <timestamp> <nonce> <signature>`.
    public static func authorization(
        device: DeviceIdentity, serverKey: Data, method: String, pathAndQuery: String, range: String = "",
        body: Data = Data(), timestamp: UInt64 = UInt64(Date().timeIntervalSince1970),
        nonce: Data = randomBytes(RequestSigning.nonceLength)
    ) throws -> String {
        let message = message(
            serverKey: serverKey, method: method, pathAndQuery: pathAndQuery, range: range, body: body,
            timestamp: timestamp, nonce: nonce
        )
        let signature = try device.sign(message)
        return "Flicks \(device.publicKeyText) \(timestamp) \(Base64URL.encode(nonce)) \(Base64URL.encode(signature))"
    }
}
