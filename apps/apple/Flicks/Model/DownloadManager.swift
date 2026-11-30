import FlicksKit
import Foundation
import Observation

/// Offline copies of server files, fetched with signed 8 MiB Range requests into
/// Documents/Downloads, so a download pauses, resumes from where it stopped and survives
/// relaunch. Finished copies play with no server.
@Observable
final class DownloadManager {
    enum State: Codable, Equatable {
        case downloading
        case paused
        case done
        case failed(String)
    }

    struct Record: Codable, Identifiable, Equatable {
        var server: String
        var serverName: String
        var item: Item
        var titleID: String
        var received: UInt64
        var state: State
        var id: String { "\(server)/\(item.id)" }
        var total: UInt64 { item.size }
        var fraction: Double { total == 0 ? 0 : min(1, Double(received) / Double(total)) }
        var filename: String {
            let safe = String(server.unicodeScalars.filter { CharacterSet.alphanumerics.contains($0) }.prefix(12).map(Character.init))
            return "\(safe)-\(item.id).\(item.container.isEmpty ? "mp4" : item.container)"
        }
    }

    private(set) var records: [Record] = Storage.load([Record].self, "downloads.json") ?? []
    @ObservationIgnored private var tasks: [String: Task<Void, Never>] = [:]
    @ObservationIgnored private var lastSave = Date.distantPast

    nonisolated static let directory: URL = {
        let dir = URL.documentsDirectory.appending(path: "Downloads", directoryHint: .isDirectory)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }()

    init() {
        // Anything that was running when the app last quit is paused until asked again.
        for index in records.indices where records[index].state == .downloading { records[index].state = .paused }
    }

    func record(server: String, item: Int64) -> Record? { records.first { $0.server == server && $0.item.id == item } }

    func record(for title: Title) -> Record? {
        title.sources.lazy.compactMap { self.record(server: $0.server, item: $0.item.id) }.first
    }

    func fileURL(server: String, item: Int64) -> URL? {
        guard let record = record(server: server, item: item), record.state == .done else { return nil }
        return Self.directory.appending(path: record.filename)
    }

    func start(_ title: Title, source: Source, connection: Connection?) {
        if record(server: source.server, item: source.item.id) == nil {
            records.append(Record(server: source.server, serverName: source.serverName, item: source.item, titleID: title.id, received: 0, state: .paused))
        }
        resume(id: "\(source.server)/\(source.item.id)", connection: connection)
    }

    func resume(id: String, connection: Connection?) {
        guard let index = records.firstIndex(where: { $0.id == id }), records[index].state != .done else { return }
        guard let connection else {
            records[index].state = .failed("The server is offline.")
            return save()
        }
        records[index].state = .downloading
        save()
        let record = records[index]
        tasks[id]?.cancel()
        tasks[id] = Task { await self.run(record, connection: connection) }
    }

    func pause(id: String) {
        tasks[id]?.cancel()
        tasks[id] = nil
        update(id) { $0.state = .paused }
        save()
    }

    func delete(id: String) {
        tasks[id]?.cancel()
        tasks[id] = nil
        if let record = records.first(where: { $0.id == id }) {
            try? FileManager.default.removeItem(at: Self.directory.appending(path: record.filename))
        }
        records.removeAll { $0.id == id }
        save()
    }

    private func run(_ record: Record, connection: Connection) async {
        let file = Self.directory.appending(path: record.filename)
        do {
            var offset = try await Self.append(Data(), to: file)
            let total = record.total
            while offset < total {
                try Task.checkCancellation()
                let end = min(offset + (8 << 20) - 1, total - 1)
                let (data, _) = try await connection.read(file: record.item.id, start: offset, end: end)
                guard !data.isEmpty else { throw FlicksError.badResponse }
                offset = try await Self.append(data, to: file)
                let received = offset
                update(record.id) { $0.received = received }
                if Date().timeIntervalSince(lastSave) > 2 { save() }
            }
            update(record.id) { $0.state = .done }
        } catch is CancellationError {
            return
        } catch {
            if Task.isCancelled { return }
            update(record.id) { $0.state = .failed(error.localizedDescription) }
        }
        tasks[record.id] = nil
        save()
    }

    /// Appends a chunk off the main actor and returns the file's new length.
    @concurrent
    nonisolated private static func append(_ data: Data, to file: URL) async throws -> UInt64 {
        if !FileManager.default.fileExists(atPath: file.path) { FileManager.default.createFile(atPath: file.path, contents: nil) }
        let handle = try FileHandle(forWritingTo: file)
        defer { try? handle.close() }
        let end = try handle.seekToEnd()
        guard !data.isEmpty else { return end }
        try handle.write(contentsOf: data)
        return end + UInt64(data.count)
    }

    private func update(_ id: String, _ change: (inout Record) -> Void) {
        guard let index = records.firstIndex(where: { $0.id == id }) else { return }
        change(&records[index])
    }

    private func save() {
        lastSave = Date()
        Storage.save(records, "downloads.json")
    }
}
