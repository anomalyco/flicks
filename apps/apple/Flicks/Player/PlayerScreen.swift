import AVFoundation
import AVKit
import FlicksKit
import SwiftUI

/// Full-screen playback with quiet Liquid Glass controls: back, the title, AirPlay, Picture in
/// Picture and tracks along the top; large -10 / play / +10 in the middle; a thin scrub bar with
/// elapsed and remaining time along the bottom. Controls hide after 2.5 s of playback; a tap
/// brings them back. Drag down to close.
struct PlayerScreen: View {
    var request: PlaybackRequest
    @Environment(Library.self) private var library
    @Environment(\.dismiss) private var dismiss
    @State private var model = PlayerModel()
    @State private var controls = true
    @State private var hideTask: Task<Void, Never>?
    @State private var scrubbing: Double?
    @State private var drag: CGFloat = 0
    @State private var skipBack = 0
    @State private var skipAhead = 0
    @State private var playTaps = 0
    @Namespace private var glass

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            VideoSurface(model: model)
                .ignoresSafeArea()
                .contentShape(Rectangle())
                .onTapGesture { toggleControls() }
            if model.isBuffering && model.error == nil {
                ProgressView().controlSize(.large).tint(.white)
            }
            if let error = model.error {
                ErrorPanel(message: error) { close() }
            } else if controls {
                overlay.transition(.opacity)
            }
        }
        .offset(y: max(0, drag))
        .scaleEffect(1 - min(0.12, max(0, drag) / 2400))
        .simultaneousGesture(
            DragGesture(minimumDistance: 24)
                .onChanged { value in
                    guard scrubbing == nil, abs(value.translation.height) > abs(value.translation.width) else { return }
                    drag = value.translation.height
                }
                .onEnded { value in
                    if value.translation.height > 140 || value.predictedEndTranslation.height > 420 {
                        close()
                    } else {
                        withAnimation(Theme.Motion.snappy) { drag = 0 }
                    }
                }
        )
        .statusBarHidden(!controls)
        .persistentSystemOverlays(controls ? .automatic : .hidden)
        .animation(Theme.Motion.smooth, value: controls)
        .task { await start() }
        .onChange(of: model.isPlaying) { _, playing in if playing { scheduleHide() } }
        .onDisappear { model.close() }
        .sensoryFeedback(.impact(weight: .light), trigger: skipBack)
        .sensoryFeedback(.impact(weight: .light), trigger: skipAhead)
        .sensoryFeedback(.impact(weight: .medium), trigger: playTaps)
    }

    private func start() async {
        let titleID = request.title.id
        model.onProgress = { [library] ms, played in library.saveProgress(titleID, positionMs: ms, played: played) }
        do {
            let url = try await library.playbackURL(for: request.title)
            await model.load(url, startMs: request.startMs)
            scheduleHide()
        } catch {
            model.fail(error.localizedDescription)
        }
    }

    private func close() {
        model.close()
        dismiss()
    }

    private func toggleControls() {
        controls.toggle()
        if controls { scheduleHide() }
    }

    private func scheduleHide() {
        hideTask?.cancel()
        hideTask = Task {
            try? await Task.sleep(for: .seconds(2.5))
            guard !Task.isCancelled, model.isPlaying, scrubbing == nil else { return }
            controls = false
        }
    }

    private func poke() {
        controls = true
        scheduleHide()
    }

    // MARK: Overlay

    private var overlay: some View {
        VStack(spacing: 0) {
            topBar
            Spacer()
            transport
            Spacer()
            scrubber
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 12)
    }

    private var topBar: some View {
        GlassEffectContainer(spacing: 10) {
            HStack(spacing: 10) {
                Button { close() } label: {
                    Image(systemName: "chevron.down").font(.system(size: 17, weight: .semibold)).frame(width: 44, height: 44)
                }
                .buttonStyle(.plain)
                .glassEffect(.regular.interactive(), in: .circle)
                .accessibilityLabel("Close")

                VStack(alignment: .leading, spacing: 1) {
                    Text(request.heading).font(Theme.Font.headline).lineLimit(1)
                    if let sub = request.subheading {
                        Text(sub).font(Theme.Font.caption).foregroundStyle(Theme.secondary).lineLimit(1)
                    }
                }
                .padding(.horizontal, 16)
                .frame(height: 44)
                .glassEffect(.regular, in: .capsule)

                Spacer(minLength: 0)

                HStack(spacing: 0) {
                    RoutePicker().frame(width: 44, height: 44)
                    if model.pip != nil {
                        Button { model.togglePiP() } label: {
                            Image(systemName: "pip.enter").frame(width: 44, height: 44)
                        }
                        .buttonStyle(.plain)
                        .disabled(!model.pipPossible)
                        .accessibilityLabel("Picture in Picture")
                    }
                    trackMenu
                }
                .font(.system(size: 16, weight: .semibold))
                .padding(.horizontal, 4)
                .glassEffect(.regular.interactive(), in: .capsule)
            }
        }
    }

    private var trackMenu: some View {
        Menu {
            if let audible = model.audible, audible.options.count > 1 {
                Picker("Audio", selection: Binding(get: { model.selectedAudio }, set: { model.select($0, in: audible) })) {
                    ForEach(audible.options, id: \.self) { Text($0.displayName).tag(Optional($0)) }
                }
                .pickerStyle(.menu)
            }
            if let legible = model.legible {
                Picker("Subtitles", selection: Binding(get: { model.selectedSubtitle }, set: { model.select($0, in: legible) })) {
                    Text("Off").tag(AVMediaSelectionOption?.none)
                    ForEach(legible.options, id: \.self) { Text($0.displayName).tag(Optional($0)) }
                }
                .pickerStyle(.menu)
            }
            Picker("Speed", selection: $model.rate) {
                ForEach([0.5, 0.75, 1, 1.25, 1.5, 2] as [Float], id: \.self) { Text(rate($0)).tag($0) }
            }
            .pickerStyle(.menu)
        } label: {
            Image(systemName: "captions.bubble").frame(width: 44, height: 44)
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .onTapGesture { poke() }
        .accessibilityLabel("Audio, Subtitles and Speed")
    }

    private func rate(_ value: Float) -> String {
        value == 1 ? "Normal" : String(format: "%gx", value)
    }

    private var transport: some View {
        GlassEffectContainer(spacing: 28) {
            HStack(spacing: 28) {
                Button {
                    skipBack += 1
                    model.skip(-10)
                    poke()
                } label: {
                    Image(systemName: "gobackward.10").font(.system(size: 24, weight: .semibold)).frame(width: 64, height: 64)
                        .symbolEffect(.rotate.counterClockwise.byLayer, options: .speed(2), value: skipBack)
                }
                .buttonStyle(.plain)
                .glassEffect(.regular.interactive(), in: .circle)
                .glassEffectID("back", in: glass)
                .accessibilityLabel("Back 10 seconds")

                Button {
                    playTaps += 1
                    model.togglePlay()
                    poke()
                } label: {
                    Image(systemName: model.isPlaying ? "pause.fill" : "play.fill")
                        .font(.system(size: 34, weight: .semibold))
                        .frame(width: 88, height: 88)
                        .contentTransition(.symbolEffect(.replace))
                }
                .buttonStyle(.plain)
                .glassEffect(.regular.interactive(), in: .circle)
                .glassEffectID("play", in: glass)
                .accessibilityLabel(model.isPlaying ? "Pause" : "Play")

                Button {
                    skipAhead += 1
                    model.skip(10)
                    poke()
                } label: {
                    Image(systemName: "goforward.10").font(.system(size: 24, weight: .semibold)).frame(width: 64, height: 64)
                        .symbolEffect(.rotate.clockwise.byLayer, options: .speed(2), value: skipAhead)
                }
                .buttonStyle(.plain)
                .glassEffect(.regular.interactive(), in: .circle)
                .glassEffectID("ahead", in: glass)
                .accessibilityLabel("Ahead 10 seconds")
            }
        }
    }

    private var scrubber: some View {
        let shown = scrubbing ?? model.current
        return HStack(spacing: 14) {
            Text(Format.clock(shown)).font(Theme.Font.time).frame(minWidth: 52, alignment: .leading)
            ScrubBar(value: shown, duration: model.duration, scrubbing: $scrubbing) { model.seek(to: $0) }
            Text("-" + Format.clock(max(0, model.duration - shown))).font(Theme.Font.time).frame(minWidth: 58, alignment: .trailing)
        }
        .padding(.horizontal, 18)
        .frame(height: 50)
        .glassEffect(.regular, in: .capsule)
        .onChange(of: scrubbing) { _, value in if value == nil { scheduleHide() } else { hideTask?.cancel() } }
    }
}

/// A thin bar that thickens under the finger. Ticks a detent every 30 seconds while scrubbing.
private struct ScrubBar: View {
    var value: Double
    var duration: Double
    @Binding var scrubbing: Double?
    var commit: (Double) -> Void

    var body: some View {
        GeometryReader { proxy in
            let fraction = duration > 0 ? min(1, max(0, value / duration)) : 0
            let active = scrubbing != nil
            ZStack(alignment: .leading) {
                Capsule().fill(Color.white.opacity(0.25))
                Capsule().fill(Color.white).frame(width: max(0, proxy.size.width * fraction))
            }
            .frame(height: active ? 9 : 4)
            .frame(maxHeight: .infinity)
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { drag in
                        guard duration > 0 else { return }
                        scrubbing = min(1, max(0, drag.location.x / proxy.size.width)) * duration
                    }
                    .onEnded { _ in
                        if let scrubbing { commit(scrubbing) }
                        scrubbing = nil
                    }
            )
            .animation(Theme.Motion.snappy, value: active)
        }
        .frame(height: 30)
        .sensoryFeedback(.selection, trigger: scrubbing.map { Int($0 / 30) })
        .accessibilityElement()
        .accessibilityLabel("Position")
        .accessibilityValue(Text(Format.clock(value)))
        .accessibilityAdjustableAction { direction in
            commit(max(0, value + (direction == .increment ? 10 : -10)))
        }
    }
}

/// The video layer, with Picture in Picture wired to it.
private struct VideoSurface: UIViewRepresentable {
    var model: PlayerModel

    func makeUIView(context: Context) -> PlayerLayerView {
        let view = PlayerLayerView()
        view.playerLayer.player = model.player
        view.playerLayer.videoGravity = .resizeAspect
        view.backgroundColor = .black
        model.attach(view.playerLayer)
        return view
    }

    func updateUIView(_ view: PlayerLayerView, context: Context) {}
}

final class PlayerLayerView: UIView {
    override class var layerClass: AnyClass { AVPlayerLayer.self }
    var playerLayer: AVPlayerLayer { layer as! AVPlayerLayer }
}

private struct RoutePicker: UIViewRepresentable {
    func makeUIView(context: Context) -> AVRoutePickerView {
        let view = AVRoutePickerView()
        view.tintColor = .white
        view.activeTintColor = UIColor(Theme.accent)
        view.prioritizesVideoDevices = true
        return view
    }

    func updateUIView(_ view: AVRoutePickerView, context: Context) {}
}

private struct ErrorPanel: View {
    var message: String
    var close: () -> Void

    var body: some View {
        VStack(spacing: 14) {
            Image(systemName: "exclamationmark.triangle").font(.system(size: 28, weight: .semibold))
            Text("Can't play this").font(Theme.Font.headline)
            Text(message).font(Theme.Font.callout).foregroundStyle(Theme.secondary).multilineTextAlignment(.center)
            Button("Close", action: close).buttonStyle(.glass).controlSize(.large)
        }
        .padding(28)
        .frame(maxWidth: 380)
        .glassEffect(.regular, in: .rect(cornerRadius: 28))
        .padding()
    }
}
