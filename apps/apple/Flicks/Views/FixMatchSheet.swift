import FlicksKit
import SwiftUI

/// Fix Match and categories. On a server where this device is an admin: search TMDB and apply a
/// match, or edit the name, season, episode, category and tags (`PATCH /admin/items/{id}`).
/// For a file on this device: correct its name, season and episode locally.
struct FixMatchSheet: View {
    var title: Title
    @Environment(Library.self) private var library
    @Environment(\.dismiss) private var dismiss

    @State private var query = ""
    @State private var media = "all"
    @State private var results: [MatchCandidate] = []
    @State private var searching = false
    @State private var name = ""
    @State private var year = ""
    @State private var season = ""
    @State private var episode = ""
    @State private var category = ""
    @State private var tags = ""
    @State private var error: String?
    @State private var saved = 0
    @State private var working = false

    private var local: Source? { title.sources.first(where: \.isLocal) }
    private var editable: [Source] { title.sources.filter { library.adminServers.contains($0.server) && library.connection($0.server) != nil } }

    var body: some View {
        NavigationStack {
            List {
                if local == nil && editable.isEmpty {
                    Text("Fix Match needs an admin device on a server that's online. Pair this device as an admin with `flicks pair --admin`.")
                        .font(Theme.Font.callout)
                        .foregroundStyle(Theme.secondary)
                        .listRowBackground(Color.clear)
                }
                if local == nil && !editable.isEmpty {
                    Section("Search TMDB") {
                        HStack {
                            TextField("Title", text: $query).submitLabel(.search).onSubmit { Task { await search() } }
                            Picker("Kind", selection: $media) {
                                Text("All").tag("all")
                                Text("TV").tag("tv")
                                Text("Movie").tag("movie")
                            }
                            .labelsHidden()
                            .fixedSize()
                            if searching { ProgressView() }
                        }
                        ForEach(results) { candidate in
                            Button { Task { await apply(candidate) } } label: { CandidateRow(candidate: candidate) }
                                .buttonStyle(.plain)
                        }
                    }
                    .listRowBackground(Color.clear)
                    .listRowSeparatorTint(Theme.hairline)
                }
                if local != nil || !editable.isEmpty {
                    Section("Details") {
                        field("Title", $name)
                        field("Year", $year, numeric: true)
                        field("Season", $season, numeric: true)
                        field("Episode", $episode, numeric: true)
                        if local == nil {
                            field("Category", $category)
                            field("Tags", $tags, prompt: "comma, separated")
                        }
                    }
                    .listRowBackground(Color.clear)
                    .listRowSeparatorTint(Theme.hairline)
                    if local == nil {
                        Section {
                            Button("Reset to Automatic Match", role: .destructive) { Task { await reset() } }
                        }
                        .listRowBackground(Color.clear)
                    }
                }
                if let error {
                    Text(error).font(Theme.Font.callout).foregroundStyle(Theme.coral).listRowBackground(Color.clear)
                }
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .background(Theme.background)
            .navigationTitle("Fix Match")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel", systemImage: "xmark") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    if working {
                        ProgressView()
                    } else {
                        Button("Save", systemImage: "checkmark") { Task { await save() } }
                            .buttonStyle(.glassProminent)
                    .tint(Theme.accent)
                            .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty)
                    }
                }
            }
            .sensoryFeedback(.success, trigger: saved)
            .sensoryFeedback(.error, trigger: error)
        }
        .onAppear(perform: fill)
    }

    private func field(_ label: String, _ text: Binding<String>, numeric: Bool = false, prompt: String? = nil) -> some View {
        LabeledContent(label) {
            TextField(prompt ?? label, text: text)
                .multilineTextAlignment(.trailing)
                .keyboardType(numeric ? .numberPad : .default)
                .autocorrectionDisabled()
        }
    }

    private func fill() {
        let item = title.item
        query = item.title
        media = item.isEpisode ? "tv" : "movie"
        name = item.title
        year = item.year.map(String.init) ?? ""
        season = item.season.map(String.init) ?? ""
        episode = item.episode.map(String.init) ?? ""
        category = item.category ?? ""
        tags = (item.tags ?? []).joined(separator: ", ")
    }

    private func search() async {
        guard let connection = editable.first.flatMap({ library.connection($0.server) }) else { return }
        searching = true
        defer { searching = false }
        do {
            results = try await connection.searchMatches(query, media: media == "all" ? nil : media)
            error = results.isEmpty ? "No matches on TMDB." : nil
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func patchAll(_ patch: ItemPatch) async {
        working = true
        defer { working = false }
        do {
            for source in editable {
                guard let connection = library.connection(source.server) else { continue }
                try await connection.patch(item: source.item.id, patch)
            }
            await library.refresh()
            saved += 1
            dismiss()
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func apply(_ candidate: MatchCandidate) async {
        var patch = ItemPatch()
        patch.tmdbId = candidate.tmdbId
        patch.tmdbMedia = candidate.media
        if let s = Int(season) { patch.season = .set(s) }
        if let e = Int(episode) { patch.episode = .set(e) }
        await patchAll(patch)
    }

    private func reset() async {
        var patch = ItemPatch()
        patch.resetOverride = true
        await patchAll(patch)
    }

    private func save() async {
        let trimmed = name.trimmingCharacters(in: .whitespaces)
        if let local {
            library.local.correct(local.item.id, name: ParsedName(
                title: trimmed, year: Int(year), season: Int(season), episode: Int(episode), episodeTitle: local.item.episodeTitle
            ))
            saved += 1
            dismiss()
            return
        }
        var patch = ItemPatch()
        patch.title = trimmed
        patch.year = Int(year).map { .set($0) } ?? .clear
        patch.season = Int(season).map { .set($0) } ?? .clear
        patch.episode = Int(episode).map { .set($0) } ?? .clear
        patch.mediaType = Int(episode) != nil ? "tv" : nil
        let cat = category.trimmingCharacters(in: .whitespaces)
        patch.category = cat.isEmpty ? .clear : .set(cat)
        patch.tags = tags.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        await patchAll(patch)
    }
}

private struct CandidateRow: View {
    var candidate: MatchCandidate

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            AsyncImage(url: candidate.posterUrl.flatMap(URL.init(string:))) { image in
                image.resizable().scaledToFill()
            } placeholder: {
                Theme.placeholder
            }
            .frame(width: 46, height: 69)
            .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
            VStack(alignment: .leading, spacing: 3) {
                Text(candidate.title).font(Theme.Font.callout.weight(.semibold))
                Text([candidate.media == "tv" ? "TV" : "Movie", candidate.year.map(String.init)].compactMap { $0 }.joined(separator: " · "))
                    .font(Theme.Font.caption).foregroundStyle(Theme.secondary)
                if let overview = candidate.overview {
                    Text(overview).font(Theme.Font.caption).foregroundStyle(Theme.tertiary).lineLimit(2)
                }
            }
        }
        .padding(.vertical, 4)
        .contentShape(Rectangle())
    }
}
