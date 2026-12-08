import CNvAbi
import Foundation
import NativeViewHost
import NativeViewVideoApple
import NativeViewVideoAppleCore
import VideoHybridAbi
import XCTest

final class NativeViewVideoAppleTests: XCTestCase {
    private func assertDirectStatus(
        _ expected: NvModStatus,
        file: StaticString = #filePath,
        line: UInt = #line,
        _ body: () throws -> Void
    ) {
        do {
            try body()
            XCTFail("Expected DirectError.status(\(expected.rawValue))", file: file, line: line)
        } catch let err as DirectError {
            XCTAssertEqual(err, DirectError.status(expected.rawValue), file: file, line: line)
        } catch {
            XCTFail("Unexpected error type: \(error)", file: file, line: line)
        }
    }

    func testSessionLifecycleStatusCodesCrossSurfaceAuthAndTeardown() throws {
        let host = AppleVideoHost(isolated: true)
        let s1 = NvSurfaceToken(surface_id: 1, reload_gen: 1)
        let s2 = NvSurfaceToken(surface_id: 2, reload_gen: 1)

        let caps = try host.capabilities(surface: s1)
        #if !os(watchOS)
        XCTAssertTrue(caps.supported)
        XCTAssertTrue(caps.supportsHardwareDecode)
        XCTAssertTrue(caps.supportsRateControl)
        #endif

        // Exact NV_MOD_INVALID_ARG (-4) on bad URI / NaN volume / <= 0 playback rate.
        assertDirectStatus(NV_MOD_INVALID_ARG) {
            _ = try host.createSession(
                surface: s1,
                config: VideoPlayerConfig(sourceUri: "javascript:alert(1)", volume: 1.0, playbackRate: 1.0)
            )
        }
        assertDirectStatus(NV_MOD_INVALID_ARG) {
            _ = try host.createSession(
                surface: s1,
                config: VideoPlayerConfig(sourceUri: "https:///no-host.mp4", volume: 1.0, playbackRate: 1.0)
            )
        }
        assertDirectStatus(NV_MOD_INVALID_ARG) {
            _ = try host.createSession(
                surface: s1,
                config: VideoPlayerConfig(sourceUri: "https://example.com/a.mp4", volume: Float.nan, playbackRate: 1.0)
            )
        }
        assertDirectStatus(NV_MOD_INVALID_ARG) {
            _ = try host.createSession(
                surface: s1,
                config: VideoPlayerConfig(sourceUri: "https://example.com/a.mp4", volume: 1.0, playbackRate: -0.5)
            )
        }

        let sid1 = try host.createSession(
            surface: s1,
            config: VideoPlayerConfig(
                sourceUri: "https://example.com/a.mp4",
                autoplay: false,
                muted: true,
                looping: false,
                allowBackgroundAudio: false,
                volume: 0.5,
                playbackRate: 1.0,
                progressIntervalMs: 0
            )
        )
        let sid2 = try host.createSession(
            surface: s2,
            config: VideoPlayerConfig(
                sourceUri: "https://example.com/b.mp4",
                autoplay: true,
                muted: false,
                looping: true,
                allowBackgroundAudio: true,
                volume: 1.0,
                playbackRate: 1.25,
                progressIntervalMs: 250
            )
        )

        // Cross-surface authorization oracle: s2 probing sid1 MUST return NV_MOD_NOT_FOUND
        // even when passing invalid arguments.
        assertDirectStatus(NV_MOD_NOT_FOUND) {
            try host.setSource(surface: s2, sessionId: sid1, uri: "javascript:alert(1)")
        }
        assertDirectStatus(NV_MOD_NOT_FOUND) {
            try host.setVolume(surface: s2, sessionId: sid1, volume: Float.nan)
        }
        assertDirectStatus(NV_MOD_NOT_FOUND) {
            try host.setPlaybackRate(surface: s2, sessionId: sid1, rate: 0.0)
        }
        assertDirectStatus(NV_MOD_NOT_FOUND) {
            try host.play(surface: s2, sessionId: sid1)
        }
        assertDirectStatus(NV_MOD_NOT_FOUND) {
            _ = try host.playbackState(surface: s2, sessionId: sid1)
        }
        assertDirectStatus(NV_MOD_NOT_FOUND) {
            try host.closeSession(surface: s2, sessionId: sid1)
        }

        // Zero idle timers when progressIntervalMs == 0.
        XCTAssertFalse(nv_video_apple_session_has_progress_observer(host.registryRef, sid1))
        XCTAssertTrue(nv_video_apple_session_has_progress_observer(host.registryRef, sid2))

        try host.setProgressIntervalMs(surface: s1, sessionId: sid1, intervalMs: 250)
        XCTAssertTrue(nv_video_apple_session_has_progress_observer(host.registryRef, sid1))
        try host.setProgressIntervalMs(surface: s1, sessionId: sid1, intervalMs: 0)
        XCTAssertFalse(nv_video_apple_session_has_progress_observer(host.registryRef, sid1))

        try host.play(surface: s1, sessionId: sid1)
        try host.seekMs(surface: s1, sessionId: sid1, positionMs: 12_500)
        try host.setVolume(surface: s1, sessionId: sid1, volume: 0.75)
        try host.setPlaybackRate(surface: s1, sessionId: sid1, rate: 1.5)
        let snap1 = try host.playbackState(surface: s1, sessionId: sid1)
        XCTAssertEqual(snap1.state, .playing)
        XCTAssertEqual(snap1.positionMs, 12_500)
        XCTAssertEqual(snap1.volume, 0.75, accuracy: 1e-4)
        XCTAssertEqual(snap1.playbackRate, 1.5, accuracy: 1e-4)

        // Seeking back to 0 must reflect 0 cleanly.
        try host.seekMs(surface: s1, sessionId: sid1, positionMs: 0)
        XCTAssertEqual(try host.playbackState(surface: s1, sessionId: sid1).positionMs, 0)

        // Surface teardown closes only s1's sessions.
        host.onSurfaceTeardown(surface: s1)
        assertDirectStatus(NV_MOD_NOT_FOUND) {
            _ = try host.playbackState(surface: s1, sessionId: sid1)
        }
        let snap2 = try host.playbackState(surface: s2, sessionId: sid2)
        XCTAssertEqual(snap2.state, .playing)
        XCTAssertEqual(nv_video_apple_session_count(host.registryRef), 1)
    }

    func testClampPlaybackRateGuardsNonFiniteValues() {
        XCTAssertEqual(nv_apple_video_clamp_playback_rate(Float.nan), 1.0, accuracy: 1e-6)
        XCTAssertEqual(nv_apple_video_clamp_playback_rate(Float.infinity), 1.0, accuracy: 1e-6)
        XCTAssertEqual(nv_apple_video_clamp_playback_rate(-Float.infinity), 1.0, accuracy: 1e-6)
        XCTAssertEqual(nv_apple_video_clamp_playback_rate(0.01), 0.0625, accuracy: 1e-6)
        XCTAssertEqual(nv_apple_video_clamp_playback_rate(32.0), 16.0, accuracy: 1e-6)
    }

    #if !os(watchOS)
    @MainActor
    func testMultiViewDetachAutoPauseAndViewOutlivingIsolatedHost() throws {
        let host = AppleVideoHost(isolated: true)
        let surface = NvSurfaceToken(surface_id: 3, reload_gen: 1)

        let sidNoBg = try host.createSession(
            surface: surface,
            config: VideoPlayerConfig(
                sourceUri: "https://example.com/no-bg.mp4",
                autoplay: true,
                allowBackgroundAudio: false,
                volume: 1.0,
                playbackRate: 1.0
            )
        )
        let sidBg = try host.createSession(
            surface: surface,
            config: VideoPlayerConfig(
                sourceUri: "https://example.com/bg.mp4",
                autoplay: true,
                allowBackgroundAudio: true,
                volume: 1.0,
                playbackRate: 1.0
            )
        )

        // Two views attached to one session: detaching the first keeps Playing; detaching last pauses.
        let v1a = NvAppleVideoPlayerView(frame: .zero, registry: host.registryRef)
        let v1b = NvAppleVideoPlayerView(frame: .zero, registry: host.registryRef)
        v1a.attachSessionId(sidNoBg, fit: NV_APPLE_VIDEO_FIT_COVER, controls: false)
        v1b.attachSessionId(sidNoBg, fit: NV_APPLE_VIDEO_FIT_COVER, controls: false)
        XCTAssertNotNil(v1a.nvPlayerLayer.player)
        XCTAssertNotNil(v1b.nvPlayerLayer.player)
        v1a.detachSession()
        XCTAssertNil(v1a.nvPlayerLayer.player)
        XCTAssertEqual(try host.playbackState(surface: surface, sessionId: sidNoBg).state, .playing)
        v1b.detachSession()
        XCTAssertNil(v1b.nvPlayerLayer.player)
        XCTAssertEqual(try host.playbackState(surface: surface, sessionId: sidNoBg).state, .paused)

        let v2 = NvAppleVideoPlayerView(frame: .zero, registry: host.registryRef)
        v2.attachSessionId(sidBg, fit: NV_APPLE_VIDEO_FIT_FILL, controls: true)
        v2.detachSession()
        XCTAssertEqual(try host.playbackState(surface: surface, sessionId: sidBg).state, .playing)

        // View outliving an isolated AppleVideoHost must retain registry safely without UAF.
        var survivingView: NvAppleVideoPlayerView?
        do {
            let shortLivedHost = AppleVideoHost(isolated: true)
            let sid = try shortLivedHost.createSession(
                surface: surface,
                config: VideoPlayerConfig(sourceUri: "https://example.com/short.mp4", volume: 1.0, playbackRate: 1.0)
            )
            let v = NvAppleVideoPlayerView(frame: .zero, registry: shortLivedHost.registryRef)
            v.attachSessionId(sid, fit: NV_APPLE_VIDEO_FIT_CONTAIN, controls: true)
            survivingView = v
        }
        survivingView?.detachSession()
        survivingView = nil
    }
    #endif
}
