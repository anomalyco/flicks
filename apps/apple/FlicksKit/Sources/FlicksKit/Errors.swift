import Foundation

public enum FlicksError: Error, LocalizedError, Sendable, Equatable {
    case badLink
    case badAddress
    case badResponse
    case wrongServer
    case notPaired
    case unreachable(tried: Int, last: String)
    case status(Int, String)
    case keychain(OSStatus)
    case unsupported(String)

    public var errorDescription: String? {
        switch self {
        case .badLink: "That isn't a Flicks pairing link."
        case .badAddress: "That isn't a host:port address."
        case .badResponse: "The server answered with something unexpected."
        case .wrongServer: "That address isn't the server the link names."
        case .notPaired: "This device isn't paired with that server."
        case let .unreachable(tried, last):
            "Couldn't reach the server at any of its \(tried) address\(tried == 1 ? "" : "es") (\(last))."
        case let .status(code, message): "\(message) (\(code))"
        case let .keychain(status): "Couldn't use the Keychain (\(status))."
        case let .unsupported(what): what
        }
    }

    /// How much an error says about a server: an answer beats a refused handshake, which beats no
    /// connection at all, so a failed race reports the answer (`telling` in flicks_client).
    var telling: Int {
        switch self {
        case .wrongServer, .status, .badResponse: 2
        default: 0
        }
    }
}
