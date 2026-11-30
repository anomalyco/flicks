import FlicksKit
import Foundation
import Observation
import SwiftUI

/// Where a title can be shown from: a movie or a show.
enum Route: Hashable {
    case movie(String)
    case show(String)

    var id: String {
        switch self {
        case let .movie(id): "movie:\(id)"
        case let .show(id): "show:\(id)"
        }
    }
}

enum ServerStatus: Equatable {
    case connecting
    case online(Duration)
    case offline(String)
}

/// One request to play: what, from where, and from which position.
struct PlaybackRequest: Identifiable {
    let id = UUID()
    var title: Title
    var heading: String
    var subheading: String?
    var startMs: Int64
    /// The view the player zooms out of and back into.
    var transitionID: String
}

/// The app's state: this device, its servers, the merged library across them and this device's
/// own files, plus downloads, artwork and the loopback the player streams through.
@Observable
final class Library {
    let device: DeviceIdentity
    let client: FlicksClient
    let local = LocalLibrary()
    let downloads = DownloadManager()
    let artwork = ArtworkStore()
    let loopback = LoopbackProxy()

    private(set) var servers: [ServerRecord]
    private(set) var status: [String: ServerStatus] = [:]
    private(set) var titles: [Title] = []
    private(set) var movies: [Title] = []
    private(set) var shows: [Show] = []
    private(set) var refreshing = false
    private(set) var lastError: String?

    @ObservationIgnored private var catalogs: [String: [Entry]]
    @ObservationIgnored private var connections: [String: Connection] = [:]
    @ObservationIgnored private var pending: [String: PlaybackProgress]

    var deviceName: String { UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone" }
    var localSourceName: String { "This \(deviceName)" }
    var isEmpty: Bool { titles.isEmpty }

    init() {
        let device = (try? DeviceIdentity.keychain()) ?? DeviceIdentity()
        self.device = device
        client = FlicksClient(device: device)
        servers = Storage.load([ServerRecord].self, "servers.json") ?? []
        catalogs = Storage.load([String: [Entry]].self, "catalog.json") ?? [:]
        pending = Storage.load([String: PlaybackProgress].self, "pending-progress.json") ?? [:]
        for server in servers { status[server.key] = .connecting }
        artwork.fetcher = { [weak self] name, servers in
            guard let self else { throw FlicksError.notPaired }
            return try await self.fetchArtwork(name, servers: servers)
        }
        local.onChange = { [weak self] in self?.rebuild() }
        rebuild()
    }

    // MARK: Servers

    /// Pairs with a server from its link (and an optional address to try first), then refreshes.
    func pair(link text: String, address: String?) async throws -> ServerRecord {
        guard var link = PairLink(text) else { throw FlicksError.badLink }
        var preferred: String?
        if let address, !address.trimmingCharacters(in: .whitespaces).isEmpty {
            guard let addr = Address.normalize(address) else { throw FlicksError.badAddress }
            preferred = addr
            if !link.addrs.contains(addr) { link.addrs.insert(addr, at: 0) }
        }
        let connection = try await client.pair(link: link, deviceName: deviceName, preferred: preferred)
        servers.removeAll { $0.key == connection.server.key }
        servers.append(connection.server)
        Storage.save(servers, "servers.json")
        connections[connection.server.key] = connection
        status[connection.server.key] = .online(connection.latency)
        await refresh()
        return connection.server
    }

    func remove(_ server: ServerRecord) {
        servers.removeAll { $0.key == server.key }
        catalogs[server.key] = nil
        connections[server.key] = nil
        status[server.key] = nil
        Storage.save(servers, "servers.json")
        Storage.save(catalogs, "catalog.json")
        rebuild()
    }

    func connection(_ server: String) -> Connection? { connections[server] }

    // MARK: Catalog

    /// Fetches every server's catalog at once. A server that doesn't answer keeps the titles from
    /// its last catalog, unavailable. Newest progress is written back to sources that are behind.
    func refresh() async {
        guard !refreshing else { return }
        refreshing = true
        defer { refreshing = false }
        let client = client
        await withTaskGroup(of: (String, Result<(Connection, [Entry]), Error>).self) { group in
            for server in servers {
                if status[server.key] == nil || connections[server.key] == nil { status[server.key] = .connecting }
                group.addTask {
                    do {
                        let connection = try await client.connect(server)
                        return (server.key, .success((connection, try await connection.items())))
                    } catch {
                        return (server.key, .failure(error))
                    }
                }
            }
            for await (key, result) in group {
                switch result {
                case let .success((connection, entries)):
                    connections[key] = connection
                    catalogs[key] = entries
                    status[key] = .online(connection.latency)
                    if let index = servers.firstIndex(where: { $0.key == key }), servers[index] != connection.server {
                        servers[index] = connection.server
                    }
                case let .failure(error):
                    connections[key] = nil
                    status[key] = .offline(error.localizedDescription)
                }
            }
        }
        Storage.save(servers, "servers.json")
        Storage.save(catalogs, "catalog.json")
        rebuild()
        await flushProgress()
    }

    func rebuild() {
        var latencies: [String: Duration] = [:]
        for (key, connection) in connections { latencies[key] = connection.latency }
        titles = Merge.merge(servers: servers, catalogs: catalogs, latencies: latencies, extra: local.sources(named: localSourceName))
        let split = Browse.split(titles)
        movies = split.movies
        shows = split.shows
    }

    func title(_ id: String) -> Title? { titles.first { $0.id == id } }
    func show(_ id: String) -> Show? { shows.first { $0.id == id } }
    func show(containing title: Title) -> Show? { shows.first { $0.episodes.contains { $0.id == title.id } } }

    /// Started and unfinished, newest first; one entry per show.
    var continueWatching: [Title] {
        var seen = Set<String>()
        return titles
            .filter { ($0.progress?.position ?? 0) > 0 && $0.progress?.played == false }
            .sorted { ($0.progress?.updatedAt ?? 0) > ($1.progress?.updatedAt ?? 0) }
            .filter { title in
                guard let show = show(containing: title) else { return true }
                return seen.insert(show.id).inserted
            }
    }

    var recentlyAdded: [Title] {
        titles.sorted { $0.item.addedAt > $1.item.addedAt }.prefix(20).map { $0 }
    }

    /// Admin-set categories, each with its titles.
    var categories: [(name: String, titles: [Title])] {
        Dictionary(grouping: titles.filter { $0.item.category?.isEmpty == false }) { $0.item.category ?? "" }
            .map { ($0.key, $0.value) }
            .sorted { $0.name < $1.name }
    }

    var adminServers: Set<String> { Set(servers.filter(\.admin).map(\.key)) }

    // MARK: Artwork

    private func fetchArtwork(_ name: String, servers keys: [String]) async throws -> Data {
        if let file = local.file(still: name) {
            return try await LocalLibrary.thumbnail(LocalLibrary.directory.appending(path: file.stored))
        }
        var lastError: Error = FlicksError.notPaired
        for key in keys {
            guard let connection = connections[key] else { continue }
            do { return try await connection.artwork(name) } catch { lastError = error }
        }
        throw lastError
    }

    // MARK: Playback

    /// A URL AVPlayer can open for a title: this device's copy, a finished download, or a
    /// five-minute HLS grant from the best server (through the loopback when the server's
    /// certificate is its own, which AVPlayer can't verify).
    func playbackURL(for title: Title) async throws -> URL {
        if let source = title.sources.first(where: \.isLocal), let url = local.url(for: source.item.id) {
            return url
        }
        for source in title.sources {
            if let url = downloads.fileURL(server: source.server, item: source.item.id) { return url }
        }
        guard let source = title.bestSource, let connection = connections[source.server] else {
            throw FlicksError.unsupported("Every server with this title is offline. Download it to watch offline.")
        }
        let grant = try await connection.hlsToken(source.item.id)
        if connection.needsLoopback {
            return try await loopback.url(for: connection, pathAndQuery: grant.url)
        }
        guard let url = connection.url(grant.url) else { throw FlicksError.badResponse }
        return url
    }

    func request(for title: Title, transitionID: String, fromStart: Bool = false) -> PlaybackRequest {
        let item = title.item
        var heading = item.title
        var subheading: String?
        if let season = item.season, let episode = item.episode {
            subheading = "S\(season) · E\(episode)" + (item.episodeTitle.map { " · \($0)" } ?? "")
            heading = item.title
        } else if let year = item.year {
            subheading = String(year)
        }
        let resume = title.progress.flatMap { $0.played ? nil : $0.position } ?? 0
        return PlaybackRequest(
            title: title, heading: heading, subheading: subheading, startMs: fromStart ? 0 : resume, transitionID: transitionID
        )
    }

    // MARK: Progress

    /// Records progress everywhere the title lives: this device's file, and every server with a
    /// copy. A server that is offline gets it on a later refresh.
    func saveProgress(_ titleID: String, positionMs: Int64, played: Bool) {
        guard let index = titles.firstIndex(where: { $0.id == titleID }) else { return }
        let progress = PlaybackProgress.now(position: max(0, positionMs), played: played)
        titles[index].progress = progress
        for s in titles[index].sources.indices { titles[index].sources[s].progress = progress }
        let split = Browse.split(titles)
        movies = split.movies
        shows = split.shows
        for source in titles[index].sources {
            if source.isLocal {
                local.setProgress(source.item.id, progress)
            } else {
                pending["\(source.server)/\(source.item.id)"] = progress
            }
        }
        Storage.save(pending, "pending-progress.json")
        Task { await flushProgress() }
    }

    /// Sends queued progress to servers that answered on the last refresh.
    func flushProgress() async {
        for (key, progress) in pending {
            let parts = key.split(separator: "/", maxSplits: 1)
            guard parts.count == 2, let item = Int64(parts[1]), let connection = connections[String(parts[0])] else { continue }
            do {
                try await connection.putProgress(item, progress)
                if pending[key]?.updatedAt == progress.updatedAt { pending[key] = nil }
            } catch FlicksError.status(let code, _) where (400..<500).contains(code) {
                pending[key] = nil
            } catch {}
        }
        Storage.save(pending, "pending-progress.json")
        // Bring every server's copy up to the newest progress.
        for title in titles {
            guard let newest = title.progress else { continue }
            for source in title.sources where !source.isLocal && (source.progress?.updatedAt ?? 0) < newest.updatedAt {
                guard let connection = connections[source.server] else { continue }
                _ = try? await connection.putProgress(source.item.id, newest)
            }
        }
    }

    func markPlayed(_ title: Title, _ played: Bool) {
        saveProgress(title.id, positionMs: played ? Int64(title.item.durationMs ?? 0) : 0, played: played)
    }

    // MARK: Links

    /// `flicks://pair?…` opened from a QR code, Safari or another app.
    var pendingLink: String?

    func open(_ url: URL) {
        guard url.scheme == "flicks" else { return }
        // URL percent-encodes the brackets around IPv6 addresses; the link format has no escapes.
        pendingLink = url.absoluteString.removingPercentEncoding ?? url.absoluteString
    }
}
