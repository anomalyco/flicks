import CryptoKit
import Foundation
import Security

/// This device's P-256 signing key. Public keys travel SEC1-compressed (33 bytes), signatures as
/// `r ‖ s` (64 bytes), exactly as `flicks_client::keys` makes them.
public struct DeviceIdentity: Sendable {
    public let privateKey: P256.Signing.PrivateKey

    public init(privateKey: P256.Signing.PrivateKey = .init()) {
        self.privateKey = privateKey
    }

    /// The 33-byte compressed public key.
    public var publicKey: Data { privateKey.publicKey.compressedRepresentation }

    /// The public key as base64url, as servers list it.
    public var publicKeyText: String { Base64URL.encode(publicKey) }

    /// Signs `message` (ECDSA P-256 over SHA-256) and returns the 64-byte `r ‖ s` signature.
    public func sign(_ message: Data) throws -> Data {
        try privateKey.signature(for: message).rawRepresentation
    }

    /// Loads the device key from the Keychain, creating and storing one on first use. The raw
    /// 32-byte scalar is kept this-device-only, readable after first unlock (so downloads and
    /// progress sync work in the background).
    public static func keychain(service: String = "flicks.device-key") throws -> DeviceIdentity {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: "device",
            kSecUseDataProtectionKeychain as String: true,
        ]
        var result: CFTypeRef?
        var status = SecItemCopyMatching(query.merging([kSecReturnData as String: true]) { $1 } as CFDictionary, &result)
        if status == errSecSuccess, let data = result as? Data,
           let key = try? P256.Signing.PrivateKey(rawRepresentation: data) {
            return DeviceIdentity(privateKey: key)
        }
        let identity = DeviceIdentity()
        SecItemDelete(query as CFDictionary)
        var add = query
        add[kSecValueData as String] = identity.privateKey.rawRepresentation
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        status = SecItemAdd(add as CFDictionary, nil)
        guard status == errSecSuccess else { throw FlicksError.keychain(status) }
        return identity
    }
}

public enum ServerKey {
    /// Parses a 33-byte compressed server key.
    public static func parse(_ bytes: Data) -> P256.Signing.PublicKey? {
        guard bytes.count == 33 else { return nil }
        return try? P256.Signing.PublicKey(compressedRepresentation: bytes)
    }

    /// Checks a 64-byte `r ‖ s` signature.
    public static func verify(_ key: P256.Signing.PublicKey, _ message: Data, signature: Data) -> Bool {
        guard signature.count == 64, let sig = try? P256.Signing.ECDSASignature(rawRepresentation: signature) else {
            return false
        }
        return key.isValidSignature(sig, for: message)
    }
}
