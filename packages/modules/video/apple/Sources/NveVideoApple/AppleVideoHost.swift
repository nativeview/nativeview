import CNveAbi
import Foundation
import NveHost
import NveHostAbi
import NveVideoAppleCore

/// Native Apple (`AVFoundation`) Direct-FFI Video host leaf (`interface_id = 0x001C`,
/// `surface_scoped = true`) backed by `NveVideoAppleCore`.
public final class AppleVideoHost: HybridVideoHost, @unchecked Sendable {
    private let registry: NveVideoAppleRegistryRef
    private let ownsRegistry: Bool
    private let sinkLock = NSLock()
    private var eventSink = NveDirectEventSink(sink_ctx: nil, emit_fn: nil)

    public init(isolated: Bool = false) {
        if isolated {
            self.registry = nve_video_apple_registry_create()
            self.ownsRegistry = true
        } else {
            self.registry = nve_video_apple_shared_registry()
            self.ownsRegistry = false
        }
    }

    deinit {
        setEventSink(NveDirectEventSink(sink_ctx: nil, emit_fn: nil))
        if ownsRegistry {
            nve_video_apple_registry_destroy(registry)
        }
    }

    public var registryRef: NveVideoAppleRegistryRef { registry }

    public func setEventSink(_ sink: NveDirectEventSink) {
        sinkLock.lock()
        eventSink = sink
        sinkLock.unlock()

        if sink.emit_fn != nil {
            var cb = NveVideoAppleEventCallbacks()
            cb.ctx = Unmanaged.passUnretained(self).toOpaque()
            cb.on_ready = { ctx, sid, gen, sessionId, durMs, w, h in
                guard let ctx else { return }
                let host = Unmanaged<AppleVideoHost>.fromOpaque(ctx).takeUnretainedValue()
                let s = host.currentSink()
                guard s.emit_fn != nil else { return }
                _ = VideoHostRegistration.emitReady(
                    sink: s,
                    target: NveSurfaceToken(surface_id: sid, reload_gen: sid == 0 ? 0 : gen),
                    sessionId: sessionId,
                    durationMs: durMs,
                    width: w,
                    height: h
                )
            }
            cb.on_state_changed = { ctx, sid, gen, sessionId, rawState in
                guard let ctx, let st = VideoPlaybackState(rawValue: rawState) else { return }
                let host = Unmanaged<AppleVideoHost>.fromOpaque(ctx).takeUnretainedValue()
                let s = host.currentSink()
                guard s.emit_fn != nil else { return }
                _ = VideoHostRegistration.emitStateChanged(
                    sink: s,
                    target: NveSurfaceToken(surface_id: sid, reload_gen: sid == 0 ? 0 : gen),
                    sessionId: sessionId,
                    state: st
                )
            }
            cb.on_progress = { ctx, sid, gen, sessionId, posMs, durMs, bufMs in
                guard let ctx else { return }
                let host = Unmanaged<AppleVideoHost>.fromOpaque(ctx).takeUnretainedValue()
                let s = host.currentSink()
                guard s.emit_fn != nil else { return }
                _ = VideoHostRegistration.emitProgress(
                    sink: s,
                    target: NveSurfaceToken(surface_id: sid, reload_gen: sid == 0 ? 0 : gen),
                    sessionId: sessionId,
                    positionMs: posMs,
                    durationMs: durMs,
                    bufferedMs: bufMs
                )
            }
            cb.on_ended = { ctx, sid, gen, sessionId in
                guard let ctx else { return }
                let host = Unmanaged<AppleVideoHost>.fromOpaque(ctx).takeUnretainedValue()
                let s = host.currentSink()
                guard s.emit_fn != nil else { return }
                _ = VideoHostRegistration.emitEnded(
                    sink: s,
                    target: NveSurfaceToken(surface_id: sid, reload_gen: sid == 0 ? 0 : gen),
                    sessionId: sessionId
                )
            }
            cb.on_error = { ctx, sid, gen, sessionId, code, ptr, len in
                guard let ctx else { return }
                let host = Unmanaged<AppleVideoHost>.fromOpaque(ctx).takeUnretainedValue()
                let s = host.currentSink()
                guard s.emit_fn != nil else { return }
                let msg: String
                if let ptr, len > 0 {
                    msg = String(
                        decoding: UnsafeBufferPointer(
                            start: UnsafeRawPointer(ptr).assumingMemoryBound(to: UInt8.self),
                            count: len
                        ),
                        as: UTF8.self
                    )
                } else {
                    msg = "Video playback failed"
                }
                _ = VideoHostRegistration.emitError(
                    sink: s,
                    target: NveSurfaceToken(surface_id: sid, reload_gen: sid == 0 ? 0 : gen),
                    sessionId: sessionId,
                    code: code,
                    message: msg
                )
            }
            nve_video_apple_set_callbacks(registry, &cb)
        } else {
            nve_video_apple_clear_callbacks(registry, Unmanaged.passUnretained(self).toOpaque())
        }
    }

    private func currentSink() -> NveDirectEventSink {
        sinkLock.lock()
        let s = eventSink
        sinkLock.unlock()
        return s
    }

    private func check(_ st: Int32) throws {
        if st != NVE_VIDEO_APPLE_OK {
            throw DirectError.status(st)
        }
    }

    public func capabilities(surface _: NveSurfaceToken) throws -> VideoCapabilities {
        var sup = false
        var hw = false
        var ext = false
        var rate = false
        var pip = false
        nve_video_apple_capabilities(&sup, &hw, &ext, &rate, &pip)
        return VideoCapabilities(
            supported: sup,
            supportsHardwareDecode: hw,
            supportsExternalTexture: ext,
            supportsRateControl: rate,
            supportsPip: pip
        )
    }

    public func createSession(surface: NveSurfaceToken, config: VideoPlayerConfig) throws -> UInt32 {
        let bytes = Array(config.sourceUri.utf8)
        var sid: UInt32 = 0
        let st: Int32 = bytes.withUnsafeBufferPointer { buf in
            var raw = NveVideoAppleConfig()
            raw.source_uri = buf.isEmpty ? nil : UnsafeRawPointer(buf.baseAddress!).assumingMemoryBound(to: CChar.self)
            raw.source_uri_len = buf.count
            raw.autoplay = config.autoplay
            raw.muted = config.muted
            raw.looping = config.looping
            raw.allow_background_audio = config.allowBackgroundAudio
            raw.volume = config.volume
            raw.playback_rate = config.playbackRate
            raw.progress_interval_ms = config.progressIntervalMs
            return nve_video_apple_create_session(registry, surface.surface_id, surface.reload_gen, &raw, &sid)
        }
        try check(st)
        return sid
    }

    public func closeSession(surface: NveSurfaceToken, sessionId: UInt32) throws {
        try check(nve_video_apple_close_session(registry, surface.surface_id, surface.reload_gen, sessionId))
    }

    public func setSource(surface: NveSurfaceToken, sessionId: UInt32, uri: String) throws {
        let bytes = Array(uri.utf8)
        let st = bytes.withUnsafeBufferPointer { buf in
            nve_video_apple_set_source(
                registry,
                surface.surface_id,
                surface.reload_gen,
                sessionId,
                buf.isEmpty ? nil : UnsafeRawPointer(buf.baseAddress!).assumingMemoryBound(to: CChar.self),
                buf.count
            )
        }
        try check(st)
    }

    public func play(surface: NveSurfaceToken, sessionId: UInt32) throws {
        try check(nve_video_apple_play(registry, surface.surface_id, surface.reload_gen, sessionId))
    }

    public func pause(surface: NveSurfaceToken, sessionId: UInt32) throws {
        try check(nve_video_apple_pause(registry, surface.surface_id, surface.reload_gen, sessionId))
    }

    public func seekMs(surface: NveSurfaceToken, sessionId: UInt32, positionMs: UInt64) throws {
        try check(nve_video_apple_seek_ms(registry, surface.surface_id, surface.reload_gen, sessionId, positionMs))
    }

    public func setVolume(surface: NveSurfaceToken, sessionId: UInt32, volume: Float) throws {
        try check(nve_video_apple_set_volume(registry, surface.surface_id, surface.reload_gen, sessionId, volume))
    }

    public func setMuted(surface: NveSurfaceToken, sessionId: UInt32, muted: Bool) throws {
        try check(nve_video_apple_set_muted(registry, surface.surface_id, surface.reload_gen, sessionId, muted))
    }

    public func setLooping(surface: NveSurfaceToken, sessionId: UInt32, looping: Bool) throws {
        try check(nve_video_apple_set_looping(registry, surface.surface_id, surface.reload_gen, sessionId, looping))
    }

    public func setPlaybackRate(surface: NveSurfaceToken, sessionId: UInt32, rate: Float) throws {
        try check(nve_video_apple_set_playback_rate(registry, surface.surface_id, surface.reload_gen, sessionId, rate))
    }

    public func setAllowBackgroundAudio(surface: NveSurfaceToken, sessionId: UInt32, allow: Bool) throws {
        try check(nve_video_apple_set_allow_background_audio(registry, surface.surface_id, surface.reload_gen, sessionId, allow))
    }

    public func setProgressIntervalMs(surface: NveSurfaceToken, sessionId: UInt32, intervalMs: UInt32) throws {
        try check(nve_video_apple_set_progress_interval_ms(registry, surface.surface_id, surface.reload_gen, sessionId, intervalMs))
    }

    public func playbackState(surface: NveSurfaceToken, sessionId: UInt32) throws -> VideoPlaybackSnapshot {
        var raw = NveVideoAppleSnapshot()
        try check(nve_video_apple_playback_state(registry, surface.surface_id, surface.reload_gen, sessionId, &raw))
        let state = VideoPlaybackState(rawValue: raw.state) ?? .idle
        return VideoPlaybackSnapshot(
            positionMs: raw.position_ms,
            durationMs: raw.duration_ms,
            bufferedMs: raw.buffered_ms,
            volume: raw.volume,
            playbackRate: raw.playback_rate,
            videoWidth: raw.video_width,
            videoHeight: raw.video_height,
            state: state,
            muted: raw.muted,
            looping: raw.looping,
            allowBackgroundAudio: raw.allow_background_audio,
            reserved: 0
        )
    }

    public func onSurfaceTeardown(surface: NveSurfaceToken) {
        nve_video_apple_on_surface_teardown(registry, surface.surface_id, surface.reload_gen)
    }
}
