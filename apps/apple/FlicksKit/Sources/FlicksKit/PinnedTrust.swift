import CryptoKit
import Foundation
import Security
import Synchronization

/// The TLS rule (crates/client/src/net.rs): a certificate for the server's own key is always
/// accepted, at any address; otherwise only a DNS name with a certificate valid under the system
/// roots (a tunnel or reverse proxy, where the signed `/info` probe then checks the server behind
/// it). IP addresses never fall back to the system roots.
public final class PinnedTrust: NSObject, URLSessionDelegate, URLSessionTaskDelegate, Sendable {
    /// The server key as an uncompressed X9.63 point, which is what Security exports.
    let pinned: Data
    /// Hosts that presented the pinned certificate: AVPlayer can't reach those directly.
    private let pinnedHosts = Mutex<Set<String>>([])

    public init(serverKey: P256.Signing.PublicKey) {
        pinned = serverKey.x963Representation
    }

    public func presentedPinnedCertificate(host: String) -> Bool {
        pinnedHosts.withLock { $0.contains(host) }
    }

    public func urlSession(
        _ session: URLSession, didReceive challenge: URLAuthenticationChallenge
    ) async -> (URLSession.AuthChallengeDisposition, URLCredential?) {
        decide(challenge)
    }

    public func urlSession(
        _ session: URLSession, task: URLSessionTask, didReceive challenge: URLAuthenticationChallenge
    ) async -> (URLSession.AuthChallengeDisposition, URLCredential?) {
        decide(challenge)
    }

    private func decide(_ challenge: URLAuthenticationChallenge) -> (URLSession.AuthChallengeDisposition, URLCredential?) {
        guard challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust,
              let trust = challenge.protectionSpace.serverTrust
        else { return (.performDefaultHandling, nil) }
        let host = challenge.protectionSpace.host
        if let leaf = (SecTrustCopyCertificateChain(trust) as? [SecCertificate])?.first,
           let key = SecCertificateCopyKey(leaf),
           let point = SecKeyCopyExternalRepresentation(key, nil) as Data?,
           point == pinned {
            pinnedHosts.withLock { _ = $0.insert(host) }
            return (.useCredential, URLCredential(trust: trust))
        }
        if Address.isIPHost(host) {
            return (.cancelAuthenticationChallenge, nil)
        }
        return (.performDefaultHandling, nil)
    }
}
