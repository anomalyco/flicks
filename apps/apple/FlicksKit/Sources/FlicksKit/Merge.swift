import Foundation

/// One library from every saved server (crates/client/src/merge.rs): files are the same title when
/// TMDB says so (a movie's id; a series id with season and episode) or, unmatched, by parsed title,
/// year, season and episode. PlaybackProgress is newest-wins across servers.
public enum TitleKey: Hashable, Sendable, Codable {
    case tmdb(media: String?, id: UInt64, season: Int?, episode: Int?)
    case name(title: String, year: Int?, season: Int?, episode: Int?)
    case file(server: String, id: Int64)

    static func tmdb(_ item: Item) -> TitleKey? {
        item.tmdbId.map { .tmdb(media: item.tmdbMedia, id: $0, season: item.season, episode: item.episode) }
    }

    static func name(_ item: Item, server: String) -> TitleKey {
        let title = normalized(item.title)
        guard !title.isEmpty else { return .file(server: server, id: item.id) }
        return .name(title: title, year: item.year, season: item.season, episode: item.episode)
    }

    /// Lowercase letters and digits only.
    public static func normalized(_ title: String) -> String {
        String(title.lowercased().filter { $0.isLetter || $0.isNumber })
    }

    var yearless: TitleKey? {
        guard case let .name(title, year?, season, episode) = self else { return nil }
        _ = year
        return .name(title: title, year: nil, season: season, episode: episode)
    }

    /// A stable string for navigation and caches.
    public var id: String {
        switch self {
        case let .tmdb(media, id, season, episode): "t:\(media ?? ""):\(id):\(season ?? -1):\(episode ?? -1)"
        case let .name(title, year, season, episode): "n:\(title):\(year ?? 0):\(season ?? -1):\(episode ?? -1)"
        case let .file(server, id): "f:\(server):\(id)"
        }
    }
}

/// One file of a title, on one server (or this device, `server == Source.local`).
public struct Source: Sendable, Hashable, Identifiable {
    public static let local = "local"

    public var server: String
    public var serverName: String
    public var item: Item
    public var progress: PlaybackProgress?
    /// The server answered on the last refresh; otherwise this is from its last catalog.
    public var available: Bool
    public var latency: Duration?

    public var id: String { "\(server)/\(item.id)" }
    public var isLocal: Bool { server == Self.local }

    public init(server: String, serverName: String, item: Item, progress: PlaybackProgress?, available: Bool, latency: Duration?) {
        self.server = server
        self.serverName = serverName
        self.item = item
        self.progress = progress
        self.available = available
        self.latency = latency
    }
}

/// One title, merged across servers.
public struct Title: Sendable, Hashable, Identifiable {
    public var key: TitleKey
    /// The facts to show: the best source's, or the first's when none is available.
    public var item: Item
    public var sources: [Source]
    /// The newest progress of any source.
    public var progress: PlaybackProgress?

    public var id: String { key.id }
    public var available: Bool { sources.contains { $0.available } }

    /// On a server that answered: the most pixels, then the largest file, then the lowest latency.
    public var bestSource: Source? {
        func quality(_ s: Source) -> (Int, UInt64) { ((s.item.width ?? 0) * (s.item.height ?? 0), s.item.size) }
        return sources.filter(\.available).max { a, b in
            let (qa, qb) = (quality(a), quality(b))
            if qa != qb { return qa < qb }
            return (a.latency ?? .seconds(99)) > (b.latency ?? .seconds(99))
        }
    }
}

public enum Merge {
    /// How far ahead of this device's clock progress may be (ms) before it's ignored.
    static let clockSkewMs: Int64 = 60_000

    static func current(_ progress: PlaybackProgress?) -> PlaybackProgress? {
        let limit = Int64(Date().timeIntervalSince1970 * 1000) + clockSkewMs
        return progress.flatMap { $0.updatedAt <= limit ? $0 : nil }
    }

    public static func newest(_ sources: [Source]) -> PlaybackProgress? {
        sources.compactMap(\.progress).max { $0.updatedAt < $1.updatedAt }
    }

    /// Groups sources into titles. Matched files go first, so an unmatched copy of a matched title
    /// joins it by name, or by name without the year when only one matched title has that name.
    public static func merge(
        servers: [ServerRecord], catalogs: [String: [Entry]], latencies: [String: Duration], extra: [Source] = []
    ) -> [Title] {
        var sources: [Source] = servers.flatMap { server in
            let latency = latencies[server.key]
            return (catalogs[server.key] ?? []).map {
                Source(
                    server: server.key, serverName: server.name, item: $0.item, progress: current($0.progress),
                    available: latency != nil, latency: latency
                )
            }
        } + extra
        // Stable: matched first, otherwise in server order.
        sources = sources.enumerated().sorted { a, b in
            let (ma, mb) = (a.element.item.tmdbId != nil, b.element.item.tmdbId != nil)
            return ma != mb ? ma : a.offset < b.offset
        }.map(\.element)

        var titles: [Title] = []
        var byKey: [TitleKey: Int] = [:]
        var yearless: [TitleKey: Int?] = [:]
        for source in sources {
            let name = TitleKey.name(source.item, server: source.server)
            let tmdb = TitleKey.tmdb(source.item)
            let matched = tmdb != nil
            let key = tmdb ?? name
            let found = byKey[key] ?? (matched ? nil : yearless[name].flatMap { $0 })
            let at: Int
            if let found {
                at = found
            } else {
                titles.append(Title(key: key, item: source.item, sources: [], progress: nil))
                at = titles.count - 1
            }
            if matched, let alias = name.yearless {
                if let existing = yearless[alias] {
                    if existing != at { yearless[alias] = .some(nil) }
                } else {
                    yearless[alias] = at
                }
            }
            if byKey[key] == nil { byKey[key] = at }
            if byKey[name] == nil { byKey[name] = at }
            titles[at].sources.append(source)
        }
        let order = Dictionary(servers.enumerated().map { ($1.key, $0) }, uniquingKeysWith: { a, _ in a })
        for index in titles.indices {
            titles[index].sources.sort { (order[$0.server] ?? .max) < (order[$1.server] ?? .max) }
            titles[index].progress = newest(titles[index].sources)
            if let best = titles[index].bestSource { titles[index].item = best.item }
        }
        return titles.sorted {
            ($0.item.title.lowercased(), $0.item.year ?? 0, $0.item.season ?? 0, $0.item.episode ?? 0)
                < ($1.item.title.lowercased(), $1.item.year ?? 0, $1.item.season ?? 0, $1.item.episode ?? 0)
        }
    }
}

/// Movies and shows built from merged titles, for browsing.
public struct Show: Sendable, Hashable, Identifiable {
    public var id: String
    public var title: String
    public var year: Int?
    /// Episodes by season, then episode.
    public var episodes: [Title]
    public var seasons: [Int] { Array(Set(episodes.compactMap(\.item.season))).sorted() }
    /// The episode whose artwork and synopsis stand for the show.
    public var lead: Item { episodes.first?.item ?? Item(id: 0, title: title) }

    /// The episode to resume or start: the newest in-progress one, else the first unplayed one
    /// after the last watched, else the first.
    public var upNext: Title? {
        if let inProgress = episodes.filter({ ($0.progress?.position ?? 0) > 0 && $0.progress?.played == false })
            .max(by: { ($0.progress?.updatedAt ?? 0) < ($1.progress?.updatedAt ?? 0) }) {
            return inProgress
        }
        if let lastPlayed = episodes.lastIndex(where: { $0.progress?.played == true }), lastPlayed + 1 < episodes.count {
            return episodes[lastPlayed + 1]
        }
        return episodes.first
    }

    public var newestActivity: Int64 { episodes.compactMap(\.progress?.updatedAt).max() ?? 0 }
    public var addedAt: Int64 { episodes.map(\.item.addedAt).max() ?? 0 }
}

public enum Browse {
    /// Splits merged titles into movies and shows (episodes grouped by TMDB show id or name).
    public static func split(_ titles: [Title]) -> (movies: [Title], shows: [Show]) {
        var movies: [Title] = []
        var shows: [String: Show] = [:]
        var order: [String] = []
        for title in titles {
            guard title.item.season != nil || title.item.episode != nil else {
                movies.append(title)
                continue
            }
            let id = title.item.tmdbId.map { "tv:\($0)" } ?? "name:\(TitleKey.normalized(title.item.title))"
            if shows[id] == nil {
                shows[id] = Show(id: id, title: title.item.title, year: title.item.year, episodes: [])
                order.append(id)
            }
            shows[id]?.episodes.append(title)
        }
        let grouped = order.compactMap { id -> Show? in
            guard var show = shows[id] else { return nil }
            show.episodes.sort { ($0.item.season ?? 0, $0.item.episode ?? 0) < ($1.item.season ?? 0, $1.item.episode ?? 0) }
            show.year = show.episodes.compactMap(\.item.year).min()
            return show
        }
        return (movies, grouped)
    }
}
