import CNvAbi
import Foundation
import NativeViewHost
import NativeViewVideoApple
import NativeViewVideoAppleCore

/// Active host driver selected in the macOS video showcase.
public enum VideoBackendMode: String, CaseIterable, Identifiable, Sendable {
    case appleHost = "Apple AVPlayer"
    case inMemory = "In-Memory Driver"

    public var id: String { rawValue }
}

/// Selectable safe media URI preset.
public struct VideoSourcePreset: Identifiable, Equatable, Sendable {
    public let id: String
    public let label: String
    public let uri: String

    public static let all: [VideoSourcePreset] = [
        VideoSourcePreset(
            id: "preset-mp4",
            label: "Clip (HTTPS MP4)",
            uri: "https://cdn.nativeview.org/demo/intro.mp4"
        ),
        VideoSourcePreset(
            id: "preset-hls",
            label: "Stream (HTTPS HLS)",
            uri: "https://cdn.nativeview.org/demo/live.m3u8"
        ),
        VideoSourcePreset(
            id: "preset-file",
            label: "Local File",
            uri: "file:///tmp/nativeview-demo.mp4"
        ),
    ]
}

/// Supported playback speed presets exercised in the transport bar.
public let speedOptions: [Float] = [0.5, 1.0, 1.5, 2.0]

/// Maps single-source `NvVideoTables.Values.VideoResizeMode` to the Apple C-core resize enum.
public func appleResizeMode(for fit: NvVideoTables.Values.VideoResizeMode) -> NvAppleVideoResizeMode {
    switch fit {
    case .contain: return NV_APPLE_VIDEO_FIT_CONTAIN
    case .cover: return NV_APPLE_VIDEO_FIT_COVER
    case .fill: return NV_APPLE_VIDEO_FIT_FILL
    }
}

/// Human-readable label for a `VideoResizeMode`.
public func videoResizeModeLabel(_ fit: NvVideoTables.Values.VideoResizeMode) -> String {
    switch fit {
    case .contain: return "Contain"
    case .cover: return "Cover"
    case .fill: return "Fill"
    }
}

/// Contract validation rejection probes exercising single-source policy enforcement.
public enum VideoValidationProbe: String, CaseIterable, Identifiable, Sendable {
    case javascriptScheme = "Blocked javascript:"
    case dataScheme = "Blocked data:"
    case embeddedNulUri = "Embedded NUL URI"
    case missingAuthority = "Missing Host URI"
    case zeroRate = "Rate 0.0x"
    case negativeRate = "Rate -1.0x"
    case nonFiniteVolume = "NaN Volume"

    public var id: String { rawValue }
}

/// Validates a media URI against the single-source Apple C-core policy (`NV_VIDEO_MAX_URI_BYTES`).
public func isSafeAppleMediaUri(_ uri: String) -> Bool {
    let bytes = Array(uri.utf8)
    return bytes.withUnsafeBufferPointer { buf in
        nv_apple_video_is_safe_media_uri(
            buf.isEmpty ? nil : UnsafeRawPointer(buf.baseAddress!).assumingMemoryBound(to: CChar.self),
            buf.count
        )
    }
}

private struct InMemoryVideoSession {
    var ownerSurfaceId: UInt32
    var ownerReloadGen: UInt32
    var sourceUri: String
    var positionMs: UInt64
    var durationMs: UInt64
    var bufferedMs: UInt64
    var volume: Float
    var playbackRate: Float
    var videoWidth: UInt32
    var videoHeight: UInt32
    var state: VideoPlaybackState
    var autoplay: Bool
    var muted: Bool
    var looping: Bool
    var allowBackgroundAudio: Bool
    var progressIntervalMs: UInt32

    func matches(_ caller: NvSurfaceToken) -> Bool {
        let callerSid = (caller.surface_id & 0x00FF_FFFF) == 0 ? 0 : caller.surface_id
        let callerGen = callerSid == 0 ? 0 : caller.reload_gen
        if ownerSurfaceId == 0 || callerSid == 0 { return true }
        return ownerSurfaceId == callerSid && ownerReloadGen == callerGen
    }

    var ownerToken: NvSurfaceToken {
        NvSurfaceToken(surface_id: ownerSurfaceId, reload_gen: ownerSurfaceId == 0 ? 0 : ownerReloadGen)
    }

    func snapshot() -> VideoPlaybackSnapshot {
        VideoPlaybackSnapshot(
            positionMs: positionMs,
            durationMs: durationMs,
            bufferedMs: bufferedMs,
            volume: volume,
            playbackRate: playbackRate,
            videoWidth: videoWidth,
            videoHeight: videoHeight,
            state: state,
            muted: muted,
            looping: looping,
            allowBackgroundAudio: allowBackgroundAudio,
            reserved: 0
        )
    }
}

/// Deterministic offline `HybridVideoHost` emitting real Direct-FFI wire events via
/// `VideoHostRegistration.emit*` and validating URIs through `nv_apple_video_is_safe_media_uri`.
public final class InMemoryVideoHost: HybridVideoHost, @unchecked Sendable {
    private let lock = NSLock()
    private var nextSessionId: UInt32 = 1
    private var sessions: [UInt32: InMemoryVideoSession] = [:]
    private var eventSink = NvDirectEventSink(sink_ctx: nil, emit_fn: nil)

    public let defaultDurationMs: UInt64
    public let defaultWidth: UInt32
    public let defaultHeight: UInt32
    public let autoPrepare: Bool

    public init(
        defaultDurationMs: UInt64 = 120_000,
        defaultWidth: UInt32 = 1920,
        defaultHeight: UInt32 = 1080,
        autoPrepare: Bool = true
    ) {
        self.defaultDurationMs = defaultDurationMs
        self.defaultWidth = defaultWidth
        self.defaultHeight = defaultHeight
        self.autoPrepare = autoPrepare
    }

    public func setEventSink(_ sink: NvDirectEventSink) {
        lock.withLock { eventSink = sink }
    }

    public var sessionCount: Int {
        lock.withLock { sessions.count }
    }

    private func currentSink() -> NvDirectEventSink {
        lock.withLock { eventSink }
    }

    private func canonicalSurface(_ s: NvSurfaceToken) -> (UInt32, UInt32) {
        if (s.surface_id & 0x00FF_FFFF) == 0 {
            return (0, 0)
        }
        return (s.surface_id, s.reload_gen)
    }

    private func clampVolume(_ v: Float) throws -> Float {
        guard v.isFinite else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        return min(max(v, 0.0), 1.0)
    }

    private func validateRate(_ rate: Float) throws -> Float {
        guard rate.isFinite, rate > 0.0 else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        return rate
    }

    public func capabilities(surface _: NvSurfaceToken) throws -> VideoCapabilities {
        VideoCapabilities(
            supported: true,
            supportsHardwareDecode: false,
            supportsExternalTexture: true,
            supportsRateControl: true,
            supportsPip: false
        )
    }

    public func createSession(surface: NvSurfaceToken, config: VideoPlayerConfig) throws -> UInt32 {
        let volume = try clampVolume(config.volume)
        let rate = config.playbackRate == 0.0 ? Float(1.0) : try validateRate(config.playbackRate)
        if !config.sourceUri.isEmpty && !isSafeAppleMediaUri(config.sourceUri) {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        let (ownerSid, ownerGen) = canonicalSurface(surface)
        let (sid, target, hasUri, autoplay): (UInt32, NvSurfaceToken, Bool, Bool) = lock.withLock {
            var candidate = nextSessionId
            while candidate == 0 || sessions[candidate] != nil {
                candidate = candidate == UInt32.max ? 1 : candidate + 1
            }
            nextSessionId = candidate == UInt32.max ? 1 : candidate + 1
            let initialState: VideoPlaybackState = config.sourceUri.isEmpty ? .idle : .loading
            let session = InMemoryVideoSession(
                ownerSurfaceId: ownerSid,
                ownerReloadGen: ownerGen,
                sourceUri: config.sourceUri,
                positionMs: 0,
                durationMs: 0,
                bufferedMs: 0,
                volume: volume,
                playbackRate: rate,
                videoWidth: 0,
                videoHeight: 0,
                state: initialState,
                autoplay: config.autoplay,
                muted: config.muted,
                looping: config.looping,
                allowBackgroundAudio: config.allowBackgroundAudio,
                progressIntervalMs: config.progressIntervalMs
            )
            sessions[candidate] = session
            return (candidate, session.ownerToken, !config.sourceUri.isEmpty, config.autoplay)
        }

        if hasUri {
            let sink = currentSink()
            if sink.emit_fn != nil {
                _ = VideoHostRegistration.emitStateChanged(
                    sink: sink,
                    target: target,
                    sessionId: sid,
                    state: .loading
                )
            }
            if autoPrepare {
                prepareSession(sessionId: sid, autoplay: autoplay)
            }
        }
        return sid
    }

    public func closeSession(surface: NvSurfaceToken, sessionId: UInt32) throws {
        try lock.withLock {
            guard let session = sessions[sessionId], session.matches(surface) else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            sessions.removeValue(forKey: sessionId)
        }
    }

    public func setSource(surface: NvSurfaceToken, sessionId: UInt32, uri: String) throws {
        // Authorize ownership BEFORE validating URI (anti-oracle rule).
        let (target, autoplay): (NvSurfaceToken, Bool) = try lock.withLock {
            guard var session = sessions[sessionId], session.matches(surface) else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            guard isSafeAppleMediaUri(uri) else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            session.sourceUri = uri
            session.positionMs = 0
            session.durationMs = 0
            session.bufferedMs = 0
            session.videoWidth = 0
            session.videoHeight = 0
            session.state = .loading
            sessions[sessionId] = session
            return (session.ownerToken, session.autoplay)
        }

        let sink = currentSink()
        if sink.emit_fn != nil {
            _ = VideoHostRegistration.emitStateChanged(
                sink: sink,
                target: target,
                sessionId: sessionId,
                state: .loading
            )
        }
        if autoPrepare {
            prepareSession(sessionId: sessionId, autoplay: autoplay)
        }
    }

    public func play(surface: NvSurfaceToken, sessionId: UInt32) throws {
        let emitted: (NvSurfaceToken, Bool) = try lock.withLock {
            guard var session = sessions[sessionId], session.matches(surface) else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            if session.state == .failed {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            if session.state == .ended {
                session.positionMs = 0
            }
            let changed = session.state != .playing
            session.state = .playing
            sessions[sessionId] = session
            return (session.ownerToken, changed)
        }
        if emitted.1 {
            let sink = currentSink()
            if sink.emit_fn != nil {
                _ = VideoHostRegistration.emitStateChanged(
                    sink: sink,
                    target: emitted.0,
                    sessionId: sessionId,
                    state: .playing
                )
            }
        }
    }

    public func pause(surface: NvSurfaceToken, sessionId: UInt32) throws {
        let emitted: (NvSurfaceToken, Bool) = try lock.withLock {
            guard var session = sessions[sessionId], session.matches(surface) else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            if session.state == .failed {
                return (session.ownerToken, false)
            }
            let changed = session.state != .paused
            session.state = .paused
            sessions[sessionId] = session
            return (session.ownerToken, changed)
        }
        if emitted.1 {
            let sink = currentSink()
            if sink.emit_fn != nil {
                _ = VideoHostRegistration.emitStateChanged(
                    sink: sink,
                    target: emitted.0,
                    sessionId: sessionId,
                    state: .paused
                )
            }
        }
    }

    public func seekMs(surface: NvSurfaceToken, sessionId: UInt32, positionMs: UInt64) throws {
        let info: (NvSurfaceToken, UInt64, UInt64, UInt64) = try lock.withLock {
            guard var session = sessions[sessionId], session.matches(surface) else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            let clamped = session.durationMs > 0 ? min(positionMs, session.durationMs) : positionMs
            session.positionMs = clamped
            sessions[sessionId] = session
            return (session.ownerToken, clamped, session.durationMs, session.bufferedMs)
        }
        let sink = currentSink()
        if sink.emit_fn != nil {
            _ = VideoHostRegistration.emitProgress(
                sink: sink,
                target: info.0,
                sessionId: sessionId,
                positionMs: info.1,
                durationMs: info.2,
                bufferedMs: info.3
            )
        }
    }

    public func setVolume(surface: NvSurfaceToken, sessionId: UInt32, volume: Float) throws {
        try lock.withLock {
            guard var session = sessions[sessionId], session.matches(surface) else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            session.volume = try clampVolume(volume)
            sessions[sessionId] = session
        }
    }

    public func setMuted(surface: NvSurfaceToken, sessionId: UInt32, muted: Bool) throws {
        try lock.withLock {
            guard var session = sessions[sessionId], session.matches(surface) else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            session.muted = muted
            sessions[sessionId] = session
        }
    }

    public func setLooping(surface: NvSurfaceToken, sessionId: UInt32, looping: Bool) throws {
        try lock.withLock {
            guard var session = sessions[sessionId], session.matches(surface) else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            session.looping = looping
            sessions[sessionId] = session
        }
    }

    public func setPlaybackRate(surface: NvSurfaceToken, sessionId: UInt32, rate: Float) throws {
        try lock.withLock {
            guard var session = sessions[sessionId], session.matches(surface) else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            session.playbackRate = try validateRate(rate)
            sessions[sessionId] = session
        }
    }

    public func setAllowBackgroundAudio(surface: NvSurfaceToken, sessionId: UInt32, allow: Bool) throws {
        try lock.withLock {
            guard var session = sessions[sessionId], session.matches(surface) else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            session.allowBackgroundAudio = allow
            sessions[sessionId] = session
        }
    }

    public func setProgressIntervalMs(surface: NvSurfaceToken, sessionId: UInt32, intervalMs: UInt32) throws {
        try lock.withLock {
            guard var session = sessions[sessionId], session.matches(surface) else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            session.progressIntervalMs = intervalMs
            sessions[sessionId] = session
        }
    }

    public func playbackState(surface: NvSurfaceToken, sessionId: UInt32) throws -> VideoPlaybackSnapshot {
        try lock.withLock {
            guard let session = sessions[sessionId], session.matches(surface) else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            return session.snapshot()
        }
    }

    public func onSurfaceTeardown(surface: NvSurfaceToken) {
        let (sid, gen) = canonicalSurface(surface)
        guard sid != 0 else { return }
        lock.withLock {
            sessions = sessions.filter { !($0.value.ownerSurfaceId == sid && $0.value.ownerReloadGen == gen) }
        }
    }

    /// Simulates periodic progress on an active in-memory session and emits a wire `progress` event.
    public func simulateProgress(
        surface: NvSurfaceToken,
        sessionId: UInt32,
        positionMs: UInt64,
        bufferedMs: UInt64
    ) throws {
        let info: (NvSurfaceToken, UInt64, UInt64, UInt64) = try lock.withLock {
            guard var session = sessions[sessionId], session.matches(surface) else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            let dur = session.durationMs > 0 ? session.durationMs : defaultDurationMs
            session.durationMs = dur
            session.positionMs = min(positionMs, dur)
            session.bufferedMs = min(bufferedMs, dur)
            sessions[sessionId] = session
            return (session.ownerToken, session.positionMs, session.durationMs, session.bufferedMs)
        }
        let sink = currentSink()
        if sink.emit_fn != nil {
            _ = VideoHostRegistration.emitProgress(
                sink: sink,
                target: info.0,
                sessionId: sessionId,
                positionMs: info.1,
                durationMs: info.2,
                bufferedMs: info.3
            )
        }
    }

    /// Simulates end-of-item completion, honoring `looping` and emitting `ended` (+ `stateChanged` when not looping).
    public func simulateEnded(surface: NvSurfaceToken, sessionId: UInt32) throws {
        let info: (NvSurfaceToken, Bool) = try lock.withLock {
            guard var session = sessions[sessionId], session.matches(surface) else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            if session.looping {
                session.positionMs = 0
                session.state = .playing
            } else {
                session.positionMs = session.durationMs
                session.state = .ended
            }
            sessions[sessionId] = session
            return (session.ownerToken, session.looping)
        }
        let sink = currentSink()
        if sink.emit_fn != nil {
            _ = VideoHostRegistration.emitEnded(sink: sink, target: info.0, sessionId: sessionId)
            if !info.1 {
                _ = VideoHostRegistration.emitStateChanged(
                    sink: sink,
                    target: info.0,
                    sessionId: sessionId,
                    state: .ended
                )
            }
        }
    }

    /// Simulates a media decode failure and emits wire `error` and `stateChanged(.failed)` events.
    public func simulateError(
        surface: NvSurfaceToken,
        sessionId: UInt32,
        code: Int32,
        message: String
    ) throws {
        let target: NvSurfaceToken = try lock.withLock {
            guard var session = sessions[sessionId], session.matches(surface) else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            session.state = .failed
            sessions[sessionId] = session
            return session.ownerToken
        }
        let sink = currentSink()
        if sink.emit_fn != nil {
            _ = VideoHostRegistration.emitError(
                sink: sink,
                target: target,
                sessionId: sessionId,
                code: code,
                message: message
            )
            _ = VideoHostRegistration.emitStateChanged(
                sink: sink,
                target: target,
                sessionId: sessionId,
                state: .failed
            )
        }
    }

    private func prepareSession(sessionId: UInt32, autoplay: Bool) {
        let prepared: (NvSurfaceToken, VideoPlaybackState, UInt64, UInt32, UInt32)? = lock.withLock {
            guard var session = sessions[sessionId] else { return nil }
            session.durationMs = defaultDurationMs
            session.bufferedMs = min(defaultDurationMs / 3, defaultDurationMs)
            session.videoWidth = defaultWidth
            session.videoHeight = defaultHeight
            let nextState: VideoPlaybackState = autoplay ? .playing : .ready
            session.state = nextState
            sessions[sessionId] = session
            return (session.ownerToken, nextState, session.durationMs, session.videoWidth, session.videoHeight)
        }
        guard let prepared else { return }
        let sink = currentSink()
        if sink.emit_fn != nil {
            _ = VideoHostRegistration.emitReady(
                sink: sink,
                target: prepared.0,
                sessionId: sessionId,
                durationMs: prepared.2,
                width: prepared.3,
                height: prepared.4
            )
            _ = VideoHostRegistration.emitStateChanged(
                sink: sink,
                target: prepared.0,
                sessionId: sessionId,
                state: prepared.1
            )
        }
    }
}
