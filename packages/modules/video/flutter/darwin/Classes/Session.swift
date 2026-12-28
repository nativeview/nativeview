import AVFoundation
import CoreMedia
import Foundation

final class VideoPlayerSession: NSObject {
    private enum SourceLifecycle {
        case idle
        case loading
        case prepared
        case failed
    }

    let sessionId: Int
    let player: AVPlayer
    weak var plugin: NvVideoFlutterPlugin?

    private(set) var sourceGen: Int = 0
    private(set) var resizeMode: Int = 0
    private(set) var resizeModeExplicitlySet: Bool = false
    private(set) var controlsEnabled: Bool = true
    private(set) var posterUri: String = ""
    private(set) var sampling: Int = 0
    private(set) var positionX: Double = 0.5
    private(set) var positionY: Double = 0.5
    private(set) var viewX: Double = 0.0
    private(set) var viewY: Double = 0.0
    private(set) var viewW: Double = 1.0
    private(set) var viewH: Double = 1.0
    private(set) var pipEnabled: Bool = false
    private(set) var pipRequestGen: Int = 0
    private(set) var presentationExplicitlySet: Bool = false
    private(set) var playbackRate: Float = 1.0
    private(set) var isPlaying: Bool = false
    private(set) var released: Bool = false
    private(set) var buffering: Bool = false

    private var observedItem: AVPlayerItem?
    private var sourceLifecycle: SourceLifecycle = .idle
    private var statusObs: NSKeyValueObservation?
    private var sizeObs: NSKeyValueObservation?
    private var loadedRangesObs: NSKeyValueObservation?
    private var bufferEmptyObs: NSKeyValueObservation?
    private var likelyKeepUpObs: NSKeyValueObservation?
    private var endObserver: NSObjectProtocol?
    private var failedObserver: NSObjectProtocol?
    private var timeObserver: Any?
    private var lastVideoWidth: Int = 0
    private var lastVideoHeight: Int = 0
    private var seekSerial: UInt64 = 0

    init(sessionId: Int, player: AVPlayer, plugin: NvVideoFlutterPlugin) {
        self.sessionId = sessionId
        self.player = player
        self.plugin = plugin
        super.init()
        player.actionAtItemEnd = .pause
    }

    deinit {
        statusObs?.invalidate()
        sizeObs?.invalidate()
        loadedRangesObs?.invalidate()
        bufferEmptyObs?.invalidate()
        likelyKeepUpObs?.invalidate()
        if let obs = endObserver {
            NotificationCenter.default.removeObserver(obs)
        }
        if let obs = failedObserver {
            NotificationCenter.default.removeObserver(obs)
        }
        if let obs = timeObserver {
            let targetPlayer = player
            if Thread.isMainThread {
                targetPlayer.removeTimeObserver(obs)
            } else {
                DispatchQueue.main.async {
                    targetPlayer.removeTimeObserver(obs)
                }
            }
        }
    }

    func loadSource(sourceGen: Int, url: URL) {
        detachItemObservers()
        stopPositionObserver()
        self.sourceGen = sourceGen
        self.sourceLifecycle = .loading
        self.isPlaying = false
        self.buffering = false
        self.lastVideoWidth = 0
        self.lastVideoHeight = 0
        self.seekSerial &+= 1

        let item = AVPlayerItem(url: url)
        self.observedItem = item
        let capturedGen = sourceGen

        statusObs = item.observe(\.status, options: [.initial, .new]) { [weak self] observed, _ in
            DispatchQueue.main.async {
                self?.handleItemStatus(observed, gen: capturedGen)
            }
        }
        sizeObs = item.observe(\.presentationSize, options: [.new]) { [weak self] observed, _ in
            DispatchQueue.main.async {
                self?.handlePresentationSize(observed, gen: capturedGen)
            }
        }
        loadedRangesObs = item.observe(\.loadedTimeRanges, options: [.new]) { [weak self] observed, _ in
            DispatchQueue.main.async {
                self?.handleLoadedRanges(observed, gen: capturedGen)
            }
        }
        bufferEmptyObs = item.observe(\.isPlaybackBufferEmpty, options: [.new]) { [weak self] observed, _ in
            DispatchQueue.main.async {
                self?.handleBufferEmpty(observed, gen: capturedGen)
            }
        }
        likelyKeepUpObs = item.observe(\.isPlaybackLikelyToKeepUp, options: [.new]) { [weak self] observed, _ in
            DispatchQueue.main.async {
                self?.handleLikelyKeepUp(observed, gen: capturedGen)
            }
        }
        endObserver = NotificationCenter.default.addObserver(
            forName: .AVPlayerItemDidPlayToEndTime,
            object: item,
            queue: .main
        ) { [weak self] _ in
            guard let self, !self.released, self.sourceGen == capturedGen, self.observedItem === item else { return }
            self.isPlaying = false
            self.buffering = false
            self.stopPositionObserver()
            self.plugin?.emitVideoEvent(
                "onCompletion",
                arguments: ["sessionId": self.sessionId, "sourceGen": capturedGen]
            )
        }
        failedObserver = NotificationCenter.default.addObserver(
            forName: .AVPlayerItemFailedToPlayToEndTime,
            object: item,
            queue: .main
        ) { [weak self] notification in
            guard let self, !self.released, self.sourceGen == capturedGen, self.observedItem === item else { return }
            let err = notification.userInfo?[AVPlayerItemFailedToPlayToEndTimeErrorKey] as? Error
            self.emitTerminalError(gen: capturedGen, error: err)
        }

        player.replaceCurrentItem(with: item)
    }

    func reset() {
        detachItemObservers()
        stopPositionObserver()
        sourceLifecycle = .idle
        isPlaying = false
        buffering = false
        lastVideoWidth = 0
        lastVideoHeight = 0
        seekSerial &+= 1
        player.pause()
        player.replaceCurrentItem(with: nil)
    }

    func start() {
        guard !released else { return }
        isPlaying = true
        player.playImmediately(atRate: playbackRate)
        startPositionObserver()
    }

    func pause() {
        guard !released else { return }
        isPlaying = false
        buffering = false
        player.pause()
        stopPositionObserver()
        emitCurrentPosition()
    }

    func seekTo(positionMs: Int64) {
        guard !released else { return }
        let clampedMs = max(Int64(0), positionMs)
        let targetTime = CMTimeMake(value: clampedMs, timescale: 1000)
        let capturedGen = sourceGen
        seekSerial &+= 1
        let serial = seekSerial
        player.seek(to: targetTime) { [weak self] _ in
            DispatchQueue.main.async {
                guard let self, !self.released, self.sourceGen == capturedGen, self.seekSerial == serial else { return }
                self.emitCurrentPosition()
                self.plugin?.emitVideoEvent(
                    "onSeekComplete",
                    arguments: ["sessionId": self.sessionId, "sourceGen": capturedGen]
                )
            }
        }
    }

    func setVolume(_ volume: Float) {
        guard !released else { return }
        let clamped = min(max(volume, 0.0), 1.0)
        player.volume = clamped
    }

    func setPlaybackRate(_ rate: Float) {
        guard !released else { return }
        playbackRate = rate
        if isPlaying {
            player.rate = rate
        }
    }

    func setResizeMode(_ mode: Int) {
        resizeMode = mode
        resizeModeExplicitlySet = true
    }

    func adoptInitialResizeMode(_ mode: Int) {
        guard !resizeModeExplicitlySet else { return }
        resizeMode = mode
    }

    func setPresentation(
        controls: Bool,
        posterUri: String,
        sampling: Int,
        positionX: Double? = nil,
        positionY: Double? = nil,
        viewX: Double? = nil,
        viewY: Double? = nil,
        viewW: Double? = nil,
        viewH: Double? = nil,
        pip: Bool? = nil,
        pipRequestGen: Int? = nil
    ) {
        self.controlsEnabled = controls
        self.posterUri = posterUri
        self.sampling = sampling
        if let v = positionX { self.positionX = v }
        if let v = positionY { self.positionY = v }
        if let v = viewX { self.viewX = v }
        if let v = viewY { self.viewY = v }
        if let v = viewW { self.viewW = v }
        if let v = viewH { self.viewH = v }
        if let v = pip { self.pipEnabled = v }
        if let v = pipRequestGen { self.pipRequestGen = v }
        self.presentationExplicitlySet = true
    }

    func adoptInitialPresentation(
        controls: Bool,
        posterUri: String,
        sampling: Int,
        positionX: Double = 0.5,
        positionY: Double = 0.5,
        viewX: Double = 0.0,
        viewY: Double = 0.0,
        viewW: Double = 1.0,
        viewH: Double = 1.0,
        pip: Bool = false,
        pipRequestGen: Int = 0
    ) {
        guard !presentationExplicitlySet else { return }
        self.controlsEnabled = controls
        self.posterUri = posterUri
        self.sampling = sampling
        self.positionX = positionX
        self.positionY = positionY
        self.viewX = viewX
        self.viewY = viewY
        self.viewW = viewW
        self.viewH = viewH
        self.pipEnabled = pip
        self.pipRequestGen = pipRequestGen
    }

    func release() {
        guard !released else { return }
        released = true
        reset()
    }

    func currentItemForTest() -> AVPlayerItem? {
        observedItem
    }

    func simulateItemStatusForTest(_ status: AVPlayerItem.Status, gen: Int, error: Error? = nil) {
        guard !released, sourceGen == gen, let item = observedItem else { return }
        switch status {
        case .readyToPlay:
            guard sourceLifecycle == .loading else { return }
            sourceLifecycle = .prepared
            emitPrepared(item: item, gen: gen)
        case .failed:
            emitTerminalError(gen: gen, error: error ?? item.error)
        case .unknown:
            break
        @unknown default:
            break
        }
    }

    func simulateBufferEmptyForTest(gen: Int) {
        guard !released, sourceGen == gen, isPlaying, !buffering else { return }
        buffering = true
        plugin?.emitVideoEvent("onBufferingStart", arguments: ["sessionId": sessionId, "sourceGen": gen])
    }

    private func handleItemStatus(_ item: AVPlayerItem, gen: Int) {
        guard !released, sourceGen == gen, observedItem === item else { return }
        switch item.status {
        case .readyToPlay:
            guard sourceLifecycle == .loading else { return }
            sourceLifecycle = .prepared
            emitPrepared(item: item, gen: gen)
        case .failed:
            emitTerminalError(gen: gen, error: item.error)
        case .unknown:
            break
        @unknown default:
            break
        }
    }

    private func emitPrepared(item: AVPlayerItem, gen: Int) {
        let durMs = Self.clampedMs(from: item.duration)
        let sz = item.presentationSize
        let w = sz.width > 0 ? Int(sz.width.rounded()) : 0
        let h = sz.height > 0 ? Int(sz.height.rounded()) : 0
        lastVideoWidth = w
        lastVideoHeight = h
        plugin?.notifyContainersVideoSize(sessionId: sessionId, width: w, height: h)
        plugin?.emitVideoEvent(
            "onPrepared",
            arguments: [
                "sessionId": sessionId,
                "sourceGen": gen,
                "durationMs": durMs,
                "width": w,
                "height": h,
            ]
        )
    }

    private func emitTerminalError(gen: Int, error: Error?) {
        guard !released, sourceGen == gen, sourceLifecycle != .failed else { return }
        sourceLifecycle = .failed
        isPlaying = false
        buffering = false
        stopPositionObserver()
        detachItemObservers()
        let nsErr = error as NSError?
        let code = nsErr?.code ?? VideoModStatus.ioError
        let msg = nsErr?.localizedDescription ?? "Video playback failed"
        plugin?.emitVideoEvent(
            "onError",
            arguments: [
                "sessionId": sessionId,
                "sourceGen": gen,
                "code": code,
                "message": msg,
            ]
        )
    }

    private func handlePresentationSize(_ item: AVPlayerItem, gen: Int) {
        guard !released, sourceGen == gen, observedItem === item else { return }
        let sz = item.presentationSize
        let w = sz.width > 0 ? Int(sz.width.rounded()) : 0
        let h = sz.height > 0 ? Int(sz.height.rounded()) : 0
        guard w > 0, h > 0, (w != lastVideoWidth || h != lastVideoHeight) else { return }
        lastVideoWidth = w
        lastVideoHeight = h
        plugin?.notifyContainersVideoSize(sessionId: sessionId, width: w, height: h)
        plugin?.emitVideoEvent(
            "onVideoSizeChanged",
            arguments: [
                "sessionId": sessionId,
                "sourceGen": gen,
                "width": w,
                "height": h,
            ]
        )
    }

    private func handleLoadedRanges(_ item: AVPlayerItem, gen: Int) {
        guard !released, sourceGen == gen, observedItem === item else { return }
        let durMs = Self.clampedMs(from: item.duration)
        guard durMs > 0, let range = item.loadedTimeRanges.last?.timeRangeValue else { return }
        let endMs = Self.clampedMs(from: CMTimeRangeGetEnd(range))
        let pct = min(100, max(0, Int((endMs * 100) / durMs)))
        plugin?.emitVideoEvent(
            "onBufferingUpdate",
            arguments: ["sessionId": sessionId, "sourceGen": gen, "percent": pct]
        )
    }

    private func handleBufferEmpty(_ item: AVPlayerItem, gen: Int) {
        guard !released, sourceGen == gen, observedItem === item else { return }
        if item.isPlaybackBufferEmpty && isPlaying && !buffering {
            buffering = true
            plugin?.emitVideoEvent(
                "onBufferingStart",
                arguments: ["sessionId": sessionId, "sourceGen": gen]
            )
        }
    }

    private func handleLikelyKeepUp(_ item: AVPlayerItem, gen: Int) {
        guard !released, sourceGen == gen, observedItem === item else { return }
        if item.isPlaybackLikelyToKeepUp && buffering {
            buffering = false
            plugin?.emitVideoEvent(
                "onBufferingEnd",
                arguments: ["sessionId": sessionId, "sourceGen": gen]
            )
        }
    }

    private func startPositionObserver() {
        stopPositionObserver()
        guard !released else { return }
        let interval = CMTimeMake(value: 200, timescale: 1000)
        timeObserver = player.addPeriodicTimeObserver(forInterval: interval, queue: .main) { [weak self] _ in
            self?.emitCurrentPosition()
        }
    }

    private func stopPositionObserver() {
        if let obs = timeObserver {
            player.removeTimeObserver(obs)
            timeObserver = nil
        }
    }

    private func emitCurrentPosition() {
        guard !released, let item = observedItem else { return }
        let posMs = Self.clampedMs(from: player.currentTime())
        let durMs = Self.clampedMs(from: item.duration)
        plugin?.emitVideoEvent(
            "onPositionUpdate",
            arguments: [
                "sessionId": sessionId,
                "sourceGen": sourceGen,
                "positionMs": posMs,
                "durationMs": durMs,
            ]
        )
    }

    private func detachItemObservers() {
        statusObs?.invalidate()
        statusObs = nil
        sizeObs?.invalidate()
        sizeObs = nil
        loadedRangesObs?.invalidate()
        loadedRangesObs = nil
        bufferEmptyObs?.invalidate()
        bufferEmptyObs = nil
        likelyKeepUpObs?.invalidate()
        likelyKeepUpObs = nil
        if let obs = endObserver {
            NotificationCenter.default.removeObserver(obs)
            endObserver = nil
        }
        if let obs = failedObserver {
            NotificationCenter.default.removeObserver(obs)
            failedObserver = nil
        }
        observedItem = nil
    }

    private static func clampedMs(from time: CMTime) -> Int64 {
        guard time.isNumeric else { return 0 }
        let sec = CMTimeGetSeconds(time)
        guard sec.isFinite, sec > 0 else { return 0 }
        let ms = sec * 1000.0
        guard ms.isFinite, ms < Double(Int64.max) else { return Int64.max }
        return Int64(ms)
    }
}
