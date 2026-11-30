import CoreTransferable
import FlicksKit
import SwiftUI
import UniformTypeIdentifiers

enum AppTab: Hashable {
    case home, library, downloads, servers, search
}

/// Liquid Glass tabs on iPhone; on iPad the same tabs adapt to a sidebar.
struct RootView: View {
    @Environment(Library.self) private var library
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var tab: AppTab = .home
    @State private var dropTargeted = false
    @State private var pairLink: PairLinkSheet?

    var body: some View {
        TabView(selection: $tab) {
            Tab("Home", systemImage: "house", value: AppTab.home) { HomeView().tint(.white) }
            Tab("Library", systemImage: "rectangle.stack", value: AppTab.library) { LibraryView().tint(.white) }
            Tab("Downloads", systemImage: "arrow.down.circle", value: AppTab.downloads) { DownloadsView().tint(.white) }
            Tab("Servers", systemImage: "server.rack", value: AppTab.servers) { ServersView().tint(.white) }
            Tab(value: AppTab.search, role: .search) { SearchView().tint(.white) }
        }
        // The selected tab and sidebar row carry the brand orchid; everything inside stays white.
        .tint(Theme.accent)
        .tabViewStyle(.sidebarAdaptable)
        .tabBarMinimizeBehavior(.onScrollDown)
        .environment(\.metrics, Metrics(regular: sizeClass == .regular))
        .background(Theme.background.ignoresSafeArea())
        .task { await library.refresh() }
        .dropDestination(for: ImportedVideo.self) { videos, _ in
            Task { await library.local.importFiles(videos.map(\.url)) }
            return !videos.isEmpty
        } isTargeted: { dropTargeted = $0 }
        .overlay { if dropTargeted { DropHint() } }
        .animation(Theme.Motion.snappy, value: dropTargeted)
        .onChange(of: library.pendingLink) { _, link in
            if let link {
                pairLink = PairLinkSheet(link: link)
                library.pendingLink = nil
            }
        }
        .sheet(item: $pairLink) { PairSheet(initialLink: $0.link) }
    }
}

struct PairLinkSheet: Identifiable {
    let id = UUID()
    let link: String
}

/// A video dropped on the app (iPad drag and drop), copied out of the drag's temporary file.
struct ImportedVideo: Transferable {
    let url: URL

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .audiovisualContent) { received in
            let dir = URL.temporaryDirectory.appending(path: UUID().uuidString, directoryHint: .isDirectory)
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let copy = dir.appending(path: received.file.lastPathComponent)
            try FileManager.default.copyItem(at: received.file, to: copy)
            return ImportedVideo(url: copy)
        }
    }
}

private struct DropHint: View {
    var body: some View {
        VStack(spacing: 10) {
            Image(systemName: "arrow.down.to.line").font(.system(size: 34, weight: .semibold))
            Text("Drop videos to add them to Flicks").font(Theme.Font.headline)
        }
        .padding(28)
        .glassEffect(.regular, in: .rect(cornerRadius: 28))
        .transition(.scale(scale: 0.92).combined(with: .opacity))
    }
}

/// Opens player and detail screens from anywhere below it.
struct PlayAction {
    var perform: (PlaybackRequest) -> Void
    func callAsFunction(_ request: PlaybackRequest) { perform(request) }
}

extension EnvironmentValues {
    @Entry var play = PlayAction { _ in }
}

/// A navigation stack whose artwork zooms into title detail and the player.
struct BrowseStack<Root: View>: View {
    @ViewBuilder var root: Root
    @Environment(Library.self) private var library
    @Namespace private var zoom
    @State private var playing: PlaybackRequest?

    var body: some View {
        NavigationStack {
            root
                .navigationDestination(for: Route.self) { route in
                    TitleDetailView(route: route)
                        .navigationTransition(.zoom(sourceID: route.id, in: zoom))
                }
        }
        .environment(\.zoomNamespace, zoom)
        .environment(\.play, PlayAction { playing = $0 })
        .fullScreenCover(item: $playing) { request in
            PlayerScreen(request: request)
                .environment(library)
                .navigationTransition(.zoom(sourceID: request.transitionID, in: zoom))
        }
    }
}

/// Import from Files: a toolbar button and its picker.
struct ImportButton: View {
    @Environment(Library.self) private var library
    @State private var picking = false

    var body: some View {
        Button("Import Videos", systemImage: "plus") { picking = true }
            .fileImporter(isPresented: $picking, allowedContentTypes: [.movie, .audiovisualContent], allowsMultipleSelection: true) { result in
                if case let .success(urls) = result { Task { await library.local.importFiles(urls) } }
            }
    }
}
