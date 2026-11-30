import FlicksKit
import SwiftUI

/// One piece of artwork at a fixed aspect: a flat placeholder until the image is decoded, then
/// the image with a short fade. Pixels are the long side to decode at.
struct ArtworkView: View {
    var name: String?
    var servers: [String]
    var aspect: CGFloat
    var pixels: Int = 700
    var radius: CGFloat = Theme.Radius.poster
    /// Shown on the placeholder when there's no artwork at all.
    var fallback: String?
    var contentMode: ContentMode = .fill

    @Environment(Library.self) private var library
    @State private var image: UIImage?

    var body: some View {
        Rectangle()
            .fill(Theme.placeholder)
            .aspectRatio(aspect, contentMode: .fit)
            .overlay {
                if let image {
                    Image(uiImage: image)
                        .resizable()
                        .aspectRatio(contentMode: contentMode)
                        .transition(.opacity)
                } else if name == nil, let fallback {
                    Text(fallback)
                        .font(Theme.Font.headline)
                        .foregroundStyle(Theme.tertiary)
                        .multilineTextAlignment(.center)
                        .lineLimit(3)
                        .padding(10)
                }
            }
            .clipShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
            .task(id: name) {
                guard let name else {
                    image = nil
                    return
                }
                if let cached = library.artwork.cached(name, pixels: pixels) {
                    image = cached
                    return
                }
                let loaded = await library.artwork.image(name, servers: servers, pixels: pixels)
                withAnimation(.easeOut(duration: 0.2)) { image = loaded }
            }
    }
}

/// A thin watched-progress bar: flat white on a translucent track.
struct ProgressBar: View {
    var fraction: Double
    var height: CGFloat = 3

    var body: some View {
        Capsule()
            .fill(Theme.progressTrack)
            .frame(height: height)
            .overlay(alignment: .leading) {
                GeometryReader { proxy in
                    Capsule().fill(Theme.progress).frame(width: max(height, proxy.size.width * min(1, max(0, fraction))))
                }
            }
            .accessibilityValue(Text("\(Int(fraction * 100)) percent watched"))
    }
}

extension Title {
    var servers: [String] { sources.map(\.server) }

    /// How far through it is, 0 to 1, or nil when not started (or finished).
    var fraction: Double? {
        guard let progress, !progress.played, progress.position > 0, let duration = item.durationMs, duration > 0 else { return nil }
        return min(1, Double(progress.position) / Double(duration))
    }

    var played: Bool { progress?.played == true }

    var wideArtwork: String? { item.still ?? item.backdrop }
    var heroArtwork: String? { item.backdrop ?? item.still }

    /// "S1 · E2" for an episode.
    var episodeLabel: String? {
        guard let season = item.season, let episode = item.episode else { return nil }
        return "S\(season) · E\(episode)"
    }

    /// "34 min left", or the runtime.
    var timeLabel: String? {
        if let fraction, let duration = item.durationMs {
            let left = UInt64(Double(duration) * (1 - fraction))
            return Format.runtime(ms: left).map { "\($0) left" }
        }
        return Format.runtime(ms: item.durationMs)
    }
}

extension Show {
    var servers: [String] { Array(Set(episodes.flatMap(\.servers))) }
    var poster: String? { episodes.lazy.compactMap(\.item.poster).first }
    var backdrop: String? { episodes.lazy.compactMap(\.item.backdrop).first ?? episodes.lazy.compactMap(\.item.still).first }
    var logo: String? { episodes.lazy.compactMap(\.item.logo).first }
    var overview: String? { episodes.lazy.compactMap(\.item.overview).first }
    var category: String? { episodes.lazy.compactMap(\.item.category).first }
    var tags: [String] { Array(Set(episodes.flatMap { $0.item.tags ?? [] })).sorted() }
    var subtitle: String {
        let seasons = seasons.count
        let count = episodes.count
        return seasons > 1 ? "\(seasons) Seasons" : "\(count) Episode\(count == 1 ? "" : "s")"
    }
}
