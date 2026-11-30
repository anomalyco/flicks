import FlicksKit
import SwiftUI

/// A titled horizontal row of artwork that scrolls edge to edge and snaps to items.
struct Shelf<Content: View>: View {
    var title: String
    var count: Int?
    @ViewBuilder var content: Content
    @Environment(\.horizontalSizeClass) private var sizeClass

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .firstTextBaseline) {
                Text(title).font(Theme.Font.shelf)
                if let count {
                    Text("\(count)").font(Theme.Font.callout).foregroundStyle(Theme.tertiary)
                }
                Spacer()
            }
            .padding(.horizontal, margin)
            ScrollView(.horizontal) {
                LazyHStack(alignment: .top, spacing: sizeClass == .regular ? 18 : 12) { content }
                    .scrollTargetLayout()
            }
            .contentMargins(.horizontal, margin, for: .scrollContent)
            .scrollTargetBehavior(.viewAligned)
            .scrollIndicators(.hidden)
        }
    }

    private var margin: CGFloat { Metrics(regular: sizeClass == .regular).margin }
}

/// Sizes that follow the window width.
struct Metrics {
    var regular: Bool
    var posterWidth: CGFloat { regular ? 168 : 118 }
    var wideWidth: CGFloat { regular ? 340 : 272 }
    /// Matches the large navigation title's inset.
    var margin: CGFloat { regular ? 20 : 16 }
    var gridMinimum: CGFloat { regular ? 160 : 104 }
}

extension EnvironmentValues {
    @Entry var metrics = Metrics(regular: false)
    /// The namespace artwork zooms from into a detail view or the player.
    @Entry var zoomNamespace: Namespace.ID?
}

/// Ties a view to the zoom transition of whatever it opens.
struct ZoomSource: ViewModifier {
    var id: String
    @Environment(\.zoomNamespace) private var namespace

    func body(content: Content) -> some View {
        if let namespace {
            content.matchedTransitionSource(id: id, in: namespace) { $0.clipShape(RoundedRectangle(cornerRadius: Theme.Radius.still, style: .continuous)) }
        } else {
            content
        }
    }
}

extension View {
    func zoomSource(_ id: String) -> some View { modifier(ZoomSource(id: id)) }
}

/// Poster artwork with its title and a second line below, on the window background.
struct PosterCell: View {
    var name: String?
    var servers: [String]
    var title: String
    var subtitle: String?
    var fraction: Double?
    var width: CGFloat?

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ArtworkView(name: name, servers: servers, aspect: 2 / 3, pixels: 520, fallback: title)
                .overlay(alignment: .bottom) {
                    if let fraction { ProgressBar(fraction: fraction).padding(6) }
                }
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(Theme.Font.itemTitle).lineLimit(1)
                if let subtitle { Text(subtitle).font(Theme.Font.caption).foregroundStyle(Theme.secondary).lineLimit(1) }
            }
        }
        .frame(width: width)
        .contentShape(Rectangle())
    }
}

/// 16:9 artwork (an episode still or a backdrop) with its title and a second line below.
struct WideCell: View {
    var name: String?
    var servers: [String]
    var title: String
    var subtitle: String?
    var fraction: Double?
    var width: CGFloat?

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            ArtworkView(name: name, servers: servers, aspect: 16 / 9, pixels: 900, radius: Theme.Radius.still, fallback: title)
            if let fraction { ProgressBar(fraction: fraction) }
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(Theme.Font.itemTitle).lineLimit(1)
                if let subtitle { Text(subtitle).font(Theme.Font.caption).foregroundStyle(Theme.secondary).lineLimit(1) }
            }
        }
        .frame(width: width)
        .contentShape(Rectangle())
    }
}

/// A show or movie in a shelf or grid: its poster when it has one, otherwise its wide artwork.
struct TitleTile: View {
    enum Kind { case movie(Title), show(Show) }
    var kind: Kind
    var width: CGFloat?
    var wide = false

    var body: some View {
        switch kind {
        case let .movie(title):
            if wide || title.item.poster == nil {
                WideCell(name: title.heroArtwork, servers: title.servers, title: title.item.title,
                         subtitle: [title.item.year.map(String.init), title.timeLabel].compactMap { $0 }.joined(separator: " · "),
                         fraction: title.fraction, width: width)
            } else {
                PosterCell(name: title.item.poster, servers: title.servers, title: title.item.title,
                           subtitle: title.item.year.map(String.init), fraction: title.fraction, width: width)
            }
        case let .show(show):
            if wide || show.poster == nil {
                WideCell(name: show.backdrop, servers: show.servers, title: show.title, subtitle: show.subtitle, width: width)
            } else {
                PosterCell(name: show.poster, servers: show.servers, title: show.title, subtitle: show.subtitle, width: width)
            }
        }
    }

    var hasPoster: Bool {
        switch kind {
        case let .movie(title): title.item.poster != nil
        case let .show(show): show.poster != nil
        }
    }

    var route: Route {
        switch kind {
        case let .movie(title): .movie(title.id)
        case let .show(show): .show(show.id)
        }
    }
}
