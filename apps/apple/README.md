# Flicks for iPhone and iPad

A native SwiftUI app with Liquid Glass (iOS and iPadOS 26 and later): artwork-led browsing of every
paired Flicks server as one library, HLS streaming through AVPlayer, offline downloads, and local
files imported from Files or dropped on iPad.

| Path | What |
|---|---|
| `FlicksKit/` | The Flicks protocol in Swift (CryptoKit): device key, pairing, signed requests, the pinned TLS rule, catalog, merge |
| `Flicks/` | The app: `Model/` (library, artwork, loopback, downloads, local files), `Views/`, `Player/`, `Theme.swift` |
| `project.yml` | XcodeGen spec; the Xcode project isn't committed |
| `scripts/live-test.sh` | FlicksKit's tests against a real `flicks serve` |

```sh
cd apps/apple
xcodegen generate
xcodebuild -project Flicks.xcodeproj -scheme Flicks -destination 'generic/platform=iOS Simulator' build
(cd FlicksKit && swift test)                                    # protocol tests, no server
cargo build -p flicks-server && scripts/live-test.sh <media folder>  # against the Rust server
```

To pair a simulator with a local server, run `flicks pair --user <name> --addr 127.0.0.1:7686` and
open the printed link with `xcrun simctl openurl booted '<link>'`.

AVPlayer only trusts the system roots, so streams from a server reached at its own pinned
certificate go through a loopback on `127.0.0.1` inside the app; servers behind a real
certificate (a tunnel name) play directly, which also keeps AirPlay working.
