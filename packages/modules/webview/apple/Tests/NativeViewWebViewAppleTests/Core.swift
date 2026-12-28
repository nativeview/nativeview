#if canImport(SwiftUI)
import CNvAbi
import Foundation
import NativeViewWebViewApple
import NativeViewWebViewAppleCore
import SwiftUI
import XCTest

#if os(macOS)
import AppKit
#endif

final class WebViewViewTests: XCTestCase {
    @MainActor
    func testStandaloneNvWebViewInitializesAndMountsWithoutSceneController() throws {
        let host = AppleWebViewHost(isolated: true)
        let surface = NvSurfaceToken(surface_id: 98, reload_gen: 1)
        let sid = try host.createSession(
            surface: surface,
            config: WebViewConfig(
                initialUrl: "about:blank",
                allowsBackForward: true,
                javascriptEnabled: true,
                userAgent: nil
            )
        )
        let view = NvWebView(
            sessionId: sid,
            scrollable: false,
            cornerRadius: 8,
            registry: host.registryRef
        )
        XCTAssertEqual(view.props.sessionId, sid)
        XCTAssertFalse(view.props.scrollable)
        XCTAssertEqual(view.cornerRadius, 8)

        #if os(macOS)
        let _ = NSApplication.shared
        let hosting = NSHostingView(rootView: view.frame(width: 240, height: 160))
        hosting.frame = CGRect(x: 0, y: 0, width: 240, height: 160)
        hosting.layoutSubtreeIfNeeded()
        #endif
        try host.closeSession(surface: surface, sessionId: sid)
    }
}
#endif
