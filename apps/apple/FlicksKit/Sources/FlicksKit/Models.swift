import Foundation

/// A server this device has paired with (`flicks_client::Server`).
public struct ServerRecord: Codable, Sendable, Hashable, Identifiable {
    /// The server key, SEC1 compressed, base64url.
    public var key: String
    public var name: String
    /// `host:port` each, raced on every connect; the last winner first.
    public var addrs: [String]
    public var user: String
    public var admin: Bool

    public var id: String { key }

    public init(key: String, name: String, addrs: [String], user: String, admin: Bool) {
        self.key = key
        self.name = name
        self.addrs = addrs
        self.user = user
        self.admin = admin
    }
}

/// One catalog entry from `GET /items`.
public struct Entry: Codable, Sendable, Hashable {
    public var item: Item
    public var progress: PlaybackProgress?

    public init(item: Item, progress: PlaybackProgress? = nil) {
        self.item = item
        self.progress = progress
    }
}

/// One file (docs/architecture.md, "Catalog API"). Fields added after the first release decode
/// as absent from older servers.
public struct Item: Codable, Sendable, Hashable {
    public var id: Int64
    public var title: String
    public var year: Int?
    public var season: Int?
    public var episode: Int?
    public var episodeEnd: Int?
    public var edition: String?
    public var tmdbId: UInt64?
    public var tmdbMedia: String?
    public var poster: String?
    public var backdrop: String?
    public var still: String?
    public var logo: String?
    public var overview: String?
    public var episodeTitle: String?
    public var episodeOverview: String?
    /// Unix seconds.
    public var addedAt: Int64
    public var size: UInt64
    public var oshash: String
    public var container: String
    public var durationMs: UInt64?
    public var videoCodec: String?
    public var width: Int?
    public var height: Int?
    /// `hdr10` or `hlg`.
    public var hdr: String?
    /// The library folder the file is in.
    public var folderId: Int64?
    /// `movie`, `tv` or `other` as the server files it.
    public var mediaType: String?
    /// The category an admin set ("Anime", "Kids"), when the server has one.
    public var category: String?
    public var tags: [String]?
    /// An admin fixed this item's match or name; rescans leave it alone.
    public var manualOverride: Bool?

    public init(
        id: Int64, title: String, year: Int? = nil, season: Int? = nil, episode: Int? = nil, episodeTitle: String? = nil,
        addedAt: Int64 = 0, size: UInt64 = 0, oshash: String = "", container: String = "", durationMs: UInt64? = nil
    ) {
        self.id = id
        self.title = title
        self.year = year
        self.season = season
        self.episode = episode
        self.episodeTitle = episodeTitle
        self.addedAt = addedAt
        self.size = size
        self.oshash = oshash
        self.container = container
        self.durationMs = durationMs
    }

    public var isEpisode: Bool { season != nil && episode != nil }

    /// "4K", "1080p", "720p" or nil.
    public var resolutionLabel: String? {
        guard let width, let height else { return nil }
        if width >= 3200 || height >= 2000 { return "4K" }
        if width >= 1800 || height >= 1000 { return "1080p" }
        if width >= 1200 || height >= 700 { return "720p" }
        return "SD"
    }
}

public struct PlaybackProgress: Codable, Sendable, Hashable {
    /// Milliseconds.
    public var position: Int64
    public var played: Bool
    /// Unix milliseconds.
    public var updatedAt: Int64

    public init(position: Int64, played: Bool, updatedAt: Int64) {
        self.position = position
        self.played = played
        self.updatedAt = updatedAt
    }

    public static func now(position: Int64, played: Bool) -> PlaybackProgress {
        PlaybackProgress(position: position, played: played, updatedAt: Int64(Date().timeIntervalSince1970 * 1000))
    }
}

/// `POST /hls/{id}/token`: a five-minute, file- and device-scoped playlist URL.
public struct HLSGrant: Codable, Sendable {
    public var url: String
    public var expires: UInt64
}

/// A TMDB candidate from `GET /admin/tmdb/search`.
public struct MatchCandidate: Codable, Sendable, Hashable, Identifiable {
    public var tmdbId: Int64
    public var media: String
    public var title: String
    public var year: Int?
    public var overview: String?
    /// Public TMDB image URLs.
    public var posterUrl: String?
    public var backdropUrl: String?

    public var id: String { "\(media):\(tmdbId)" }
}

struct MatchResults: Codable, Sendable {
    var results: [MatchCandidate]
}

/// `PATCH /admin/items/{id}`: absent fields are left alone, `null` clears.
public struct ItemPatch: Encodable, Sendable {
    public enum Change<T: Encodable & Sendable>: Sendable {
        case keep
        case set(T)
        case clear
    }

    public var title: String?
    public var year: Change<Int> = .keep
    /// `movie`, `tv` or `other`.
    public var mediaType: String?
    public var season: Change<Int> = .keep
    public var episode: Change<Int> = .keep
    public var category: Change<String> = .keep
    public var tags: [String]?
    /// A TMDB match to fetch and apply (with `tmdbMedia`).
    public var tmdbId: Int64?
    public var tmdbMedia: String?
    /// Forget manual edits and match from the filename again.
    public var resetOverride = false

    public init() {}

    enum Keys: String, CodingKey {
        case title, year, mediaType = "media_type", season, episode, category, tags, tmdbId = "tmdb_id"
        case tmdbMedia = "tmdb_media", resetOverride = "reset_override"
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: Keys.self)
        try c.encodeIfPresent(title, forKey: .title)
        try encode(year, .year, &c)
        try c.encodeIfPresent(mediaType, forKey: .mediaType)
        try encode(season, .season, &c)
        try encode(episode, .episode, &c)
        try encode(category, .category, &c)
        try c.encodeIfPresent(tags, forKey: .tags)
        try c.encodeIfPresent(tmdbId, forKey: .tmdbId)
        try c.encodeIfPresent(tmdbMedia, forKey: .tmdbMedia)
        if resetOverride { try c.encode(true, forKey: .resetOverride) }
    }

    private func encode<T>(_ change: Change<T>, _ key: Keys, _ c: inout KeyedEncodingContainer<Keys>) throws {
        switch change {
        case .keep: break
        case let .set(value): try c.encode(value, forKey: key)
        case .clear: try c.encodeNil(forKey: key)
        }
    }
}

struct ItemReply: Codable, Sendable {
    var item: Item
}

public enum JSON {
    public static let decoder: JSONDecoder = {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return decoder
    }()

    public static let encoder: JSONEncoder = {
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        return encoder
    }()
}
