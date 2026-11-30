import Foundation

/// Names for local files, parsed from the filename the way the server's scanner reads paths:
/// `Show.Name.2026.S01E02.Episode.Title.mkv`, `Show Name - 1x02.mp4`, `Movie Name (1999).mov`.
public struct ParsedName: Sendable, Hashable, Codable {
    public var title: String
    public var year: Int?
    public var season: Int?
    public var episode: Int?
    public var episodeTitle: String?

    public init(title: String, year: Int? = nil, season: Int? = nil, episode: Int? = nil, episodeTitle: String? = nil) {
        self.title = title
        self.year = year
        self.season = season
        self.episode = episode
        self.episodeTitle = episodeTitle
    }
}

public enum NameParser {
    nonisolated(unsafe) private static let episode = /(?i)^(?<title>.*?)[\s._-]*(?:[\s._(\[-](?<year>(?:19|20)\d{2})[)\]]?)?[\s._-]+(?:S(?<s>\d{1,2})[\s._-]*E(?<e>\d{1,3})|(?<s2>\d{1,2})x(?<e2>\d{2,3}))(?:[\s._-]+(?<rest>.*))?$/
    nonisolated(unsafe) private static let movie = /^(?<title>.+?)[\s._(\[-]+(?<year>(?:19|20)\d{2})(?:[)\]\s._-]|$)/

    public static func parse(_ filename: String) -> ParsedName {
        let base = (filename as NSString).deletingPathExtension
        if let m = try? episode.firstMatch(in: base) {
            let season = Int(m.output.s ?? m.output.s2 ?? "")
            let number = Int(m.output.e ?? m.output.e2 ?? "")
            let rest = m.output.rest.map { clean(String($0)) }.flatMap(stripTechnical)
            return ParsedName(
                title: clean(String(m.output.title)).nonEmpty ?? clean(base), year: m.output.year.flatMap { Int($0) },
                season: season, episode: number, episodeTitle: rest
            )
        }
        if let m = try? movie.firstMatch(in: base) {
            return ParsedName(title: clean(String(m.output.title)), year: Int(m.output.year))
        }
        return ParsedName(title: stripTechnical(clean(base)) ?? clean(base))
    }

    static func clean(_ text: String) -> String {
        text.replacingOccurrences(of: ".", with: " ").replacingOccurrences(of: "_", with: " ")
            .trimmingCharacters(in: CharacterSet(charactersIn: " -[]()"))
    }

    /// Drops release tags (`1080p WEB-DL x265`) from an episode title.
    static func stripTechnical(_ text: String) -> String? {
        let tags = ["2160p", "1080p", "720p", "480p", "web", "webrip", "web-dl", "bluray", "hdtv", "x264", "x265", "h264", "hevc", "hdr", "remux"]
        var words: [Substring] = []
        for word in text.split(separator: " ") {
            if tags.contains(word.lowercased()) { break }
            words.append(word)
        }
        return words.isEmpty ? nil : words.joined(separator: " ")
    }
}

extension String {
    var nonEmpty: String? { isEmpty ? nil : self }
}
