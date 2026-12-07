import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import NativeViewWebViewApple
import NativeViewWebViewAppleCore
import NativeViewWebViewSwiftUI
import SwiftUI
import WebviewHybridAbi
import XCTest

#if os(macOS)
import AppKit
import WebKit
#endif

private func putWebViewRow(
    _ d: NvSwiftUISceneDouble,
    node: NodeId,
    sessionId: UInt32,
    scrollable: Bool = true,
    initialUrl: String = ""
) {
    let urlSpan = initialUrl.isEmpty ? nil : d.intern(initialUrl)
    d.edit(
        NvWebviewTables.WebView.key,
        words: NvWebviewTables.WebView.words,
        sparse: true,
        defaults: NvWebviewTables.WebView.defaults,
        node,
        primary: true
    ) { w in
        NvSwiftUISceneDouble.put(&w, NvWebviewTables.WebView.sessionId, sessionId)
        NvSwiftUISceneDouble.put(&w, NvWebviewTables.WebView.scrollable, scrollable ? 1 : 0)
        if let urlSpan {
            NvSwiftUISceneDouble.putStr(&w, NvWebviewTables.WebView.initialUrl, urlSpan)
        }
    }
}

final class WebViewSwiftUITests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    func testDescriptorClampsZeroBoundsAndOpacity() {
        let zero = NvWebViewDescriptor(
            id: NodeId(raw: 1),
            frame: .zero,
            visibleClip: nil,
            cornerRadius: 9999,
            props: NvWebViewProps(sessionId: 7, scrollable: false, initialUrl: "https://example.com"),
            opacity: .nan
        )
        XCTAssertEqual(zero.cornerRadius, 0)
        XCTAssertEqual(zero.opacity, 1.0)
        XCTAssertEqual(zero.props.sessionId, 7)
        XCTAssertFalse(zero.props.scrollable)
        XCTAssertEqual(zero.props.initialUrl, "https://example.com")
    }

    @MainActor
    func testPassiveCanvasFallbackPaintsRoundedSurface() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 200, height: 120))
        let wv = d.addNode(parent: root, rect: CGRect(x: 20, y: 20, width: 160, height: 80))
        d.setChildren(root, [wv])
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(10, 10, 10))
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, wv) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(12).bitPattern)
        }
        putWebViewRow(d, node: wv, sessionId: 3, scrollable: false, initialUrl: "https://example.com")

        let host = AppleWebViewHost(isolated: true)
        let registry = NvSwiftUIComponentRegistry(overlays: [NvWebViewOverlayComponent(registry: host.registryRef)])
        let controller = try d.makeController(surfaceId: 93, components: registry)
        controller.store.sync()

        let descs = controller.store.webViews()
        XCTAssertEqual(descs.count, 1)
        XCTAssertEqual(descs[0].props.sessionId, 3)
        XCTAssertFalse(descs[0].props.scrollable)
        XCTAssertEqual(descs[0].props.initialUrl, "https://example.com")
        XCTAssertEqual(descs[0].cornerRadius, 12, accuracy: 1e-4)

        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 200, height: 120))
        let interior = nvPixelAt(cg, x: 100, y: 60)
        XCTAssertGreaterThan(interior.0, 220, "passive fallback paints light webview surface")
        let outside = nvPixelAt(cg, x: 5, y: 5)
        XCTAssertLessThan(outside.0, 30, "outside remains dark backdrop")
    }

    #if os(macOS)
    @MainActor
    func testLiveNSHostingViewMountsWKWebViewSwitchesSessionsClipsAndDetaches() throws {
        let _ = NSApplication.shared
        let host = AppleWebViewHost(isolated: true)
        let surface = NvSurfaceToken(surface_id: 94, reload_gen: 1)
        let sid1 = try host.createSession(
            surface: surface,
            config: WebViewConfig(initialUrl: "about:blank", allowsBackForward: true, javascriptEnabled: true, userAgent: nil)
        )
        let sid2 = try host.createSession(
            surface: surface,
            config: WebViewConfig(initialUrl: "about:blank", allowsBackForward: false, javascriptEnabled: true, userAgent: nil)
        )

        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 360, height: 260))
        let backdrop = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 360, height: 260))
        let clipBox = d.addNode(parent: root, rect: CGRect(x: 0, y: 40, width: 360, height: 220))
        let wvNode = d.addNode(parent: clipBox, rect: CGRect(x: 20, y: 20, width: 260, height: 160))
        let badgeChild = d.addNode(parent: wvNode, rect: CGRect(x: 120, y: 70, width: 40, height: 40))
        d.setChildren(root, [backdrop, clipBox])
        d.setChildren(clipBox, [wvNode])
        d.setChildren(wvNode, [badgeChild])

        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, backdrop) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(220, 30, 30))
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, clipBox) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.overflowX, UInt32(NV_OVERFLOW_HIDDEN))
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.overflowY, UInt32(NV_OVERFLOW_HIDDEN))
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, wvNode) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(18).bitPattern)
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, badgeChild) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(20, 230, 40))
        }
        putWebViewRow(d, node: wvNode, sessionId: sid1, scrollable: true, initialUrl: "about:blank")

        let registry = NvSwiftUIComponentRegistry(overlays: [NvWebViewOverlayComponent(registry: host.registryRef)])
        let controller = try d.makeController(surfaceId: 94, components: registry)
        controller.store.sync()

        weak var weakHostView: NvWebViewHostView?

        try autoreleasepool {
            let hosting = NSHostingView(rootView: NvSceneCanvasView(controller: controller))
            hosting.frame = CGRect(x: 0, y: 0, width: 360, height: 260)
            let window = NSWindow(
                contentRect: NSRect(x: 0, y: 0, width: 360, height: 260),
                styleMask: [.titled], backing: .buffered, defer: false
            )
            window.contentView = hosting
            hosting.layoutSubtreeIfNeeded()
            nvPumpRunLoop(0.08)

            let hostViews = nvFindViews(NvWebViewHostView.self, in: hosting)
            XCTAssertEqual(hostViews.count, 1, "SwiftUI must mount exactly one NvWebViewHostView")
            let hv = try XCTUnwrap(hostViews.first)
            weakHostView = hv

            XCTAssertEqual(hv.nvSessionId, sid1)
            XCTAssertTrue(hv.nvAttached)
            XCTAssertEqual(hv.nvCornerRadius, 18, accuracy: 1e-3)
            XCTAssertEqual(hv.layer?.cornerRadius ?? -1, 18, accuracy: 1e-3)
            XCTAssertEqual(hv.layer?.masksToBounds, true)
            XCTAssertEqual(hv.bounds.size.width, 260, accuracy: 1.0, "host view sizes to full unclipped border-box")
            XCTAssertEqual(hv.bounds.size.height, 160, accuracy: 1.0, "host view sizes to full unclipped border-box")
            let mountedWVs = nvFindViews(WKWebView.self, in: hv)
            XCTAssertEqual(mountedWVs.count, 1)
            XCTAssertTrue(try host.navigationState(surface: surface, sessionId: sid1).attached)
            XCTAssertFalse(try host.navigationState(surface: surface, sessionId: sid2).attached)

            // Idempotent apply() short-circuits cleanly without detaching/re-adding WKWebView.
            hv.apply(sessionId: sid1, scrollEnabled: true, cornerRadius: 18)
            XCTAssertTrue(hv.nvAttached)
            XCTAssertTrue(nvFindViews(WKWebView.self, in: hv).first === mountedWVs.first)

            // Foreground child paints crisp green above WKWebView AND receives pointer hits (not swallowed by WKWebView).
            let rep = try XCTUnwrap(nvRenderOffscreen(hosting))
            let childPx = try XCTUnwrap(nvSrgbColor(rep, x: 140, y: 90))
            XCTAssertGreaterThan(childPx.greenComponent, 0.75, "overlay child paints crisp green above WKWebView")
            let hitOnChild = hosting.hitTest(NSPoint(x: 140, y: 260 - 90))
            XCTAssertNotNil(hitOnChild)
            XCTAssertFalse(hitOnChild is WKWebView, "foreground child overlay must intercept hits above WKWebView")
            XCTAssertFalse(hitOnChild?.isDescendant(of: hv) ?? false, "child hit view must sit above NvWebViewHostView")
            let hitOnWeb = hosting.hitTest(NSPoint(x: 40, y: 260 - 150))
            XCTAssertTrue(hitOnWeb?.isDescendant(of: hv) ?? false, "non-child region must still hit WKWebView")

            // Switch sessionId from sid1 -> sid2 and toggle scrollable + cornerRadius -> 0.
            putWebViewRow(d, node: wvNode, sessionId: sid2, scrollable: false, initialUrl: "about:blank")
            d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, wvNode) {
                NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(0).bitPattern)
            }
            d.frameId += 1
            controller.store.sync()
            hosting.layoutSubtreeIfNeeded()
            nvPumpRunLoop(0.05)

            XCTAssertEqual(hv.nvSessionId, sid2)
            XCTAssertFalse(hv.nvScrollEnabled)
            XCTAssertEqual(hv.nvCornerRadius, 0, accuracy: 1e-3)
            XCTAssertEqual(hv.layer?.masksToBounds, false)
            XCTAssertFalse(try host.navigationState(surface: surface, sessionId: sid1).attached)
            XCTAssertTrue(try host.navigationState(surface: surface, sessionId: sid2).attached)

            // Unmount node -> detaches sid2 cleanly with zero retain cycle.
            d.setChildren(clipBox, [])
            d.frameId += 1
            controller.store.sync()
            hosting.layoutSubtreeIfNeeded()
            nvPumpRunLoop(0.05)

            XCTAssertTrue(nvFindViews(NvWebViewHostView.self, in: hosting).isEmpty)
            XCTAssertFalse(try host.navigationState(surface: surface, sessionId: sid2).attached)
            XCTAssertNil(weakHostView?.superview)
            window.contentView = nil
        }
        nvPumpRunLoop(0.05)
        XCTAssertNil(weakHostView, "NvWebViewHostView must deallocate with zero retain cycles on detach")
    }

    @MainActor
    func testWebViewHostRekeyHandoverAllowsDetachedContainerTakeoverAndWindowRetry() throws {
        let _ = NSApplication.shared
        let host = AppleWebViewHost(isolated: true)
        let surface = NvSurfaceToken(surface_id: 97, reload_gen: 1)
        let sid = try host.createSession(
            surface: surface,
            config: WebViewConfig(initialUrl: "about:blank", allowsBackForward: true, javascriptEnabled: true, userAgent: nil)
        )

        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 200, height: 200),
            styleMask: [.titled], backing: .buffered, defer: false
        )
        let rootView = NSView(frame: NSRect(x: 0, y: 0, width: 200, height: 200))
        window.contentView = rootView

        // Mount container A in window -> owns session.
        let viewA = NvWebViewHostView(frame: NSRect(x: 0, y: 0, width: 200, height: 200), registry: host.registryRef)
        rootView.addSubview(viewA)
        viewA.apply(sessionId: sid, scrollEnabled: true, cornerRadius: 0)
        XCTAssertTrue(viewA.nvAttached)

        // While A is still in window, B cannot steal the session.
        let viewB = NvWebViewHostView(frame: NSRect(x: 0, y: 0, width: 200, height: 200), registry: host.registryRef)
        viewB.apply(sessionId: sid, scrollEnabled: true, cornerRadius: 0)
        XCTAssertFalse(viewB.nvAttached)

        // Simulate SwiftUI NodeId re-key: A leaves window before dismantle; B enters window and takes over via viewDidMoveToWindow().
        viewA.removeFromSuperview()
        XCTAssertNil(viewA.window)
        rootView.addSubview(viewB)
        XCTAssertTrue(viewB.nvAttached, "viewDidMoveToWindow must retry and take over session from off-window container")
        XCTAssertEqual(nvFindViews(WKWebView.self, in: viewB).count, 1)

        viewB.detachSession()
        window.contentView = nil
    }
    #endif
}
