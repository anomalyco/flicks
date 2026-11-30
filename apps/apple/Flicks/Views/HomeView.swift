import FlicksKit
import SwiftUI

struct HomeView: View {
    @Environment(Library.self) private var library
    @Environment(\.metrics) private var m
    @Environment(\.play) private var play

    var body: some View {
        BrowseStack {
            HomeContent()
                .navigationTitle("Home")
                .toolbar {
                    ToolbarItemGroup(placement: .topBarTrailing) {
                        ImportButton()
                        Button("Refresh", systemImage: "arrow.clockwise") { Task { await library.refresh() } }
                            .disabled(library.refreshing)
                    }
                }
        }
    }
}

private struct HomeContent: View {
    @Environment(Library.self) private var library
    @Environment(\.metrics) private var m
    @Environment(\.play) private var play

    var body: some View {
        ScrollView {
            if library.isEmpty {
                EmptyLibrary()
                    .frame(maxWidth: .infinity)
                    .padding(.top, 80)
            } else {
                LazyVStack(alignment: .leading, spacing: 30) {
                    let resume = library.continueWatching
                    if !resume.isEmpty {
                        Shelf(title: "Continue Watching") {
                            ForEach(resume) { title in
                                ResumeTile(title: title)
                            }
                        }
                    }
                    if !library.shows.isEmpty {
                        Shelf(title: "TV Shows", count: library.shows.count) {
                            ForEach(library.shows) { show in
                                TileLink(kind: .show(show), width: show.poster == nil ? m.wideWidth : m.posterWidth)
                            }
                        }
                    }
                    if !library.movies.isEmpty {
                        Shelf(title: "Movies", count: library.movies.count) {
                            ForEach(library.movies) { movie in
                                TileLink(kind: .movie(movie), width: movie.item.poster == nil ? m.wideWidth : m.posterWidth)
                            }
                        }
                    }
                    Shelf(title: "Recently Added") {
                        ForEach(library.recentlyAdded) { title in
                            EpisodeOrMovieTile(title: title)
                        }
                    }
                    ForEach(library.categories, id: \.name) { category in
                        let tiles = tiles(category.titles)
                        Shelf(title: category.name, count: tiles.count) {
                            ForEach(tiles, id: \.route) { tile in
                                TileLink(kind: tile.kind, width: tile.hasPoster ? m.posterWidth : m.wideWidth)
                            }
                        }
                    }
                }
                .padding(.top, 8)
                .padding(.bottom, 40)
            }
        }
        .background(Theme.background)
        .refreshable { await library.refresh() }
    }
}

extension HomeContent {
    /// Titles as one tile per show or movie.
    func tiles(_ titles: [Title]) -> [TitleTile] {
        var seen = Set<String>()
        return titles.compactMap { title in
            if let show = library.show(containing: title) {
                return seen.insert(show.id).inserted ? TitleTile(kind: .show(show)) : nil
            }
            return TitleTile(kind: .movie(title))
        }
    }
}

/// A tile that opens a show or movie with a zoom.
struct TileLink: View {
    var kind: TitleTile.Kind
    var width: CGFloat?
    var wide = false

    var body: some View {
        let tile = TitleTile(kind: kind, width: width, wide: wide)
        NavigationLink(value: tile.route) {
            tile.zoomSource(tile.route.id)
        }
        .buttonStyle(PressableStyle())
    }
}

/// An episode or movie: opens its show or the movie.
struct EpisodeOrMovieTile: View {
    var title: Title
    @Environment(Library.self) private var library
    @Environment(\.metrics) private var m

    var body: some View {
        let show = library.show(containing: title)
        let route: Route = show.map { .show($0.id) } ?? .movie(title.id)
        NavigationLink(value: route) {
            WideCell(
                name: title.wideArtwork, servers: title.servers, title: show?.title ?? title.item.title,
                subtitle: [title.episodeLabel, title.item.episodeTitle ?? title.item.year.map(String.init)].compactMap { $0 }.joined(separator: " · "),
                fraction: title.fraction, width: m.wideWidth
            )
            .zoomSource("recent-\(title.id)")
        }
        .buttonStyle(PressableStyle())
    }
}

/// Continue Watching: plays straight away, zooming into the player; the menu opens details.
private struct ResumeTile: View {
    var title: Title
    @Environment(Library.self) private var library
    @Environment(\.metrics) private var m
    @Environment(\.play) private var play
    @State private var taps = 0

    var body: some View {
        let show = library.show(containing: title)
        let id = "resume-\(title.id)"
        Button {
            taps += 1
            play(library.request(for: title, transitionID: id))
        } label: {
            WideCell(
                name: title.wideArtwork, servers: title.servers, title: show?.title ?? title.item.title,
                subtitle: [title.episodeLabel, title.timeLabel].compactMap { $0 }.joined(separator: " · "),
                fraction: title.fraction, width: m.wideWidth
            )
            .overlay(alignment: .topLeading) {
                Image(systemName: "play.fill")
                    .font(.system(size: 15, weight: .bold))
                    .frame(width: 38, height: 38)
                    .glassEffect(.regular, in: .circle)
                    .padding(10)
            }
            .zoomSource(id)
        }
        .buttonStyle(PressableStyle())
        .sensoryFeedback(.impact(weight: .medium), trigger: taps)
        .contextMenu {
            NavigationLink(value: show.map { Route.show($0.id) } ?? .movie(title.id)) {
                Label("Go to \(show == nil ? "Movie" : "Show")", systemImage: "info.circle")
            }
            Button("Play from Beginning", systemImage: "arrow.counterclockwise") {
                play(library.request(for: title, transitionID: id, fromStart: true))
            }
            Button("Mark as Watched", systemImage: "checkmark.circle") { library.markPlayed(title, true) }
        }
    }
}

/// No servers and no files yet.
struct EmptyLibrary: View {
    @State private var pairing = false
    @State private var picking = false
    @Environment(Library.self) private var library

    var body: some View {
        VStack(spacing: 18) {
            Image("Mark")
                .resizable()
                .scaledToFit()
                .frame(width: 76)
                .padding(.bottom, 6)
            Text("Nothing to watch yet").font(Theme.Font.display.weight(.bold)).font(.title2)
            Text("Pair with a Flicks server to browse its library, or import videos from Files.")
                .font(Theme.Font.callout)
                .foregroundStyle(Theme.secondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 320)
            GlassEffectContainer(spacing: 12) {
                HStack(spacing: 12) {
                    Button("Pair a Server") { pairing = true }
                        .buttonStyle(.glassProminent)
                    .tint(Theme.accent)
                    Button("Import Videos") { picking = true }
                        .buttonStyle(.glass)
                }
                .controlSize(.large)
            }
            .padding(.top, 6)
        }
        .padding(24)
        .sheet(isPresented: $pairing) { PairSheet() }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.movie, .audiovisualContent], allowsMultipleSelection: true) { result in
            if case let .success(urls) = result { Task { await library.local.importFiles(urls) } }
        }
    }
}
