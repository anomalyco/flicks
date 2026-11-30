import FlicksKit
import SwiftUI

/// Pairs with a server: scan its QR code or paste its `flicks://pair?…` link, optionally with
/// an address to try first (a tunnel name or a LAN IP the link doesn't list).
struct PairSheet: View {
    var initialLink: String = ""
    @Environment(Library.self) private var library
    @Environment(\.dismiss) private var dismiss
    @State private var link = ""
    @State private var address = ""
    @State private var scanning = false
    @State private var working = false
    @State private var error: String?
    @State private var paired: ServerRecord?

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 22) {
                    VStack(alignment: .leading, spacing: 8) {
                        Image("Mark").resizable().scaledToFit().frame(width: 48)
                        Text("Pair with a Flicks server").font(Theme.Font.display).font(.title)
                        Text("On the server, run `flicks pair --user <name>`. Scan the QR code it prints, or paste its link.")
                            .font(Theme.Font.callout)
                            .foregroundStyle(Theme.secondary)
                    }

                    Button { scanning = true } label: {
                        Label("Scan QR Code", systemImage: "qrcode.viewfinder").frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.glassProminent)
                    .tint(Theme.accent)
                    .controlSize(.large)

                    VStack(alignment: .leading, spacing: 8) {
                        Text("Pairing link").font(Theme.Font.caption).foregroundStyle(Theme.secondary)
                        HStack {
                            TextField("flicks://pair?…", text: $link, axis: .vertical)
                                .lineLimit(1...3)
                                .textInputAutocapitalization(.never)
                                .autocorrectionDisabled()
                                .font(.callout.monospaced())
                            PasteButton(payloadType: String.self) { strings in
                                if let first = strings.first { link = first }
                            }
                            .labelStyle(.iconOnly)
                            .buttonBorderShape(.circle)
                        }
                        Divider().overlay(Theme.hairline)
                    }

                    VStack(alignment: .leading, spacing: 8) {
                        Text("Address to try first (optional)").font(Theme.Font.caption).foregroundStyle(Theme.secondary)
                        TextField("nas.local:7686 or https://flicks.example.com", text: $address)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .keyboardType(.URL)
                            .font(.callout.monospaced())
                        Divider().overlay(Theme.hairline)
                    }

                    if let error {
                        Text(error).font(Theme.Font.callout).foregroundStyle(Theme.coral)
                    }
                    if let paired {
                        Label("Paired with \(paired.name) as \(paired.user)", systemImage: "checkmark.circle.fill")
                            .font(Theme.Font.headline)
                            .foregroundStyle(.green)
                    }
                }
                .padding(24)
            }
            .background(Theme.background)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel", systemImage: "xmark") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    if working {
                        ProgressView()
                    } else {
                        Button("Pair", systemImage: "checkmark") { Task { await pair() } }
                            .buttonStyle(.glassProminent)
                    .tint(Theme.accent)
                            .disabled(PairLink(link) == nil)
                    }
                }
            }
            .sheet(isPresented: $scanning) {
                QRScannerView { code in
                    scanning = false
                    link = code
                    Task { await pair(code) }
                }
                .ignoresSafeArea()
            }
            .sensoryFeedback(.success, trigger: paired)
            .sensoryFeedback(.error, trigger: error)
        }
        .onAppear {
            guard link.isEmpty, !initialLink.isEmpty else { return }
            link = initialLink
            if PairLink(initialLink) != nil { Task { await pair(initialLink) } }
        }
    }

    private func pair(_ text: String? = nil) async {
        guard !working else { return }
        working = true
        error = nil
        defer { working = false }
        do {
            paired = try await library.pair(link: text ?? link, address: address)
            try? await Task.sleep(for: .milliseconds(700))
            dismiss()
        } catch {
            self.error = error.localizedDescription
        }
    }
}
