import FlicksKit
import SwiftUI

/// A movie or show: full-bleed artwork, then its title treatment, Resume, quiet round glass
/// actions and the synopsis (side by side on iPad), the season's episodes, and where it lives.
struct TitleDetailView: View {
    var route: Route
    @Environment(Library.self) private var library

    var body: some View {
        Group {
            switch route {
            case let .movie(id):
                if let title = library.title(id) { DetailBody(movie: title, show: nil) } else { Missing() }
            case let .show(id):
                if let show = library.show(id) { DetailBody(movie: nil, show: show) } else { Missing() }
            }
        }
        .background(Theme.background)
    }
}

private struct Missing: View {
    var body: some View {
        ContentUnavailableView("Not in your library anymore", systemImage: "film", description: Text("It may have been removed from its server."))
    }
}

private struct DetailBody: View {
    var movie: Title?
    var show: Show?

    @Environment(Library.self) private var library
    @Environment(\.metrics) private var m
    @Environment(\.play) private var play
    @State private var season: Int?
    @State private var fixing: Title?
    @State private var expanded = false

    /// What Resume plays: the movie, or the show's next episode.
    private var current: Title? { movie ?? show?.upNext }
    private var name: String { show?.title ?? movie?.item.title ?? "" }
    private var servers: [String] { show?.servers ?? movie?.servers ?? [] }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                hero
                if m.regular {
                    HStack(alignment: .top, spacing: 44) {
                        lead.frame(width: 380, alignment: .leading)
                        about.frame(maxWidth: 620, alignment: .leading)
                    }
                    .padding(.horizontal, m.margin)
                    .padding(.top, 26)
                } else {
                    VStack(alignment: .leading, spacing: 18) {
                        lead
                        about
                    }
                    .padding(.horizontal, m.margin)
                    .padding(.top, 18)
                }
                if let show { episodes(show).padding(.top, 34) }
                sources.padding(.top, 34)
                Spacer(minLength: 60)
            }
        }
        .ignoresSafeArea(edges: .top)
        .scrollEdgeEffectStyle(.soft, for: .top)
        .scrollIndicators(.hidden)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu("More", systemImage: "ellipsis") {
                    if let current {
                        Button(current.played ? "Mark as Unwatched" : "Mark as Watched", systemImage: current.played ? "eye.slash" : "checkmark.circle") {
                            library.markPlayed(current, !current.played)
                        }
                        Button("Play from Beginning", systemImage: "arrow.counterclockwise") {
                            play(library.request(for: current, transitionID: "resume", fromStart: true))
                        }
                        Button("Fix Match", systemImage: "wand.and.sparkles") { fixing = current }
                    }
                }
            }
        }
        .sheet(item: $fixing) { FixMatchSheet(title: $0) }
        .onAppear { if season == nil { season = show?.upNext?.item.season ?? show?.seasons.first } }
    }

    // MARK: Hero

    private var hero: some View {
        ArtworkView(
            name: show?.backdrop ?? movie?.heroArtwork, servers: servers, aspect: m.regular ? 16 / 7.2 : 4 / 3.4,
            pixels: m.regular ? 2400 : 1400, radius: 0, fallback: nil
        )
        .backgroundExtensionEffect()
        .accessibilityHidden(true)
    }

    // MARK: Lead column

    private var lead: some View {
        VStack(alignment: .leading, spacing: 14) {
            if let logo = show?.logo ?? movie?.item.logo {
                ArtworkView(name: logo, servers: servers, aspect: 3, pixels: 900, radius: 0, contentMode: .fit)
                    .frame(maxWidth: m.regular ? 340 : 260, alignment: .leading)
                    .accessibilityLabel(Text(name))
            } else {
                Text(name)
                    .font(m.regular ? Theme.Font.displayLarge : Theme.Font.display)
                    .lineLimit(3)
                    .minimumScaleFactor(0.7)
            }
            if let current, show != nil, let label = current.episodeLabel {
                Text([label, current.item.episodeTitle].compactMap { $0 }.joined(separator: " · "))
                    .font(Theme.Font.headline)
            }
            facts
            if let current {
                ResumeButton(title: current, transitionID: "resume")
                Actions(title: current, fixing: $fixing)
            }
        }
    }

    private var facts: some View {
        let item = current?.item
        let parts: [String?] = [
            Format.runtime(ms: item?.durationMs),
            (show?.year ?? item?.year).map(String.init),
            show.map(\.subtitle),
            item?.resolutionLabel,
            item?.hdr?.uppercased(),
        ]
        return Text(parts.compactMap { $0 }.joined(separator: "  ·  "))
            .font(Theme.Font.caption)
            .foregroundStyle(Theme.secondary)
    }

    // MARK: About column

    private var about: some View {
        VStack(alignment: .leading, spacing: 12) {
            let overview = (show != nil ? current?.item.episodeOverview ?? show?.overview : movie?.item.overview)
            if let overview, !overview.isEmpty {
                Text(overview)
                    .font(Theme.Font.callout)
                    .foregroundStyle(Theme.primary.opacity(0.86))
                    .lineLimit(expanded ? nil : 4)
                    .onTapGesture { withAnimation(Theme.Motion.smooth) { expanded.toggle() } }
            }
            let category = show?.category ?? movie?.item.category
            let tags = show?.tags ?? movie?.item.tags ?? []
            if category != nil || !tags.isEmpty {
                Text(([category].compactMap { $0 } + tags).joined(separator: " · "))
                    .font(Theme.Font.caption)
                    .foregroundStyle(Theme.secondary)
            }
            let names = Array(Set((show?.episodes.flatMap(\.sources) ?? movie?.sources ?? []).map(\.serverName))).sorted()
            if !names.isEmpty {
                Label(names.joined(separator: ", "), systemImage: "server.rack")
                    .font(Theme.Font.caption)
                    .foregroundStyle(Theme.tertiary)
            }
        }
    }

    // MARK: Episodes

    private func episodes(_ show: Show) -> some View {
        let seasonNumber = season ?? show.seasons.first
        let list = show.episodes.filter { $0.item.season == seasonNumber || show.seasons.isEmpty }
        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                if show.seasons.count > 1 {
                    Menu {
                        Picker("Season", selection: $season) {
                            ForEach(show.seasons, id: \.self) { Text("Season \($0)").tag(Optional($0)) }
                        }
                    } label: {
                        HStack(spacing: 6) {
                            Text("Season \(seasonNumber ?? 1)").font(Theme.Font.shelf)
                            Image(systemName: "chevron.down").font(.footnote.weight(.bold))
                        }
                        .foregroundStyle(Theme.primary)
                    }
                } else {
                    Text(seasonNumber.map { "Season \($0)" } ?? "Episodes").font(Theme.Font.shelf)
                }
                Spacer()
            }
            .padding(.horizontal, m.margin)
            ScrollView(.horizontal) {
                LazyHStack(alignment: .top, spacing: m.regular ? 18 : 12) {
                    ForEach(list) { EpisodeCell(episode: $0, fixing: $fixing) }
                }
                .scrollTargetLayout()
            }
            .contentMargins(.horizontal, m.margin, for: .scrollContent)
            .scrollTargetBehavior(.viewAligned)
            .scrollIndicators(.hidden)
        }
        .animation(Theme.Motion.smooth, value: season)
    }

    // MARK: Sources

    private var sources: some View {
        let all = current?.sources ?? []
        return VStack(alignment: .leading, spacing: 0) {
            Text("Sources").font(Theme.Font.shelf).padding(.bottom, 8)
            ForEach(all) { source in
                SourceRow(source: source)
                if source.id != all.last?.id { Divider().overlay(Theme.hairline) }
            }
        }
        .padding(.horizontal, m.margin)
    }
}

/// Resume (or Play): a glass capsule whose fill shows how far in it is.
struct ResumeButton: View {
    var title: Title
    var transitionID: String
    @Environment(Library.self) private var library
    @Environment(\.play) private var play
    @Environment(\.metrics) private var m
    @State private var taps = 0

    var body: some View {
        let position = title.fraction != nil ? title.progress?.position : nil
        Button {
            taps += 1
            play(library.request(for: title, transitionID: transitionID))
        } label: {
            HStack(spacing: 10) {
                Image(systemName: "play.fill")
                Text(position.map { "Resume \(Format.clock(Double($0) / 1000))" } ?? "Play")
                    .contentTransition(.numericText())
            }
            .font(Theme.Font.button)
            .foregroundStyle(.white)
            .frame(maxWidth: m.regular ? 380 : .infinity)
            .frame(height: 52)
            .background(alignment: .leading) {
                if let fraction = title.fraction {
                    GeometryReader { proxy in
                        Rectangle().fill(Color.white.opacity(0.24)).frame(width: proxy.size.width * fraction)
                    }
                }
            }
            .clipShape(.capsule)
            .contentShape(.capsule)
        }
        .buttonStyle(PressableStyle())
        .glassEffect(.regular.tint(Color.white.opacity(0.08)).interactive(), in: .capsule)
        .zoomSource(transitionID)
        .sensoryFeedback(.impact(weight: .medium), trigger: taps)
        .accessibilityLabel(position == nil ? "Play" : "Resume")
    }
}

/// Round glass buttons that morph: Download grows into a progress capsule while it runs.
private struct Actions: View {
    var title: Title
    @Binding var fixing: Title?
    @Environment(Library.self) private var library
    @Namespace private var glass

    var body: some View {
        let record = library.downloads.record(for: title)
        let canDownload = !title.sources.contains(where: \.isLocal)
        GlassEffectContainer(spacing: 14) {
            HStack(spacing: 14) {
                if canDownload { download(record) }
                round(title.played ? "checkmark" : "eye", label: title.played ? "Watched" : "Mark as Watched") {
                    library.markPlayed(title, !title.played)
                }
                .glassEffectID("watched", in: glass)
                .sensoryFeedback(.success, trigger: title.played)
                round("wand.and.sparkles", label: "Fix Match") { fixing = title }
                    .glassEffectID("fix", in: glass)
            }
        }
        .animation(Theme.Motion.smooth, value: record?.state)
        .animation(Theme.Motion.smooth, value: title.played)
    }

    @ViewBuilder
    private func download(_ record: DownloadManager.Record?) -> some View {
        switch record?.state {
        case .downloading?:
            Button {
                if let record { library.downloads.pause(id: record.id) }
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: "pause.fill").font(.system(size: 13, weight: .bold))
                    Text("\(Int((record?.fraction ?? 0) * 100))%").font(Theme.Font.time).contentTransition(.numericText())
                }
                .padding(.horizontal, 16)
                .frame(height: 46)
            }
            .buttonStyle(.plain)
            .glassEffect(.regular.interactive(), in: .capsule)
            .glassEffectID("download", in: glass)
        case .done?:
            round("arrow.down.circle.fill", label: "Downloaded") {}
                .glassEffectID("download", in: glass)
                .disabled(true)
        case .paused?, .failed?:
            round("arrow.clockwise", label: "Resume Download") {
                if let record { library.downloads.resume(id: record.id, connection: library.connection(record.server)) }
            }
            .glassEffectID("download", in: glass)
        case nil:
            round("arrow.down", label: "Download") {
                guard let source = title.bestSource ?? title.sources.first else { return }
                library.downloads.start(title, source: source, connection: library.connection(source.server))
            }
            .glassEffectID("download", in: glass)
            .disabled(title.bestSource == nil)
        }
    }

    private func round(_ symbol: String, label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.system(size: 17, weight: .semibold))
                .frame(width: 46, height: 46)
                .contentTransition(.symbolEffect(.replace))
        }
        .buttonStyle(.plain)
        .glassEffect(.regular.interactive(), in: .circle)
        .accessibilityLabel(label)
    }
}

/// One episode in the season row: its still, progress, number and name, runtime and synopsis.
private struct EpisodeCell: View {
    var episode: Title
    @Binding var fixing: Title?
    @Environment(Library.self) private var library
    @Environment(\.metrics) private var m
    @Environment(\.play) private var play
    @State private var taps = 0

    var body: some View {
        let id = "episode-\(episode.id)"
        Button {
            taps += 1
            play(library.request(for: episode, transitionID: id))
        } label: {
            VStack(alignment: .leading, spacing: 7) {
                ArtworkView(name: episode.wideArtwork, servers: episode.servers, aspect: 16 / 9, pixels: 900, radius: Theme.Radius.still,
                            fallback: episode.episodeLabel)
                    .overlay(alignment: .topTrailing) {
                        if episode.played {
                            Image(systemName: "checkmark")
                                .font(.system(size: 12, weight: .bold))
                                .frame(width: 26, height: 26)
                                .glassEffect(.regular, in: .circle)
                                .padding(8)
                        }
                    }
                    .zoomSource(id)
                if let fraction = episode.fraction { ProgressBar(fraction: fraction) }
                Text([episode.item.episode.map { "\($0)." }, episode.item.episodeTitle ?? "Episode \(episode.item.episode ?? 0)"].compactMap { $0 }.joined(separator: " "))
                    .font(Theme.Font.itemTitle)
                    .lineLimit(1)
                if let time = episode.timeLabel {
                    Text(time).font(Theme.Font.caption).foregroundStyle(Theme.secondary)
                }
                if let overview = episode.item.episodeOverview {
                    Text(overview).font(Theme.Font.caption).foregroundStyle(Theme.tertiary).lineLimit(3)
                }
            }
            .frame(width: m.wideWidth, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressableStyle())
        .sensoryFeedback(.impact(weight: .medium), trigger: taps)
        .contextMenu {
            Button("Play from Beginning", systemImage: "arrow.counterclockwise") {
                play(library.request(for: episode, transitionID: id, fromStart: true))
            }
            Button(episode.played ? "Mark as Unwatched" : "Mark as Watched", systemImage: "checkmark.circle") {
                library.markPlayed(episode, !episode.played)
            }
            if let source = episode.bestSource, !source.isLocal, library.downloads.record(for: episode) == nil {
                Button("Download", systemImage: "arrow.down.circle") {
                    library.downloads.start(episode, source: source, connection: library.connection(source.server))
                }
            }
            Button("Fix Match", systemImage: "wand.and.sparkles") { fixing = episode }
        }
    }
}

/// Where a file lives: the server (or this device), its quality, and whether it can play now.
private struct SourceRow: View {
    var source: Source
    @Environment(Library.self) private var library

    var body: some View {
        let item = source.item
        let downloaded = library.downloads.fileURL(server: source.server, item: item.id) != nil
        HStack(spacing: 14) {
            Image(systemName: source.isLocal ? "iphone" : "server.rack")
                .font(.system(size: 17))
                .foregroundStyle(Theme.secondary)
                .frame(width: 26)
            VStack(alignment: .leading, spacing: 2) {
                Text(source.serverName).font(Theme.Font.callout.weight(.medium))
                Text([item.resolutionLabel, item.videoCodec?.uppercased(), item.hdr?.uppercased(), item.size > 0 ? Format.bytes(item.size) : nil, item.container.uppercased()]
                    .compactMap { $0 }.joined(separator: " · "))
                    .font(Theme.Font.caption)
                    .foregroundStyle(Theme.secondary)
            }
            Spacer()
            Text(downloaded ? "Downloaded" : source.available ? "Available" : "Offline")
                .font(Theme.Font.caption)
                .foregroundStyle(source.available || downloaded ? Theme.secondary : Theme.coral)
        }
        .padding(.vertical, 12)
    }
}
