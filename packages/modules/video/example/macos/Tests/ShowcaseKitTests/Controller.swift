import CNvAbi
import NativeViewHost
import NativeViewVideoApple
import NativeViewVideoAppleCore
import ShowcaseKit
import XCTest

@MainActor
final class VideoShowcaseControllerTests: XCTestCase {
    func testInMemoryLifecycleControlsEventsAndFitSwitching() {
        let memoryHost = InMemoryVideoHost()
        let controller = VideoShowcaseController(
            mode: .inMemory,
            appleHost: AppleVideoHost(isolated: true),
            memoryHost: memoryHost
        )

        XCTAssertEqual(controller.capabilities?.supported, true)
        XCTAssertEqual(controller.capabilities?.supportsRateControl, true)
        XCTAssertEqual(controller.sessionId, 0)

        controller.createSession(uri: VideoSourcePreset.all[0].uri)
        XCTAssertNotEqual(controller.sessionId, 0)
        XCTAssertEqual(controller.snapshot?.state, .ready)
        XCTAssertEqual(controller.snapshot?.durationMs, 120_000)
        XCTAssertEqual(controller.snapshot?.videoWidth, 1920)
        XCTAssertEqual(controller.snapshot?.videoHeight, 1080)

        // Verify wire-decoded ready and stateChanged events landed in the event log.
        XCTAssertTrue(controller.eventLog.contains { entry in
            if case .ready = entry.event { return true }
            return false
        })
        XCTAssertTrue(controller.eventLog.contains { entry in
            if case let .stateChanged(ev) = entry.event, ev.state == .ready { return true }
            return false
        })

        // Transport, seek, volume, mute, loop, and playback rates.
        controller.play()
        XCTAssertEqual(controller.snapshot?.state, .playing)

        controller.seekMs(15_000)
        XCTAssertEqual(controller.snapshot?.positionMs, 15_000)
        XCTAssertTrue(controller.eventLog.contains { entry in
            if case let .progress(ev) = entry.event, ev.positionMs == 15_000 { return true }
            return false
        })

        controller.setVolume(0.4)
        XCTAssertEqual(controller.snapshot?.volume ?? -1, 0.4, accuracy: 1e-4)

        controller.setMuted(true)
        XCTAssertEqual(controller.snapshot?.muted, true)
        controller.setMuted(false)
        XCTAssertEqual(controller.snapshot?.muted, false)

        controller.setLooping(true)
        XCTAssertEqual(controller.snapshot?.looping, true)
        controller.simulateInMemoryEnded()
        XCTAssertEqual(controller.snapshot?.state, .playing)
        XCTAssertEqual(controller.snapshot?.positionMs, 0)
        XCTAssertTrue(controller.eventLog.contains { entry in
            if case .ended = entry.event { return true }
            return false
        })

        for rate in speedOptions {
            controller.setPlaybackRate(rate)
            XCTAssertEqual(controller.snapshot?.playbackRate ?? -1, rate, accuracy: 1e-4)
        }

        controller.setFit(.cover)
        XCTAssertEqual(controller.fit, .cover)
        XCTAssertEqual(appleResizeMode(for: .cover), NV_APPLE_VIDEO_FIT_COVER)
        controller.setFit(.fill)
        XCTAssertEqual(appleResizeMode(for: .fill), NV_APPLE_VIDEO_FIT_FILL)

        controller.pause()
        XCTAssertEqual(controller.snapshot?.state, .paused)

        // Simulate error event and verify recovery via setSource.
        controller.simulateInMemoryError()
        XCTAssertEqual(controller.snapshot?.state, .failed)
        XCTAssertTrue(controller.eventLog.contains { entry in
            if case .error = entry.event { return true }
            return false
        })

        controller.setSource(VideoSourcePreset.all[1].uri)
        XCTAssertEqual(controller.activeSource, VideoSourcePreset.all[1].uri)
        XCTAssertEqual(controller.snapshot?.state, .ready)

        controller.closeSession()
        XCTAssertEqual(controller.sessionId, 0)
        XCTAssertNil(controller.snapshot)
        XCTAssertEqual(memoryHost.sessionCount, 0)
    }

    func testValidationProbesRejectInvalidInputsWithoutDisturbingInMemorySession() {
        let controller = VideoShowcaseController(
            mode: .inMemory,
            appleHost: AppleVideoHost(isolated: true),
            memoryHost: InMemoryVideoHost()
        )
        controller.createSession(uri: VideoSourcePreset.all[0].uri)
        controller.setVolume(0.6)
        controller.setPlaybackRate(1.5)
        let originalSid = controller.sessionId
        let originalSource = controller.activeSource

        let expectedStatus = "status \(ModStatus.invalidArg.rawValue)"
        for probe in VideoValidationProbe.allCases {
            controller.runValidationProbe(probe)
            XCTAssertNotNil(controller.lastError, "Expected error for \(probe.rawValue)")
            XCTAssertTrue(
                controller.lastError?.contains(expectedStatus) == true,
                "Expected InvalidArg for \(probe.rawValue), got: \(controller.lastError ?? "nil")"
            )
        }

        // Active session state remains intact after every rejected probe.
        XCTAssertEqual(controller.sessionId, originalSid)
        XCTAssertEqual(controller.activeSource, originalSource)
        controller.refreshPlaybackState()
        XCTAssertEqual(controller.snapshot?.volume ?? -1, 0.6, accuracy: 1e-4)
        XCTAssertEqual(controller.snapshot?.playbackRate ?? -1, 1.5, accuracy: 1e-4)
        controller.closeSession()
    }

    func testLiveAppleVideoHostCapabilitiesLifecycleAndValidationProbes() {
        let appleHost = AppleVideoHost(isolated: true)
        let controller = VideoShowcaseController(
            mode: .appleHost,
            appleHost: appleHost,
            memoryHost: InMemoryVideoHost()
        )

        XCTAssertEqual(controller.capabilities?.supported, true)
        XCTAssertEqual(controller.capabilities?.supportsHardwareDecode, true)
        XCTAssertEqual(controller.capabilities?.supportsRateControl, true)

        controller.createSession(
            uri: "https://example.com/demo.mp4",
            autoplay: false,
            muted: true,
            looping: false,
            progressIntervalMs: 0
        )
        XCTAssertNotEqual(controller.sessionId, 0)
        XCTAssertEqual(nv_video_apple_session_count(appleHost.registryRef), 1)

        controller.play()
        controller.seekMs(12_000)
        controller.setVolume(0.5)
        controller.setPlaybackRate(1.5)
        controller.setLooping(true)
        XCTAssertEqual(controller.snapshot?.positionMs, 12_000)
        XCTAssertEqual(controller.snapshot?.volume ?? -1, 0.5, accuracy: 1e-4)
        XCTAssertEqual(controller.snapshot?.playbackRate ?? -1, 1.5, accuracy: 1e-4)
        XCTAssertEqual(controller.snapshot?.looping, true)

        // All validation probes must fail with exact NV_MOD_INVALID_ARG (-4) on real AppleVideoHost
        // without disturbing the active AVPlayer session.
        let expectedStatus = "status \(ModStatus.invalidArg.rawValue)"
        let liveSid = controller.sessionId
        for probe in VideoValidationProbe.allCases {
            controller.runValidationProbe(probe)
            XCTAssertTrue(
                controller.lastError?.contains(expectedStatus) == true,
                "AppleVideoHost expected InvalidArg for \(probe.rawValue), got: \(controller.lastError ?? "nil")"
            )
        }
        XCTAssertEqual(controller.sessionId, liveSid)
        XCTAssertEqual(nv_video_apple_session_count(appleHost.registryRef), 1)

        // Switching driver mode cleanly closes the live AVPlayer session.
        controller.switchMode(.inMemory)
        XCTAssertEqual(controller.sessionId, 0)
        XCTAssertEqual(nv_video_apple_session_count(appleHost.registryRef), 0)
    }
}
