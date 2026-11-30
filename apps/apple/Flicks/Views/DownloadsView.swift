import FlicksKit
import SwiftUI

/// Downloads and this device's imported files, as rows with hairlines.
struct DownloadsView: View {
    @Environment(Library.self) private var library
    @Environment(\.metrics) private var m

    var body: some View {
        BrowseStack {
            List {
                let downloads = library.downloads.records
                if downloads.isEmpty && library.local.files.isEmpty {
                    VStack(spacing: 10) {
                        Image(systemName: "arrow.down.circle").font(.system(size: 36, weight: .light)).foregroundStyle(Theme.tertiary)
                        Text("No downloads").font(Theme.Font.headline)
                        Text("Download episodes and movies from a title's page to watch them offline, or import videos from Files.")
                            .font(Theme.Font.callout).foregroundStyle(Theme.secondary).multilineTextAlignment(.center)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 80)
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
                }
                if !downloads.isEmpty {
                    Section("Downloads") {
                        ForEach(downloads) { DownloadRow(record: $0) }
                    }
                }
                if !library.local.files.isEmpty {
                    Section("On This \(library.deviceName)") {
                        ForEach(library.local.files) { LocalRow(file: $0) }
                    }
                }
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .background(Theme.background)
            .navigationTitle("Downloads")
            .toolbar { ToolbarItem(placement: .topBarTrailing) { ImportButton() } }
        }
    }
}

private struct DownloadRow: View {
    var record: DownloadManager.Record
    @Environment(Library.self) private var library
    @Environment(\.play) private var play

    var body: some View {
        let title = library.title(record.titleID)
        HStack(spacing: 14) {
            ArtworkView(name: record.item.still ?? record.item.backdrop, servers: [record.server], aspect: 16 / 9, pixels: 400,
                        radius: 6, fallback: nil)
                .frame(width: 112)
            VStack(alignment: .leading, spacing: 3) {
                Text(record.item.title).font(Theme.Font.callout.weight(.medium)).lineLimit(1)
                if let s = record.item.season, let e = record.item.episode {
                    Text("S\(s) · E\(e)" + (record.item.episodeTitle.map { " · \($0)" } ?? "")).font(Theme.Font.caption).foregroundStyle(Theme.secondary).lineLimit(1)
                }
                Group {
                    switch record.state {
                    case .done: Text("\(Format.bytes(record.total)) · \(record.serverName)")
                    case .downloading: Text("\(Format.bytes(record.received)) of \(Format.bytes(record.total))")
                    case .paused: Text("Paused · \(Int(record.fraction * 100))%")
                    case let .failed(message): Text(message).foregroundStyle(Theme.coral)
                    }
                }
                .font(Theme.Font.caption)
                .foregroundStyle(Theme.tertiary)
                .lineLimit(1)
                if record.state != .done { ProgressBar(fraction: record.fraction, height: 3).padding(.top, 3) }
            }
            Spacer(minLength: 0)
            control(title)
        }
        .padding(.vertical, 6)
        .listRowBackground(Color.clear)
        .listRowSeparatorTint(Theme.hairline)
        .swipeActions {
            Button("Delete", systemImage: "trash", role: .destructive) { library.downloads.delete(id: record.id) }
        }
        .animation(Theme.Motion.smooth, value: record.state)
    }

    @ViewBuilder
    private func control(_ title: Title?) -> some View {
        let symbol: String = switch record.state {
        case .done: "play.fill"
        case .downloading: "pause.fill"
        case .paused, .failed: "arrow.down"
        }
        Button {
            switch record.state {
            case .done: if let title { play(library.request(for: title, transitionID: "download-\(record.id)")) }
            case .downloading: library.downloads.pause(id: record.id)
            case .paused, .failed: library.downloads.resume(id: record.id, connection: library.connection(record.server))
            }
        } label: {
            Image(systemName: symbol).font(.system(size: 15, weight: .bold)).frame(width: 40, height: 40)
                .contentTransition(.symbolEffect(.replace))
        }
        .buttonStyle(.plain)
        .glassEffect(.regular.interactive(), in: .circle)
        .zoomSource("download-\(record.id)")
    }
}

private struct LocalRow: View {
    var file: LocalLibrary.File
    @Environment(Library.self) private var library
    @Environment(\.play) private var play

    var body: some View {
        let title = library.titles.first { $0.sources.contains { $0.isLocal && $0.item.oshash == file.id } }
        HStack(spacing: 14) {
            ArtworkView(name: "local-\(file.id.prefix(16)).jpg", servers: [], aspect: 16 / 9, pixels: 400, radius: 6)
                .frame(width: 112)
            VStack(alignment: .leading, spacing: 3) {
                Text(file.name.title).font(Theme.Font.callout.weight(.medium)).lineLimit(1)
                Text([file.name.season.map { "S\($0)" }, file.name.episode.map { "E\($0)" }, file.name.episodeTitle, file.name.year.map(String.init)]
                    .compactMap { $0 }.joined(separator: " · "))
                    .font(Theme.Font.caption).foregroundStyle(Theme.secondary).lineLimit(1)
                Text("\(Format.bytes(file.size)) · \(file.filename)").font(Theme.Font.caption).foregroundStyle(Theme.tertiary).lineLimit(1)
            }
            Spacer(minLength: 0)
            if let title {
                Button { play(library.request(for: title, transitionID: "local-\(file.id)")) } label: {
                    Image(systemName: "play.fill").font(.system(size: 15, weight: .bold)).frame(width: 40, height: 40)
                }
                .buttonStyle(.plain)
                .glassEffect(.regular.interactive(), in: .circle)
                .zoomSource("local-\(file.id)")
            }
        }
        .padding(.vertical, 6)
        .listRowBackground(Color.clear)
        .listRowSeparatorTint(Theme.hairline)
        .swipeActions {
            Button("Delete", systemImage: "trash", role: .destructive) {
                if let item = title?.sources.first(where: \.isLocal)?.item.id { library.local.remove(item) }
            }
        }
    }
}
