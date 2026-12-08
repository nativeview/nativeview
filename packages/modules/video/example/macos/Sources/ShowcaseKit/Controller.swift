import CNvAbi
import Foundation
import NativeViewHost
import NativeViewVideoApple
import NativeViewVideoAppleCore

/// Testable SwiftUI controller driving the macOS video showcase over `AppleVideoHost`
/// (`AVPlayer`) or `InMemoryVideoHost`.
@MainActor
public final class VideoShowcaseController: ObservableObject {
    public static let activeSurfaceId: UInt32 = 1
    public static let demoSeekTargetMs: UInt64 = 15_000
    private static let maxEventLogEntries = 80

    @Published public var mode: VideoBackendMode
    @Published public var draftUri: String = VideoSourcePreset.all[0].uri
    @Published public var fit: NvVideoTables.Values.VideoResizeMode = .contain
    @Published public var showControlsHint: Bool = true
    @Published public var volumeDraft: Double = 0.75

    @Published public private(set) var capabilities: VideoCapabilities?
    @Published public private(set) var sessionId: UInt32 = 0
    @Published public private(set) var activeSource: String = ""
    @Published public private(set) var snapshot: VideoPlaybackSnapshot?
    @Published public private(set) var lastOperation: String = "Ready"
    @Published public private(set) var lastError: String?
    @Published public private(set) var eventLog: [VideoEventLogEntry] = []

    private let surface = NvSurfaceToken(surface_id: activeSurfaceId, reload_gen: 1)
    private let appleHost: AppleVideoHost
    private let memoryHost: InMemoryVideoHost
    private let sinkBridge = VideoEventSinkBridge()
    private var nextEventId = 1

    public init(
        mode: VideoBackendMode = .appleHost,
        appleHost: AppleVideoHost = AppleVideoHost(isolated: true),
        memoryHost: InMemoryVideoHost = InMemoryVideoHost()
    ) {
        self.mode = mode
        self.appleHost = appleHost
        self.memoryHost = memoryHost

        let onEvent: @Sendable (NvSurfaceToken, DecodedVideoEvent) -> Void = { [weak self] _, decoded in
            if Thread.isMainThread {
                MainActor.assumeIsolated {
                    self?.recordDecodedEvent(decoded)
                }
            } else {
                Task { @MainActor [weak self] in
                    self?.recordDecodedEvent(decoded)
                }
            }
        }
        sinkBridge.setHandler(onEvent)

        let sink = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(sinkBridge).toOpaque(),
            emit_fn: videoDirectEventSinkTrampoline
        )
        appleHost.setEventSink(sink)
        memoryHost.setEventSink(sink)
        queryCapabilities()
    }

    deinit {
        sinkBridge.setHandler(nil)
        let empty = NvDirectEventSink(sink_ctx: nil, emit_fn: nil)
        appleHost.setEventSink(empty)
        memoryHost.setEventSink(empty)
    }

    /// Isolated `NvVideoAppleRegistryRef` used by `AppleVideoPlayerSurface` (`AVPlayerLayer`).
    public var appleRegistryRef: NvVideoAppleRegistryRef { appleHost.registryRef }

    private var activeHost: any HybridVideoHost {
        mode == .appleHost ? appleHost : memoryHost
    }

    /// Switches between live `AppleVideoHost` (`AVPlayer`) and `InMemoryVideoHost`.
    public func switchMode(_ newMode: VideoBackendMode) {
        guard newMode != mode else { return }
        if sessionId != 0 {
            try? activeHost.closeSession(surface: surface, sessionId: sessionId)
            sessionId = 0
            activeSource = ""
            snapshot = nil
        }
        mode = newMode
        lastError = nil
        lastOperation = "Switched to \(newMode.rawValue)"
        queryCapabilities()
    }

    /// Queries `capabilities` on the active host.
    public func queryCapabilities() {
        do {
            capabilities = try activeHost.capabilities(surface: surface)
            lastError = nil
            lastOperation = "Queried capabilities"
        } catch {
            lastError = formatVideoError(error)
            lastOperation = "Capabilities failed"
        }
    }

    /// Allocates a new video session. Creates before closing any prior session so invalid
    /// input leaves an existing active session undisturbed.
    public func createSession(
        uri: String? = nil,
        autoplay: Bool = false,
        muted: Bool = false,
        looping: Bool = false,
        progressIntervalMs: UInt32 = 0
    ) {
        let resolvedUri = uri ?? draftUri
        let config = VideoPlayerConfig(
            sourceUri: resolvedUri,
            autoplay: autoplay,
            muted: muted,
            looping: looping,
            allowBackgroundAudio: false,
            volume: Float(volumeDraft),
            playbackRate: 1.0,
            progressIntervalMs: progressIntervalMs
        )
        do {
            let newSid = try activeHost.createSession(surface: surface, config: config)
            if sessionId != 0 {
                try? activeHost.closeSession(surface: surface, sessionId: sessionId)
            }
            sessionId = newSid
            activeSource = resolvedUri
            lastError = nil
            refreshPlaybackState(label: "Created session #\(newSid)")
        } catch {
            lastError = formatVideoError(error)
            lastOperation = "Create session rejected"
        }
    }

    /// Replaces the active session's media URI via `setSource`.
    public func setSource(_ uri: String) {
        guard sessionId != 0 else {
            createSession(uri: uri)
            return
        }
        do {
            try activeHost.setSource(surface: surface, sessionId: sessionId, uri: uri)
            activeSource = uri
            lastError = nil
            refreshPlaybackState(label: "Updated source")
        } catch {
            lastError = formatVideoError(error)
            lastOperation = "Set source rejected"
        }
    }

    /// Starts or resumes playback on the active session.
    public func play() {
        guard requireSession(for: "Play") else { return }
        do {
            try activeHost.play(surface: surface, sessionId: sessionId)
            lastError = nil
            refreshPlaybackState(label: "Playing")
        } catch {
            lastError = formatVideoError(error)
            lastOperation = "Play rejected"
        }
    }

    /// Pauses playback on the active session.
    public func pause() {
        guard requireSession(for: "Pause") else { return }
        do {
            try activeHost.pause(surface: surface, sessionId: sessionId)
            lastError = nil
            refreshPlaybackState(label: "Paused")
        } catch {
            lastError = formatVideoError(error)
            lastOperation = "Pause rejected"
        }
    }

    /// Seeks the active session to `positionMs`.
    public func seekMs(_ positionMs: UInt64) {
        guard requireSession(for: "Seek") else { return }
        do {
            try activeHost.seekMs(surface: surface, sessionId: sessionId, positionMs: positionMs)
            lastError = nil
            refreshPlaybackState(label: "Seeked to \(formatDurationMs(positionMs))")
        } catch {
            lastError = formatVideoError(error)
            lastOperation = "Seek rejected"
        }
    }

    /// Updates linear audio volume (`0.0...1.0`, rejects non-finite).
    public func setVolume(_ volume: Float) {
        guard requireSession(for: "Set volume") else { return }
        do {
            try activeHost.setVolume(surface: surface, sessionId: sessionId, volume: volume)
            if volume.isFinite {
                volumeDraft = Double(min(max(volume, 0.0), 1.0))
            }
            lastError = nil
            refreshPlaybackState(label: "Updated volume")
        } catch {
            lastError = formatVideoError(error)
            lastOperation = "Set volume rejected"
        }
    }

    /// Updates mute state on the active session.
    public func setMuted(_ muted: Bool) {
        guard requireSession(for: "Set muted") else { return }
        do {
            try activeHost.setMuted(surface: surface, sessionId: sessionId, muted: muted)
            lastError = nil
            refreshPlaybackState(label: muted ? "Muted" : "Unmuted")
        } catch {
            lastError = formatVideoError(error)
            lastOperation = "Set muted rejected"
        }
    }

    /// Updates looping state on the active session.
    public func setLooping(_ looping: Bool) {
        guard requireSession(for: "Set looping") else { return }
        do {
            try activeHost.setLooping(surface: surface, sessionId: sessionId, looping: looping)
            lastError = nil
            refreshPlaybackState(label: looping ? "Looping enabled" : "Looping disabled")
        } catch {
            lastError = formatVideoError(error)
            lastOperation = "Set looping rejected"
        }
    }

    /// Updates playback speed multiplier (`> 0.0`, finite).
    public func setPlaybackRate(_ rate: Float) {
        guard requireSession(for: "Set playback rate") else { return }
        do {
            try activeHost.setPlaybackRate(surface: surface, sessionId: sessionId, rate: rate)
            lastError = nil
            refreshPlaybackState(label: String(format: "Playback rate %.2gx", rate))
        } catch {
            lastError = formatVideoError(error)
            lastOperation = "Set playback rate rejected"
        }
    }

    /// Updates background audio continuation policy on the active session.
    public func setAllowBackgroundAudio(_ allow: Bool) {
        guard requireSession(for: "Set background audio") else { return }
        do {
            try activeHost.setAllowBackgroundAudio(surface: surface, sessionId: sessionId, allow: allow)
            lastError = nil
            refreshPlaybackState(label: allow ? "Background audio enabled" : "Background audio disabled")
        } catch {
            lastError = formatVideoError(error)
            lastOperation = "Set background audio rejected"
        }
    }

    /// Updates the presentation resize mode (`contain`, `cover`, `fill`).
    public func setFit(_ mode: NvVideoTables.Values.VideoResizeMode) {
        fit = mode
        lastOperation = "Resize mode: \(videoResizeModeLabel(mode))"
    }

    /// Refreshes the 48-byte `VideoPlaybackSnapshot` from the active host.
    public func refreshPlaybackState(label: String = "Refreshed playback state") {
        guard requireSession(for: "Playback state") else { return }
        do {
            let next = try activeHost.playbackState(surface: surface, sessionId: sessionId)
            snapshot = next
            volumeDraft = Double(next.volume)
            lastError = nil
            lastOperation = label
        } catch {
            lastError = formatVideoError(error)
            lastOperation = "Playback state failed"
        }
    }

    /// Closes the active session cleanly and clears session-bound state.
    public func closeSession() {
        guard requireSession(for: "Close session") else { return }
        let closing = sessionId
        do {
            try activeHost.closeSession(surface: surface, sessionId: closing)
            sessionId = 0
            activeSource = ""
            snapshot = nil
            lastError = nil
            lastOperation = "Closed session #\(closing)"
        } catch {
            lastError = formatVideoError(error)
            lastOperation = "Close session failed"
        }
    }

    /// Runs a contract rejection probe without disturbing any existing active session.
    public func runValidationProbe(_ probe: VideoValidationProbe) {
        switch probe {
        case .javascriptScheme:
            probeInvalidUri("javascript:alert(1)", label: probe.rawValue)
        case .dataScheme:
            probeInvalidUri("data:video/mp4;base64,AAAA", label: probe.rawValue)
        case .embeddedNulUri:
            probeInvalidUri("https://example.com/bad\0clip.mp4", label: probe.rawValue)
        case .missingAuthority:
            probeInvalidUri("https:///no-host.mp4", label: probe.rawValue)
        case .zeroRate:
            probeInvalidRate(0.0, label: probe.rawValue)
        case .negativeRate:
            probeInvalidRate(-1.0, label: probe.rawValue)
        case .nonFiniteVolume:
            probeInvalidVolume(.nan, label: probe.rawValue)
        }
    }

    /// Simulates a periodic progress event when running the In-Memory Driver.
    public func simulateInMemoryProgress() {
        guard mode == .inMemory, requireSession(for: "Simulate progress") else { return }
        let currentPos = snapshot?.positionMs ?? 0
        let duration = snapshot?.durationMs ?? memoryHost.defaultDurationMs
        let nextPos = min(currentPos + 10_000, duration)
        let nextBuf = min(nextPos + 20_000, duration)
        do {
            try memoryHost.simulateProgress(
                surface: surface,
                sessionId: sessionId,
                positionMs: nextPos,
                bufferedMs: nextBuf
            )
            refreshPlaybackState(label: "Simulated progress")
        } catch {
            lastError = formatVideoError(error)
            lastOperation = "Simulate progress failed"
        }
    }

    /// Simulates end-of-stream completion when running the In-Memory Driver.
    public func simulateInMemoryEnded() {
        guard mode == .inMemory, requireSession(for: "Simulate ended") else { return }
        do {
            try memoryHost.simulateEnded(surface: surface, sessionId: sessionId)
            refreshPlaybackState(label: "Simulated end-of-item")
        } catch {
            lastError = formatVideoError(error)
            lastOperation = "Simulate ended failed"
        }
    }

    /// Simulates a decode failure when running the In-Memory Driver.
    public func simulateInMemoryError() {
        guard mode == .inMemory, requireSession(for: "Simulate error") else { return }
        do {
            try memoryHost.simulateError(
                surface: surface,
                sessionId: sessionId,
                code: ModStatus.ioError.rawValue,
                message: "Simulated decoder failure"
            )
            refreshPlaybackState(label: "Simulated error")
        } catch {
            lastError = formatVideoError(error)
            lastOperation = "Simulate error failed"
        }
    }

    /// Clears the decoded event log.
    public func clearEventLog() {
        eventLog.removeAll()
        lastOperation = "Cleared event log"
    }

    private func probeInvalidUri(_ badUri: String, label: String) {
        do {
            if sessionId != 0 {
                try activeHost.setSource(surface: surface, sessionId: sessionId, uri: badUri)
            } else {
                let sid = try activeHost.createSession(
                    surface: surface,
                    config: VideoPlayerConfig(sourceUri: badUri, volume: 1.0, playbackRate: 1.0)
                )
                try? activeHost.closeSession(surface: surface, sessionId: sid)
            }
            lastError = "Unexpectedly accepted \(label)"
            lastOperation = "Probe \(label)"
        } catch {
            lastError = "\(label): \(formatVideoError(error))"
            lastOperation = "Rejected \(label)"
        }
    }

    private func probeInvalidRate(_ badRate: Float, label: String) {
        do {
            if sessionId != 0 {
                try activeHost.setPlaybackRate(surface: surface, sessionId: sessionId, rate: badRate)
            } else {
                let sid = try activeHost.createSession(
                    surface: surface,
                    config: VideoPlayerConfig(
                        sourceUri: VideoSourcePreset.all[0].uri,
                        volume: 1.0,
                        playbackRate: badRate
                    )
                )
                try? activeHost.closeSession(surface: surface, sessionId: sid)
            }
            lastError = "Unexpectedly accepted \(label)"
            lastOperation = "Probe \(label)"
        } catch {
            lastError = "\(label): \(formatVideoError(error))"
            lastOperation = "Rejected \(label)"
        }
    }

    private func probeInvalidVolume(_ badVolume: Float, label: String) {
        do {
            if sessionId != 0 {
                try activeHost.setVolume(surface: surface, sessionId: sessionId, volume: badVolume)
            } else {
                let sid = try activeHost.createSession(
                    surface: surface,
                    config: VideoPlayerConfig(
                        sourceUri: VideoSourcePreset.all[0].uri,
                        volume: badVolume,
                        playbackRate: 1.0
                    )
                )
                try? activeHost.closeSession(surface: surface, sessionId: sid)
            }
            lastError = "Unexpectedly accepted \(label)"
            lastOperation = "Probe \(label)"
        } catch {
            lastError = "\(label): \(formatVideoError(error))"
            lastOperation = "Rejected \(label)"
        }
    }

    private func requireSession(for action: String) -> Bool {
        guard sessionId != 0 else {
            lastError = "\(action): \(formatVideoError(DirectError.status(ModStatus.notFound.rawValue)))"
            lastOperation = "\(action) requires an active session"
            return false
        }
        return true
    }

    private func recordDecodedEvent(_ decoded: DecodedVideoEvent) {
        let entry = VideoEventLogEntry(id: nextEventId, event: decoded)
        nextEventId += 1
        eventLog.insert(entry, at: 0)
        if eventLog.count > Self.maxEventLogEntries {
            eventLog.removeLast(eventLog.count - Self.maxEventLogEntries)
        }
        if sessionId != 0, let snap = try? activeHost.playbackState(surface: surface, sessionId: sessionId) {
            snapshot = snap
        }
    }
}
