import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewMediaFit
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import NativeViewVideoApple
import NativeViewVideoAppleCore
import NativeViewVideoSwiftUI
import SwiftUI
import VideoHybridAbi
import XCTest

#if os(macOS)
import AppKit
import AVFoundation
#endif

private func putVideoRow(
    _ d: NvSwiftUISceneDouble,
    node: NodeId,
    sessionId: UInt32,
    fit: NvVideoResizeMode = .contain,
    controls: Bool = true,
    sampling: NvImageSampling = .auto,
    posterUri: String = "",
    initialSrc: String = ""
) {
    let poster = posterUri.isEmpty ? nil : d.intern(posterUri)
    let src = initialSrc.isEmpty ? nil : d.intern(initialSrc)
    d.edit(
        NvVideoTables.VideoPlayer.key,
        words: NvVideoTables.VideoPlayer.words,
        sparse: true,
        defaults: NvVideoTables.VideoPlayer.defaults,
        node,
        primary: true
    ) { w in
        NvSwiftUISceneDouble.put(&w, NvVideoTables.VideoPlayer.sessionId, sessionId)
        NvSwiftUISceneDouble.put(&w, NvVideoTables.VideoPlayer.fit, fit.rawValue)
        NvSwiftUISceneDouble.put(&w, NvVideoTables.VideoPlayer.controls, controls ? 1 : 0)
        NvSwiftUISceneDouble.put(&w, NvVideoTables.VideoPlayer.sampling, sampling.rawValue)
        if let poster { NvSwiftUISceneDouble.putStr(&w, NvVideoTables.VideoPlayer.posterUri, poster) }
        if let src { NvSwiftUISceneDouble.putStr(&w, NvVideoTables.VideoPlayer.initialSrc, src) }
    }
}

#if os(macOS)
@MainActor
private func findViews<T: NSView>(_ type: T.Type, in root: NSView) -> [T] {
    var out: [T] = []
    if let hit = root as? T { out.append(hit) }
    for sub in root.subviews { out.append(contentsOf: findViews(type, in: sub)) }
    return out
}

@MainActor
private func pumpRunLoop(_ seconds: TimeInterval = 0.05) {
    RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds))
}

@MainActor
private func renderOffscreen(_ view: NSView) throws -> NSBitmapImageRep {
    let size = view.bounds.size
    let rep = try XCTUnwrap(
        NSBitmapImageRep(
            bitmapDataPlanes: nil,
            pixelsWide: Int(size.width),
            pixelsHigh: Int(size.height),
            bitsPerSample: 8,
            samplesPerPixel: 4,
            hasAlpha: true,
            isPlanar: false,
            colorSpaceName: .deviceRGB,
            bytesPerRow: 0,
            bitsPerPixel: 0
        )
    )
    rep.size = size
    view.cacheDisplay(in: view.bounds, to: rep)
    return rep
}

@MainActor
private func srgbColor(_ rep: NSBitmapImageRep, x: Int, y: Int) throws -> NSColor {
    let raw = try XCTUnwrap(rep.colorAt(x: x, y: y))
    return try XCTUnwrap(raw.usingColorSpace(.sRGB))
}
#endif

final class VideoSwiftUITests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    func testDescriptorClampsZeroBoundsAndOpacity() {
        let zero = NvVideoDescriptor(
            id: NodeId(raw: 1),
            frame: .zero,
            visibleClip: nil,
            cornerRadius: 9999,
            props: NvVideoProps(sessionId: 4, fit: .fill, controls: false, sampling: .nearest),
            opacity: -.infinity
        )
        XCTAssertEqual(zero.cornerRadius, 0)
        XCTAssertEqual(zero.opacity, 1.0)
        XCTAssertEqual(zero.props.fit, .fill)
        XCTAssertFalse(zero.props.controls)
        XCTAssertEqual(zero.props.sampling, .nearest)
    }

    @MainActor
    func testPassiveCanvasFallbackPaintsDarkFrameAndDecodesAllColumns() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 200, height: 120))
        let vid = d.addNode(parent: root, rect: CGRect(x: 20, y: 20, width: 160, height: 80))
        d.setChildren(root, [vid])
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(230, 230, 230))
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, vid) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(14).bitPattern)
        }
        putVideoRow(
            d, node: vid, sessionId: 9, fit: .cover, controls: false, sampling: .linear,
            posterUri: "https://cdn.nv.dev/poster.jpg", initialSrc: "https://cdn.nv.dev/clip.mp4"
        )

        let host = AppleVideoHost(isolated: true)
        let registry = NvSwiftUIComponentRegistry(overlays: [NvVideoOverlayComponent(registry: host.registryRef)])
        let controller = try d.makeController(surfaceId: 95, components: registry)
        controller.store.sync()

        let descs = controller.store.videoPlayers()
        XCTAssertEqual(descs.count, 1)
        XCTAssertEqual(descs[0].props.sessionId, 9)
        XCTAssertEqual(descs[0].props.fit, .cover)
        XCTAssertFalse(descs[0].props.controls)
        XCTAssertEqual(descs[0].props.sampling, .linear)
        XCTAssertEqual(descs[0].props.posterUri, "https://cdn.nv.dev/poster.jpg")
        XCTAssertEqual(descs[0].props.initialSrc, "https://cdn.nv.dev/clip.mp4")
        XCTAssertEqual(descs[0].cornerRadius, 14, accuracy: 1e-4)

        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 200, height: 120))
        let interior = nvPixelAt(cg, x: 100, y: 60)
        XCTAssertLessThan(interior.0, 40, "passive fallback paints dark video frame")
        let outside = nvPixelAt(cg, x: 5, y: 5)
        XCTAssertGreaterThan(outside.0, 200, "outside remains light backdrop")
    }

    #if os(macOS)
    @MainActor
    func testLiveNSHostingViewMountsAVPlayerLayerUpdatesFitSamplingClipsAndAutoPausesOnDetach() throws {
        let _ = NSApplication.shared
        let host = AppleVideoHost(isolated: true)
        let surface = NvSurfaceToken(surface_id: 96, reload_gen: 1)
        let sid1 = try host.createSession(
            surface: surface,
            config: VideoPlayerConfig(
                sourceUri: "https://example.com/a.mp4", autoplay: true, muted: true,
                looping: false, allowBackgroundAudio: false, volume: 0.5, playbackRate: 1.0, progressIntervalMs: 0
            )
        )
        let sid2 = try host.createSession(
            surface: surface,
            config: VideoPlayerConfig(
                sourceUri: "https://example.com/b.mp4", autoplay: true, muted: true,
                looping: true, allowBackgroundAudio: true, volume: 0.8, playbackRate: 1.0, progressIntervalMs: 0
            )
        )

        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 360, height: 260))
        let backdrop = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 360, height: 260))
        let clipBox = d.addNode(parent: root, rect: CGRect(x: 0, y: 40, width: 360, height: 220))
        let vidNode = d.addNode(parent: clipBox, rect: CGRect(x: 20, y: 20, width: 260, height: 160))
        let playControlChild = d.addNode(parent: vidNode, rect: CGRect(x: 120, y: 70, width: 40, height: 40))
        d.setChildren(root, [backdrop, clipBox])
        d.setChildren(clipBox, [vidNode])
        d.setChildren(vidNode, [playControlChild])

        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, backdrop) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(220, 30, 30))
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, clipBox) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.overflowX, UInt32(NV_OVERFLOW_HIDDEN))
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.overflowY, UInt32(NV_OVERFLOW_HIDDEN))
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, vidNode) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(16).bitPattern)
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, playControlChild) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(20, 230, 40))
        }
        putVideoRow(d, node: vidNode, sessionId: sid1, fit: .contain, controls: true, sampling: .auto)

        let registry = NvSwiftUIComponentRegistry(overlays: [NvVideoOverlayComponent(registry: host.registryRef)])
        let controller = try d.makeController(surfaceId: 96, components: registry)
        controller.store.sync()

        weak var weakPlayerView: NvAppleVideoPlayerView?

        try autoreleasepool {
            let hosting = NSHostingView(rootView: NvSceneCanvasView(controller: controller))
            hosting.frame = CGRect(x: 0, y: 0, width: 360, height: 260)
            let window = NSWindow(
                contentRect: NSRect(x: 0, y: 0, width: 360, height: 260),
                styleMask: [.titled], backing: .buffered, defer: false
            )
            window.contentView = hosting
            hosting.layoutSubtreeIfNeeded()
            pumpRunLoop(0.08)

            let playerViews = findViews(NvAppleVideoPlayerView.self, in: hosting)
            XCTAssertEqual(playerViews.count, 1, "SwiftUI must mount exactly one NvAppleVideoPlayerView")
            let pv = try XCTUnwrap(playerViews.first)
            weakPlayerView = pv

            XCTAssertEqual(pv.nvSessionId, sid1)
            XCTAssertNotNil(pv.nvPlayerLayer.player)
            XCTAssertEqual(pv.nvPlayerLayer.videoGravity, .resizeAspect)
            XCTAssertEqual(pv.nvPlayerLayer.minificationFilter, .trilinear)
            XCTAssertEqual(pv.nvPlayerLayer.magnificationFilter, .linear)
            XCTAssertEqual(pv.nvPlayerLayer.cornerRadius, 16, accuracy: 1e-3)
            XCTAssertTrue(pv.nvPlayerLayer.masksToBounds)
            XCTAssertEqual(pv.bounds.size.width, 260, accuracy: 1.0, "video view sizes to full unclipped border-box")
            XCTAssertEqual(pv.bounds.size.height, 160, accuracy: 1.0, "video view sizes to full unclipped border-box")

            // Declarative overlay child paints crisp green above AVPlayerLayer.
            let rep = try renderOffscreen(hosting)
            let childPx = try srgbColor(rep, x: 140, y: 90)
            XCTAssertGreaterThan(childPx.greenComponent, 0.75, "overlay controls paint crisp green above AVPlayerLayer")

            // Update fit -> cover, sampling -> nearest, switch sessionId -> sid2.
            // Detaching sid1 (allowBackgroundAudio == false) auto-pauses sid1!
            putVideoRow(d, node: vidNode, sessionId: sid2, fit: .cover, controls: false, sampling: .nearest)
            d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, vidNode) {
                NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(0).bitPattern)
            }
            d.frameId += 1
            controller.store.sync()
            hosting.layoutSubtreeIfNeeded()
            pumpRunLoop(0.05)

            XCTAssertEqual(pv.nvSessionId, sid2)
            XCTAssertEqual(pv.nvPlayerLayer.videoGravity, .resizeAspectFill)
            XCTAssertFalse(pv.nvControls)
            XCTAssertEqual(pv.nvPlayerLayer.minificationFilter, .nearest)
            XCTAssertEqual(pv.nvPlayerLayer.magnificationFilter, .nearest)
            XCTAssertEqual(pv.nvPlayerLayer.cornerRadius, 0, accuracy: 1e-3)
            XCTAssertEqual(try host.playbackState(surface: surface, sessionId: sid1).state, .paused)
            XCTAssertEqual(try host.playbackState(surface: surface, sessionId: sid2).state, .playing)

            // Unmount node -> sid2 keeps playing (allowBackgroundAudio == true), player view detaches & deallocates.
            d.setChildren(clipBox, [])
            d.frameId += 1
            controller.store.sync()
            hosting.layoutSubtreeIfNeeded()
            pumpRunLoop(0.05)

            XCTAssertTrue(findViews(NvAppleVideoPlayerView.self, in: hosting).isEmpty)
            XCTAssertNil(weakPlayerView?.superview)
            XCTAssertNil(weakPlayerView?.nvPlayerLayer.player)
            XCTAssertEqual(try host.playbackState(surface: surface, sessionId: sid2).state, .playing)
            window.contentView = nil
        }
        pumpRunLoop(0.05)
        XCTAssertNil(weakPlayerView, "NvAppleVideoPlayerView must deallocate with zero retain cycles on detach")
    }
    #endif
}
