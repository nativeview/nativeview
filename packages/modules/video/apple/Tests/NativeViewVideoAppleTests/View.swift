#if canImport(SwiftUI)
import CNvAbi
import Foundation
import NativeViewVideoApple
import NativeViewVideoAppleCore
import SwiftUI
import XCTest

#if os(macOS)
import AppKit
#endif

final class VideoViewTests: XCTestCase {
    @MainActor
    func testStandaloneNvVideoInitializesAndMountsWithoutSceneController() throws {
        let host = AppleVideoHost(isolated: true)
        let surface = NvSurfaceToken(surface_id: 97, reload_gen: 1)
        let sid = try host.createSession(
            surface: surface,
            config: VideoPlayerConfig(
                sourceUri: "https://192.0.2.1/standalone.mp4",
                autoplay: false,
                muted: true,
                looping: false,
                allowBackgroundAudio: false,
                volume: 0.5,
                playbackRate: 1.0,
                progressIntervalMs: 0
            )
        )
        let view = NvVideo(
            sessionId: sid,
            fit: .cover,
            controls: false,
            sampling: .nearest,
            cornerRadius: 12,
            registry: host.registryRef
        )
        XCTAssertEqual(view.props.sessionId, sid)
        XCTAssertEqual(view.props.fit, .cover)
        XCTAssertFalse(view.props.controls)
        XCTAssertEqual(view.props.sampling, .nearest)
        XCTAssertEqual(view.cornerRadius, 12)

        #if os(macOS)
        let _ = NSApplication.shared
        let hosting = NSHostingView(rootView: view.frame(width: 240, height: 135))
        hosting.frame = CGRect(x: 0, y: 0, width: 240, height: 135)
        hosting.layoutSubtreeIfNeeded()
        #endif
        try host.closeSession(surface: surface, sessionId: sid)
    }
}
#endif
