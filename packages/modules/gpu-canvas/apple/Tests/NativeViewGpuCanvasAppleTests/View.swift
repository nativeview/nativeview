#if canImport(SwiftUI)
import CoreGraphics
import NativeViewGpuCanvasApple
import SwiftUI
import XCTest

#if os(macOS)
import AppKit
#endif

final class NvGpuCanvasViewTests: XCTestCase {
    @MainActor
    func testStandaloneNvGpuCanvasInitializesAndRendersWithoutScene() {
        let view = NvGpuCanvas(surfaceId: 42, frameRev: 3, image: nil, cornerRadius: 8)
        XCTAssertEqual(view.surfaceId, 42)
        XCTAssertEqual(view.frameRev, 3)
        XCTAssertEqual(view.cornerRadius, 8)

        #if os(macOS)
        let _ = NSApplication.shared
        let hosting = NSHostingView(rootView: view.frame(width: 200, height: 150))
        hosting.frame = CGRect(x: 0, y: 0, width: 200, height: 150)
        hosting.layoutSubtreeIfNeeded()
        #endif
    }
}
#endif
