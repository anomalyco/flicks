import AVFoundation
import AVKit
import FlicksKit
import Observation

/// AVPlayer for one title: HLS from a Flicks server (adaptive across its transcode ladder,
/// hardware decode, AirPlay, Spatial Audio, Picture in Picture) or a local file. Reports progress
/// on pause, seek, every 15 seconds and on close.
@Observable
final class PlayerModel {
    let player = AVPlayer()
    private(set) var isPlaying = false
    private(set) var isBuffering = true
    private(set) var current: Double = 0
    private(set) var duration: Double = 0
    private(set) var error: String?
    private(set) var audible: AVMediaSelectionGroup?
    private(set) var legible: AVMediaSelectionGroup?
    private(set) var selectedAudio: AVMediaSelectionOption?
    private(set) var selectedSubtitle: AVMediaSelectionOption?
    private(set) var pipPossible = false
    var rate: Float = 1 {
        didSet { if isPlaying { player.rate = rate } }
    }

    @ObservationIgnored var onProgress: ((Int64, Bool) -> Void)?
    @ObservationIgnored private var timeObserver: Any?
    @ObservationIgnored private var lastReport = Date.distantPast
    private(set) var pip: AVPictureInPictureController?
    @ObservationIgnored private var pipObservation: NSKeyValueObservation?

    init() {
        try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .moviePlayback, policy: .longFormVideo)
        player.allowsExternalPlayback = true
        player.preventsDisplaySleepDuringVideoPlayback = true
    }

    func load(_ url: URL, startMs: Int64) async {
        try? AVAudioSession.sharedInstance().setActive(true)
        let asset = AVURLAsset(url: url)
        let item = AVPlayerItem(asset: asset)
        item.preferredForwardBufferDuration = 0
        player.replaceCurrentItem(with: item)
        if startMs > 0 {
            await player.seek(to: CMTime(value: startMs, timescale: 1000), toleranceBefore: .zero, toleranceAfter: .zero)
        }
        observe()
        player.playImmediately(atRate: rate)
        audible = try? await asset.loadMediaSelectionGroup(for: .audible)
        legible = try? await asset.loadMediaSelectionGroup(for: .legible)
        selectedAudio = audible.flatMap { item.currentMediaSelection.selectedMediaOption(in: $0) }
        selectedSubtitle = legible.flatMap { item.currentMediaSelection.selectedMediaOption(in: $0) }
    }

    func fail(_ message: String) {
        error = message
        isBuffering = false
    }

    private func observe() {
        if let timeObserver { player.removeTimeObserver(timeObserver) }
        timeObserver = player.addPeriodicTimeObserver(forInterval: CMTime(value: 1, timescale: 4), queue: .main) { [weak self] time in
            MainActor.assumeIsolated { self?.tick(time) }
        }
    }

    private func tick(_ time: CMTime) {
        let seconds = time.seconds
        if seconds.isFinite { current = seconds }
        if let d = player.currentItem?.duration.seconds, d.isFinite, d > 0 { duration = d }
        let playing = player.timeControlStatus == .playing
        if playing != isPlaying { isPlaying = playing }
        let buffering = player.timeControlStatus == .waitingToPlayAtSpecifiedRate
        if buffering != isBuffering { isBuffering = buffering }
        if let failure = player.currentItem?.error, error == nil { error = failure.localizedDescription }
        if playing, Date().timeIntervalSince(lastReport) > 15 { report() }
    }

    func report() {
        lastReport = Date()
        guard current > 0 else { return }
        let played = duration > 0 && current / duration > 0.95
        onProgress?(Int64(current * 1000), played)
    }

    func togglePlay() {
        if isPlaying {
            player.pause()
            isPlaying = false
            report()
        } else {
            if duration > 0, current >= duration - 0.5 { seek(to: 0) }
            player.playImmediately(atRate: rate)
            isPlaying = true
        }
    }

    func skip(_ seconds: Double) {
        seek(to: min(max(0, current + seconds), duration > 0 ? duration : .greatestFiniteMagnitude))
    }

    func seek(to seconds: Double) {
        current = seconds
        player.seek(to: CMTime(seconds: seconds, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero) { [weak self] done in
            guard done else { return }
            Task { @MainActor in self?.report() }
        }
    }

    func select(_ option: AVMediaSelectionOption?, in group: AVMediaSelectionGroup) {
        player.currentItem?.select(option, in: group)
        if group == audible { selectedAudio = option } else { selectedSubtitle = option }
    }

    /// Attaches the layer that draws the video, for Picture in Picture.
    func attach(_ layer: AVPlayerLayer) {
        guard pip == nil, AVPictureInPictureController.isPictureInPictureSupported() else { return }
        let controller = AVPictureInPictureController(playerLayer: layer)
        controller?.canStartPictureInPictureAutomaticallyFromInline = true
        pip = controller
        pipObservation = controller?.observe(\.isPictureInPicturePossible, options: [.initial, .new]) { [weak self] controller, _ in
            let possible = controller.isPictureInPicturePossible
            Task { @MainActor in self?.pipPossible = possible }
        }
    }

    func togglePiP() {
        guard let pip else { return }
        if pip.isPictureInPictureActive { pip.stopPictureInPicture() } else { pip.startPictureInPicture() }
    }

    func close() {
        report()
        player.pause()
        if let timeObserver { player.removeTimeObserver(timeObserver) }
        timeObserver = nil
        pipObservation = nil
        player.replaceCurrentItem(with: nil)
    }
}
