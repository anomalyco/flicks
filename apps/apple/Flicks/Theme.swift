import SwiftUI

/// Every color, font and size the app uses. Fonts are the system's SF Pro (and SF Pro Rounded for
/// numbers), so the app builds anywhere with no font licence to carry.
enum Theme {
    /// The flat dark window behind everything.
    static let background = Color(red: 12 / 255, green: 13 / 255, blue: 16 / 255)
    /// Empty artwork while it loads.
    static let placeholder = Color.white.opacity(0.06)
    static let hairline = Color.white.opacity(0.09)
    static let primary = Color.white
    static let secondary = Color.white.opacity(0.62)
    static let tertiary = Color.white.opacity(0.4)

    /// The brand mark's three frames.
    static let violet = Color(red: 0x5A / 255, green: 0x3F / 255, blue: 0xE0 / 255)
    static let orchid = Color(red: 0xA4 / 255, green: 0x4B / 255, blue: 0xD8 / 255)
    static let coral = Color(red: 0xFF / 255, green: 0x6B / 255, blue: 0x7A / 255)
    static let accent = orchid

    /// Watched-progress bars.
    static let progress = Color.white
    static let progressTrack = Color.white.opacity(0.22)

    enum Radius {
        static let poster: CGFloat = 8
        static let still: CGFloat = 10
        static let hero: CGFloat = 0
    }

    enum Font {
        static let screenTitle = SwiftUI.Font.system(.largeTitle, design: .default, weight: .bold)
        static let display = SwiftUI.Font.system(size: 34, weight: .heavy, design: .default)
        static let displayLarge = SwiftUI.Font.system(size: 48, weight: .heavy, design: .default)
        static let shelf = SwiftUI.Font.system(.title3, design: .default, weight: .bold)
        static let headline = SwiftUI.Font.system(.headline, design: .default, weight: .semibold)
        static let body = SwiftUI.Font.system(.body, design: .default)
        static let callout = SwiftUI.Font.system(.callout, design: .default)
        static let itemTitle = SwiftUI.Font.system(.footnote, design: .default, weight: .medium)
        static let caption = SwiftUI.Font.system(.caption, design: .default)
        static let badge = SwiftUI.Font.system(.caption2, design: .rounded, weight: .semibold)
        static let time = SwiftUI.Font.system(.caption, design: .rounded, weight: .medium).monospacedDigit()
        static let button = SwiftUI.Font.system(.body, design: .default, weight: .semibold)
    }

    enum Motion {
        static let snappy = Animation.snappy(duration: 0.28)
        static let smooth = Animation.smooth(duration: 0.35)
        static let press = Animation.interactiveSpring(response: 0.22, dampingFraction: 0.82)
    }
}

/// Artwork that dims and shrinks slightly while pressed, on a quick spring.
struct PressableStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.965 : 1)
            .opacity(configuration.isPressed ? 0.85 : 1)
            .animation(Theme.Motion.press, value: configuration.isPressed)
    }
}

extension Duration {
    var milliseconds: Int64 { components.seconds * 1000 + components.attoseconds / 1_000_000_000_000_000 }
}

enum Format {
    /// `1:02:03` or `12:03`.
    static func clock(_ seconds: Double) -> String {
        guard seconds.isFinite, seconds >= 0 else { return "--:--" }
        let s = Int(seconds.rounded(.down))
        return s >= 3600 ? String(format: "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60) : String(format: "%d:%02d", s / 60, s % 60)
    }

    /// `48 min` or `1 hr 52 min`.
    static func runtime(ms: UInt64?) -> String? {
        guard let ms, ms > 0 else { return nil }
        let minutes = Int((Double(ms) / 60_000).rounded())
        return minutes >= 60 ? "\(minutes / 60) hr \(minutes % 60) min" : "\(minutes) min"
    }

    static func bytes(_ count: UInt64) -> String {
        ByteCountFormatter.string(fromByteCount: Int64(clamping: count), countStyle: .file)
    }
}
