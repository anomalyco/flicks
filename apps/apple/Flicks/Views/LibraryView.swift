import FlicksKit
import SwiftUI

struct LibraryView: View {
    var body: some View {
        BrowseStack { LibraryGrid() }
    }
}

private struct LibraryGrid: View {
    enum Kind: String, CaseIterable { case shows = "TV Shows", movies = "Movies" }

    @Environment(Library.self) private var library
    @Environment(\.metrics) private var m
    @State private var kind = Kind.shows
    @State private var category: String?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                Picker("Kind", selection: $kind) {
                    ForEach(Kind.allCases, id: \.self) { Text($0.rawValue) }
                }
                .pickerStyle(.segmented)
                .frame(maxWidth: 340)
                .padding(.horizontal, m.margin)

                let tiles = tiles
                let wide = tiles.contains { !$0.hasPoster }
                LazyVGrid(
                    columns: [GridItem(.adaptive(minimum: wide ? (m.regular ? 280 : 160) : m.gridMinimum), spacing: m.regular ? 20 : 12, alignment: .top)],
                    alignment: .leading, spacing: 22
                ) {
                    ForEach(tiles, id: \.route) { tile in
                        TileLink(kind: tile.kind, wide: wide)
                    }
                }
                .padding(.horizontal, m.margin)
                .animation(Theme.Motion.smooth, value: kind)

                if tiles.isEmpty {
                    Text(kind == .shows ? "No TV shows yet." : "No movies yet.")
                        .font(Theme.Font.callout)
                        .foregroundStyle(Theme.secondary)
                        .frame(maxWidth: .infinity)
                        .padding(.top, 60)
                }
            }
            .padding(.vertical, 8)
        }
        .background(Theme.background)
        .navigationTitle(category ?? "Library")
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                if !library.categories.isEmpty {
                    Menu("Category", systemImage: "line.3.horizontal.decrease") {
                        Picker("Category", selection: $category) {
                            Text("All").tag(String?.none)
                            ForEach(library.categories, id: \.name) { Text($0.name).tag(Optional($0.name)) }
                        }
                    }
                }
                ImportButton()
            }
        }
        .refreshable { await library.refresh() }
    }

    private var tiles: [TitleTile] {
        switch kind {
        case .shows:
            library.shows.filter { category == nil || $0.category == category }.map { TitleTile(kind: .show($0)) }
        case .movies:
            library.movies.filter { category == nil || $0.item.category == category }.map { TitleTile(kind: .movie($0)) }
        }
    }
}

struct SearchView: View {
    var body: some View {
        BrowseStack { SearchResults() }
    }
}

private struct SearchResults: View {
    @Environment(Library.self) private var library
    @Environment(\.metrics) private var m
    @State private var query = ""

    var body: some View {
        ScrollView {
            let q = query.trimmingCharacters(in: .whitespaces).lowercased()
            let shows = library.shows.filter { q.isEmpty || $0.title.lowercased().contains(q) }
            let movies = library.movies.filter { q.isEmpty || $0.item.title.lowercased().contains(q) }
            let episodes = q.isEmpty ? [] : library.titles.filter {
                $0.item.isEpisode && (($0.item.episodeTitle ?? "").lowercased().contains(q) || ($0.item.episodeOverview ?? "").lowercased().contains(q))
            }
            LazyVStack(alignment: .leading, spacing: 26) {
                if !shows.isEmpty {
                    Shelf(title: "TV Shows") { ForEach(shows) { TileLink(kind: .show($0), width: $0.poster == nil ? m.wideWidth : m.posterWidth) } }
                }
                if !movies.isEmpty {
                    Shelf(title: "Movies") { ForEach(movies) { TileLink(kind: .movie($0), width: $0.item.poster == nil ? m.wideWidth : m.posterWidth) } }
                }
                if !episodes.isEmpty {
                    Shelf(title: "Episodes") { ForEach(episodes) { EpisodeOrMovieTile(title: $0) } }
                }
                if shows.isEmpty && movies.isEmpty && episodes.isEmpty {
                    Text(library.isEmpty ? "Your library is empty." : "No results for “\(query)”.")
                        .font(Theme.Font.callout)
                        .foregroundStyle(Theme.secondary)
                        .frame(maxWidth: .infinity)
                        .padding(.top, 60)
                }
            }
            .padding(.vertical, 8)
        }
        .background(Theme.background)
        .navigationTitle("Search")
        .searchable(text: $query, prompt: "Shows, movies and episodes")
    }
}
