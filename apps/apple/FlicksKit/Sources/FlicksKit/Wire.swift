import CryptoKit
import Foundation

/// Unpadded base64url, the text form of every key, code, nonce and signature
/// (crates/client/src/keys.rs).
public enum Base64URL {
    public static func encode(_ bytes: some DataProtocol) -> String {
        Data(bytes).base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }

    /// Decodes unpadded base64url, refusing input longer than `max` decoded bytes.
    public static func decode(_ text: String, max: Int) -> Data? {
        let count = text.utf8.count
        guard count % 4 != 1, count * 3 / 4 <= max else { return nil }
        guard text.utf8.allSatisfy({ $0.isBase64URL }) else { return nil }
        var standard = text.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        standard += String(repeating: "=", count: (4 - count % 4) % 4)
        return Data(base64Encoded: standard)
    }
}

private extension UInt8 {
    var isBase64URL: Bool {
        (0x30...0x39).contains(self) || (0x41...0x5A).contains(self) || (0x61...0x7A).contains(self)
            || self == 0x2D || self == 0x5F
    }
}

/// A signed message: `label\0`, then fields. Variable-length fields carry their length as a
/// big-endian u32 (`lp(x)`); fixed ones (hashes, integers, nonces) go in as is.
public struct SignedMessage: Sendable {
    public private(set) var bytes: Data

    public init(_ label: String) {
        bytes = Data(label.utf8)
        bytes.append(0)
    }

    public func field(_ value: some DataProtocol) -> SignedMessage {
        var copy = self
        let length = UInt32(clamping: value.count)
        copy.bytes.append(contentsOf: withUnsafeBytes(of: length.bigEndian) { Array($0) })
        copy.bytes.append(contentsOf: value)
        return copy
    }

    public func field(_ text: String) -> SignedMessage { field(Data(text.utf8)) }

    public func fixed(_ value: some DataProtocol) -> SignedMessage {
        var copy = self
        copy.bytes.append(contentsOf: value)
        return copy
    }
}

extension UInt64 {
    var bigEndianBytes: Data { withUnsafeBytes(of: bigEndian) { Data($0) } }
}

/// Cryptographically random bytes from the system source.
public func randomBytes(_ count: Int) -> Data {
    var generator = SystemRandomNumberGenerator()
    return Data((0..<count).map { _ in UInt8.random(in: .min ... .max, using: &generator) })
}
