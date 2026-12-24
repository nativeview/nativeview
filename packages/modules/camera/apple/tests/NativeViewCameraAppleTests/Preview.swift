#if canImport(SwiftUI)
import NativeViewCameraApple
import SwiftUI
import XCTest

#if os(macOS)
import AppKit
#endif

final class CameraPreviewViewTests: XCTestCase {
    @MainActor
    func testStandaloneNvCameraPreviewInitializesAndMountsWithoutScene() {
        let host = AppleCameraHost()
        let view = NvCameraPreview(
            host: host,
            sessionId: 0,
            fit: .contain,
            mirror: .always,
            orientationLock: .portrait,
            cornerRadius: 10
        )
        XCTAssertEqual(view.sessionId, 0)
        XCTAssertEqual(view.fit, .contain)
        XCTAssertEqual(view.mirror, .always)
        XCTAssertEqual(view.orientationLock, .portrait)
        XCTAssertEqual(view.cornerRadius, 10)

        #if os(macOS)
        let _ = NSApplication.shared
        let hosting = NSHostingView(rootView: view.frame(width: 200, height: 150))
        hosting.frame = CGRect(x: 0, y: 0, width: 200, height: 150)
        hosting.layoutSubtreeIfNeeded()
        #endif
    }
}
#endif
