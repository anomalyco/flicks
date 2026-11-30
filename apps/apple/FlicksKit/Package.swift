// swift-tools-version: 6.2
// The Flicks protocol client for Apple platforms: device key, pairing, signed requests, the pinned
// TLS rule, the catalog and the merged library. Pure Swift (CryptoKit, Security, Foundation), so
// `swift test` runs it on macOS against a real `flicks serve`.
import PackageDescription

let package = Package(
    name: "FlicksKit",
    platforms: [.iOS(.v26), .macOS(.v26)],
    products: [.library(name: "FlicksKit", targets: ["FlicksKit"])],
    targets: [
        .target(name: "FlicksKit"),
        .testTarget(name: "FlicksKitTests", dependencies: ["FlicksKit"]),
    ]
)
