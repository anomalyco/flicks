import FlicksKit
import SwiftUI

/// Paired servers with their status, and pairing new ones.
struct ServersView: View {
    @Environment(Library.self) private var library
    @State private var pairing = false

    var body: some View {
        NavigationStack {
            List {
                Section {
                    ForEach(library.servers) { ServerRow(server: $0) }
                    Button { pairing = true } label: {
                        Label("Pair a Server", systemImage: "plus")
                            .font(Theme.Font.callout.weight(.medium))
                            .padding(.vertical, 8)
                    }
                    .listRowBackground(Color.clear)
                    .listRowSeparatorTint(Theme.hairline)
                    Text("Each server is reached directly and checked against its own key. Run `flicks pair --user <name>` on a server, then scan its code or paste its link.")
                        .font(Theme.Font.caption)
                        .foregroundStyle(Theme.tertiary)
                        .listRowBackground(Color.clear)
                        .listRowSeparator(.hidden)
                }
                Section {
                    LabeledContent("Imported videos", value: "\(library.local.files.count)")
                        .listRowBackground(Color.clear)
                    LabeledContent("Downloads", value: "\(library.downloads.records.count)")
                        .listRowBackground(Color.clear)
                    Button("Clear Artwork Cache", role: .destructive) { library.artwork.clearDisk() }
                        .listRowBackground(Color.clear)
                } header: {
                    Text("This \(library.deviceName)")
                }
                .listRowSeparatorTint(Theme.hairline)
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .background(Theme.background)
            .navigationTitle("Servers")
            .toolbar {
                ToolbarItemGroup(placement: .topBarTrailing) {
                    Button("Refresh", systemImage: "arrow.clockwise") { Task { await library.refresh() } }
                    Button("Pair", systemImage: "plus") { pairing = true }
                }
            }
            .refreshable { await library.refresh() }
            .sheet(isPresented: $pairing) { PairSheet() }
        }
    }
}

private struct ServerRow: View {
    var server: ServerRecord
    @Environment(Library.self) private var library

    var body: some View {
        let status = library.status[server.key] ?? .connecting
        let count = library.titles.reduce(0) { $0 + $1.sources.filter { $0.server == server.key }.count }
        HStack(spacing: 14) {
            Image(systemName: "server.rack")
                .font(.system(size: 20))
                .foregroundStyle(Theme.secondary)
                .frame(width: 30)
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 8) {
                    Text(server.name).font(Theme.Font.headline)
                    if server.admin {
                        Text("Admin").font(Theme.Font.badge).foregroundStyle(Theme.secondary)
                    }
                }
                Text("\(server.user) · \(Address.host(server.addrs.first ?? "")) · \(count) file\(count == 1 ? "" : "s")")
                    .font(Theme.Font.caption)
                    .foregroundStyle(Theme.secondary)
                    .lineLimit(1)
            }
            Spacer()
            statusLabel(status)
        }
        .padding(.vertical, 8)
        .listRowBackground(Color.clear)
        .listRowSeparatorTint(Theme.hairline)
        .swipeActions {
            Button("Remove", systemImage: "trash", role: .destructive) { library.remove(server) }
        }
        .contextMenu {
            Button("Remove", systemImage: "trash", role: .destructive) { library.remove(server) }
        }
    }

    @ViewBuilder
    private func statusLabel(_ status: ServerStatus) -> some View {
        switch status {
        case .connecting:
            ProgressView().controlSize(.small)
        case let .online(latency):
            HStack(spacing: 6) {
                Circle().fill(Color.green).frame(width: 7, height: 7)
                Text("\(max(1, latency.milliseconds)) ms").font(Theme.Font.time).foregroundStyle(Theme.secondary)
            }
        case let .offline(message):
            Text("Offline").font(Theme.Font.caption).foregroundStyle(Theme.coral).help(message)
        }
    }
}
