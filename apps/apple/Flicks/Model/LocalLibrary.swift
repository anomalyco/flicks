import AVFoundation
import CryptoKit
import FlicksKit
import UIKit
import Foundation
import Observation

/// Videos imported from Files or dropped on the app: copied into Documents/Imported, named from
/// their filenames, and shown beside server titles as "This iPhone". A file is known by a
/// fingerprint of its size and first and last megabyte, so importing it again neither
/// duplicates it nor undoes a Fix Match.
@Observable
final class LocalLibrary {
    struct File: Codable, Identifiable, Equatable {
        var id: String
        var filename: String
        var stored: String
        var size: UInt64
        var addedAt: Int64
        var name: ParsedName
        var corrected = false
        var progress: PlaybackProgress?
    }

    private(set) var files: [File] = Storage.load([File].self, "local.json") ?? []
    private(set) var importing = 0
    @ObservationIgnored var onChange: (() -> Void)?

    nonisolated static let directory: URL = {
        let dir = URL.documentsDirectory.appending(path: "Imported", directoryHint: .isDirectory)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }()

    func sources(named name: String) -> [Source] {
        files.map { file in
            var item = Item(
                id: stableID(file.id), title: file.name.title, year: file.name.year, season: file.name.season,
                episode: file.name.episode, episodeTitle: file.name.episodeTitle, addedAt: file.addedAt, size: file.size,
                oshash: file.id, container: (file.filename as NSString).pathExtension.lowercased()
            )
            item.still = "local-\(file.id.prefix(16)).jpg"
            return Source(server: Source.local, serverName: name, item: item, progress: file.progress, available: true, latency: .zero)
        }
    }

    func file(for item: Int64) -> File? { files.first { stableID($0.id) == item } }

    func file(still name: String) -> File? {
        files.first { "local-\($0.id.prefix(16)).jpg" == name }
    }

    /// A JPEG frame from a tenth of the way in, for a file's artwork.
    @concurrent
    nonisolated static func thumbnail(_ url: URL) async throws -> Data {
        let asset = AVURLAsset(url: url)
        let generator = AVAssetImageGenerator(asset: asset)
        generator.appliesPreferredTrackTransform = true
        generator.maximumSize = CGSize(width: 1280, height: 1280)
        let duration = try await asset.load(.duration)
        let time = CMTime(seconds: max(1, duration.seconds * 0.1), preferredTimescale: 600)
        let (image, _) = try await generator.image(at: time)
        guard let data = UIImage(cgImage: image).jpegData(compressionQuality: 0.82) else { throw FlicksError.badResponse }
        return data
    }

    func url(for item: Int64) -> URL? {
        file(for: item).map { Self.directory.appending(path: $0.stored) }
    }

    /// Copies files in (off the main actor). Returns how many were new.
    @discardableResult
    func importFiles(_ urls: [URL]) async -> Int {
        importing += urls.count
        defer { importing -= urls.count }
        var added = 0
        for url in urls {
            guard let copied = await Self.copy(url) else { continue }
            if files.contains(where: { $0.id == copied.id }) {
                try? FileManager.default.removeItem(at: Self.directory.appending(path: copied.stored))
                continue
            }
            files.append(copied)
            added += 1
        }
        save()
        return added
    }

    @concurrent
    nonisolated private static func copy(_ url: URL) async -> File? {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let id = fingerprint(url) else { return nil }
        let size = (try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize).map { UInt64($0) } ?? 0
        let ext = url.pathExtension.isEmpty ? "mp4" : url.pathExtension
        let stored = "\(id.prefix(16)).\(ext)"
        let target = directory.appending(path: stored)
        if !FileManager.default.fileExists(atPath: target.path) {
            do { try FileManager.default.copyItem(at: url, to: target) } catch { return nil }
        }
        return File(
            id: id, filename: url.lastPathComponent, stored: stored, size: size,
            addedAt: Int64(Date().timeIntervalSince1970), name: NameParser.parse(url.lastPathComponent)
        )
    }

    /// SHA-256 of the size and the first and last MiB.
    nonisolated static func fingerprint(_ url: URL) -> String? {
        guard let handle = try? FileHandle(forReadingFrom: url) else { return nil }
        defer { try? handle.close() }
        var hasher = SHA256()
        let size = (try? handle.seekToEnd()) ?? 0
        hasher.update(data: withUnsafeBytes(of: size.bigEndian) { Data($0) })
        try? handle.seek(toOffset: 0)
        if let head = try? handle.read(upToCount: 1 << 20) { hasher.update(data: head) }
        if size > 2 << 20 {
            try? handle.seek(toOffset: size - (1 << 20))
            if let tail = try? handle.read(upToCount: 1 << 20) { hasher.update(data: tail) }
        }
        return hasher.finalize().map { String(format: "%02x", $0) }.joined()
    }

    func setProgress(_ item: Int64, _ progress: PlaybackProgress) {
        guard let index = files.firstIndex(where: { stableID($0.id) == item }) else { return }
        files[index].progress = progress
        Storage.save(files, "local.json")
    }

    /// Fix Match for a local file: its title, year, season and episode.
    func correct(_ item: Int64, name: ParsedName) {
        guard let index = files.firstIndex(where: { stableID($0.id) == item }) else { return }
        files[index].name = name
        files[index].corrected = true
        save()
    }

    func remove(_ item: Int64) {
        guard let index = files.firstIndex(where: { stableID($0.id) == item }) else { return }
        try? FileManager.default.removeItem(at: Self.directory.appending(path: files[index].stored))
        files.remove(at: index)
        save()
    }

    private func save() {
        Storage.save(files, "local.json")
        onChange?()
    }

    /// A stable negative item id from the fingerprint, so it never collides with a server item.
    func stableID(_ fingerprint: String) -> Int64 {
        let prefix = fingerprint.prefix(15)
        return -(Int64(prefix, radix: 16) ?? 1) - 1
    }
}
