import CryptoKit
import FlicksKit
import ImageIO
import SwiftUI
import UIKit

/// Signed artwork from `/artwork/{name}`: decoded images in memory, raw bytes on disk, at most
/// six fetches at once, and every decode and downsample off the main actor so scrolling never
/// waits on JPEG work.
@Observable
final class ArtworkStore {
    /// Fetches the bytes of an artwork name from the first of these servers that has it.
    @ObservationIgnored var fetcher: ((String, [String]) async throws -> Data)?

    @ObservationIgnored private let memory = NSCache<NSString, UIImage>()
    @ObservationIgnored private var inflight: [String: Task<UIImage?, Never>] = [:]
    @ObservationIgnored private let gate = Gate(limit: 6)
    nonisolated private static let disk: URL = {
        let dir = URL.cachesDirectory.appending(path: "Artwork", directoryHint: .isDirectory)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }()

    init() {
        memory.totalCostLimit = 160 << 20
    }

    private func key(_ name: String, _ pixels: Int) -> String { "\(name)@\(pixels)" }

    /// A decoded image already in memory, for showing without a frame of placeholder.
    func cached(_ name: String, pixels: Int) -> UIImage? {
        memory.object(forKey: key(name, pixels) as NSString)
    }

    func image(_ name: String, servers: [String], pixels: Int) async -> UIImage? {
        let cacheKey = key(name, pixels)
        if let image = memory.object(forKey: cacheKey as NSString) { return image }
        if let task = inflight[cacheKey] { return await task.value }
        let fetcher = fetcher
        let gate = gate
        let task = Task<UIImage?, Never> {
            if let image = await Self.decode(file: Self.disk.appending(path: name), pixels: pixels) { return image }
            await gate.enter()
            defer { Task { await gate.leave() } }
            guard let data = try? await fetcher?(name, servers) else { return nil }
            return await Self.store(data, name: name, pixels: pixels)
        }
        inflight[cacheKey] = task
        let image = await task.value
        inflight[cacheKey] = nil
        if let image {
            memory.setObject(image, forKey: cacheKey as NSString, cost: Int(image.size.width * image.size.height * image.scale * image.scale * 4))
        }
        return image
    }

    @concurrent
    nonisolated private static func store(_ data: Data, name: String, pixels: Int) async -> UIImage? {
        try? data.write(to: disk.appending(path: name), options: .atomic)
        return downsample(CGImageSourceCreateWithData(data as CFData, nil), pixels: pixels)
    }

    @concurrent
    nonisolated private static func decode(file: URL, pixels: Int) async -> UIImage? {
        guard FileManager.default.fileExists(atPath: file.path) else { return nil }
        return downsample(CGImageSourceCreateWithURL(file as CFURL, nil), pixels: pixels)
    }

    /// Decodes at most `pixels` on the long side, fully, so the first draw is free.
    nonisolated static func downsample(_ source: CGImageSource?, pixels: Int) -> UIImage? {
        guard let source else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: pixels,
        ]
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return nil }
        return UIImage(cgImage: image)
    }

    func clearDisk() {
        try? FileManager.default.removeItem(at: Self.disk)
        try? FileManager.default.createDirectory(at: Self.disk, withIntermediateDirectories: true)
        memory.removeAllObjects()
    }
}

/// A counting semaphore for async work.
actor Gate {
    private let limit: Int
    private var running = 0
    private var waiting: [CheckedContinuation<Void, Never>] = []

    init(limit: Int) { self.limit = limit }

    func enter() async {
        if running < limit {
            running += 1
            return
        }
        await withCheckedContinuation { waiting.append($0) }
    }

    func leave() {
        if waiting.isEmpty {
            running -= 1
        } else {
            waiting.removeFirst().resume()
        }
    }
}
