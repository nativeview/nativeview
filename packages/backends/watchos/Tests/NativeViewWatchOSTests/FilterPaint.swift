import CoreGraphics
import Foundation
import NativeViewHost
import SwiftUI
import XCTest
@testable import NativeViewWatchOS

private func noApp(_ id: UInt32) -> UnsafeRawPointer? { nil }

/// `NvSceneRenderer` paints `Visual.filter` stage chains (`nv.res.filter_list`) as
/// `GraphicsContext` filters over the node and its subtree: a blur spills past the box and a
/// color matrix recolors it, rendered offscreen.
final class NvFilterPaintTests: XCTestCase {
    override func setUp() {
        super.setUp()
        MockRuntime.shared.reset()
    }

    private func pixel(_ image: CGImage, _ x: Int, _ y: Int) -> (r: UInt8, g: UInt8, b: UInt8) {
        var px = [UInt8](repeating: 0, count: 4)
        let ctx = CGContext(data: &px, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
                            space: CGColorSpaceCreateDeviceRGB(),
                            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue)!
        ctx.draw(image, in: CGRect(x: -CGFloat(x), y: -CGFloat(image.height - 1 - y), width: CGFloat(image.width), height: CGFloat(image.height)))
        return (px[0], px[1], px[2])
    }

    /// An `nv.res.filter_list` payload holding only lowered stages (no typed functions).
    private func stagesPayload(_ stages: [(kind: UInt32, f: [Float], color: UInt32)]) -> [UInt8] {
        var words: [UInt32] = [0, UInt32(stages.count), 4, 0]
        for s in stages {
            words.append(s.kind)
            for k in 0..<20 { words.append((k < s.f.count ? s.f[k] : 0).bitPattern) }
            words.append(s.color)
        }
        return words.flatMap { w in (0..<4).map { UInt8((w >> (8 * $0)) & 0xFF) } }
    }

    @MainActor
    func testBlurSpillsAndColorMatrixRecolors() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 240, height: 120))
        let blurred = s.node(parent: root, rect: CGRect(x: 40, y: 40, width: 40, height: 40))
        let inverted = s.node(parent: root, rect: CGRect(x: 160, y: 40, width: 40, height: 40))
        s.setChildren(root, [blurred, inverted])
        s.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        s.visual(blurred) {
            SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(220, 0, 0))
            SceneBuilder.put(&$0, NvTables.Visual.filter, UInt32(40))
        }
        s.visual(inverted) {
            SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(0, 200, 0))
            SceneBuilder.put(&$0, NvTables.Visual.filter, UInt32(41))
        }
        let mock = MockRuntime.shared
        mock.resources[40] = stagesPayload([(nvFilterStageBlur, [6], 0)])
        mock.resourceKinds[40] = NvFilterListView.resourceKind.value
        let invert: [Float] = [-1, 0, 0, 0, 1, 0, -1, 0, 0, 1, 0, 0, -1, 0, 1, 0, 0, 0, 1, 0]
        mock.resources[41] = stagesPayload([(nvFilterStageMatrix, invert, 0)])
        mock.resourceKinds[41] = NvFilterListView.resourceKind.value
        mock.scenesBySurface[71] = s
        let c = try NvSurfaceController(surfaceId: 71, getInterface: noApp, runtimeApi: MockRuntime.api)
        c.store.sync()
        let v = Canvas { ctx, _ in NvSceneRenderer.draw(store: c.store, into: &ctx) }.frame(width: 240, height: 120)
        let r = ImageRenderer(content: v); r.scale = 1
        let img = try XCTUnwrap(r.cgImage)

        let outside = pixel(img, 34, 60), edge = pixel(img, 41, 60), center = pixel(img, 60, 60)
        XCTAssertTrue(outside.g < 250 && outside.r > outside.g, "blur spills 6 px past the box: \(outside)")
        XCTAssertTrue(edge.g > 40, "the box edge is soft, not solid red: \(edge)")
        XCTAssertTrue(center.r > 180 && center.g < 60, "the center stays red: \(center)")
        let inv = pixel(img, 180, 60)
        XCTAssertTrue(inv.r > 230 && inv.g < 80 && inv.b > 230, "invert turns green magenta: \(inv)")
        XCTAssertEqual(pixel(img, 150, 60).g, 255, "no spill around the matrix-only box")
    }

    @MainActor
    func testBackdropFilterInvertsAndBlursBehindGlassWithoutSamplingLaterSiblings() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 240, height: 120))
        let redHalf = s.node(parent: root, rect: CGRect(x: 0, y: 0, width: 120, height: 120))
        let blueHalf = s.node(parent: root, rect: CGRect(x: 120, y: 0, width: 120, height: 120))
        let glassInvert = s.node(parent: root, rect: CGRect(x: 20, y: 20, width: 60, height: 80))
        let glassBlur = s.node(parent: root, rect: CGRect(x: 100, y: 20, width: 60, height: 80))
        let laterGreen = s.node(parent: root, rect: CGRect(x: 20, y: 20, width: 10, height: 10))
        s.setChildren(root, [redHalf, blueHalf, glassInvert, glassBlur, laterGreen])
        s.visual(redHalf) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 0, 0)) }
        s.visual(blueHalf) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(0, 0, 255)) }
        s.visual(glassInvert) {
            SceneBuilder.put(&$0, NvTables.Visual.backdropFilter, UInt32(42))
        }
        s.visual(glassBlur) {
            SceneBuilder.put(&$0, NvTables.Visual.backdropFilter, UInt32(43))
        }
        s.visual(laterGreen) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(0, 255, 0)) }
        let mock = MockRuntime.shared
        let invert: [Float] = [-1, 0, 0, 0, 1, 0, -1, 0, 0, 1, 0, 0, -1, 0, 1, 0, 0, 0, 1, 0]
        mock.resources[42] = stagesPayload([(nvFilterStageMatrix, invert, 0)])
        mock.resourceKinds[42] = NvFilterListView.resourceKind.value
        mock.resources[43] = stagesPayload([(nvFilterStageBlur, [8], 0)])
        mock.resourceKinds[43] = NvFilterListView.resourceKind.value
        mock.scenesBySurface[72] = s
        let c = try NvSurfaceController(surfaceId: 72, getInterface: noApp, runtimeApi: MockRuntime.api)
        c.store.sync()
        let v = Canvas { ctx, _ in NvSceneRenderer.draw(store: c.store, into: &ctx) }.frame(width: 240, height: 120)
        let r = ImageRenderer(content: v); r.scale = 1
        let img = try XCTUnwrap(r.cgImage)

        // Outside glassInvert stays pure red; inside glassInvert turns red -> cyan (0, 255, 255).
        let outsideRed = pixel(img, 10, 60)
        XCTAssertTrue(outsideRed.r > 240 && outsideRed.g < 15 && outsideRed.b < 15, "outside stays red: \(outsideRed)")
        let inverted = pixel(img, 50, 60)
        XCTAssertTrue(inverted.r < 30 && inverted.g > 230 && inverted.b > 230, "backdrop invert turns red cyan: \(inverted)")

        // Inside glassBlur spanning the red/blue seam at x=120: pixel at x=120 blends red and blue.
        let seam = pixel(img, 120, 60)
        XCTAssertTrue(seam.r > 60 && seam.b > 60, "backdrop blur blends red/blue seam: \(seam)")

        // Later sibling (laterGreen) paints on top of glassInvert without being inverted.
        let topGreen = pixel(img, 25, 25)
        XCTAssertTrue(topGreen.g > 240 && topGreen.r < 20, "later sibling stays un-inverted green: \(topGreen)")
    }

    @MainActor
    func testNestedBackdropFilterAndDropShadowSpread() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 240, height: 120))
        let redBg = s.node(parent: root, rect: CGRect(x: 0, y: 0, width: 120, height: 120))
        let outerGlass = s.node(parent: root, rect: CGRect(x: 10, y: 10, width: 100, height: 100))
        let innerGlass = s.node(parent: outerGlass, rect: CGRect(x: 20, y: 20, width: 60, height: 60))
        let spreadBox = s.node(parent: root, rect: CGRect(x: 160, y: 40, width: 40, height: 40))
        s.setChildren(root, [redBg, outerGlass, spreadBox])
        s.setChildren(outerGlass, [innerGlass])
        s.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        s.visual(redBg) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 0, 0)) }
        s.visual(outerGlass) { SceneBuilder.put(&$0, NvTables.Visual.backdropFilter, UInt32(44)) }
        s.visual(innerGlass) { SceneBuilder.put(&$0, NvTables.Visual.backdropFilter, UInt32(44)) }
        s.visual(spreadBox) {
            SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 0, 0))
            SceneBuilder.put(&$0, NvTables.Visual.filter, UInt32(45))
        }
        let mock = MockRuntime.shared
        let invert: [Float] = [-1, 0, 0, 0, 1, 0, -1, 0, 0, 1, 0, 0, -1, 0, 1, 0, 0, 0, 1, 0]
        mock.resources[44] = stagesPayload([(nvFilterStageMatrix, invert, 0)])
        mock.resourceKinds[44] = NvFilterListView.resourceKind.value
        mock.resources[45] = stagesPayload([(nvFilterStageDropShadow, [0, 0, 0, 8], SceneBuilder.rgba(0, 0, 255))])
        mock.resourceKinds[45] = NvFilterListView.resourceKind.value
        mock.scenesBySurface[73] = s
        let c = try NvSurfaceController(surfaceId: 73, getInterface: noApp, runtimeApi: MockRuntime.api)
        c.store.sync()
        let v = Canvas { ctx, _ in NvSceneRenderer.draw(store: c.store, into: &ctx) }.frame(width: 240, height: 120)
        let r = ImageRenderer(content: v); r.scale = 1
        let img = try XCTUnwrap(r.cgImage)

        // Outer glass inverts red -> cyan; inner glass inverts cyan -> red again (depth 2).
        let outerPx = pixel(img, 15, 15)
        XCTAssertTrue(outerPx.r < 30 && outerPx.g > 230 && outerPx.b > 230, "outer glass inverts red to cyan: \(outerPx)")
        let innerPx = pixel(img, 60, 60)
        XCTAssertTrue(innerPx.r > 230 && innerPx.g < 30 && innerPx.b < 30, "nested inner glass re-inverts cyan to red: \(innerPx)")

        // Drop-shadow positive spread (+8px) paints solid blue halo around spreadBox.
        let haloPx = pixel(img, 156, 60)
        XCTAssertTrue(haloPx.b > 220 && haloPx.r < 30, "drop-shadow spread paints blue halo: \(haloPx)")
        let corePx = pixel(img, 180, 60)
        XCTAssertTrue(corePx.r > 220 && corePx.b < 30, "spreadBox foreground stays red: \(corePx)")
    }

    @MainActor
    func testDropShadowSpreadFollowsRenderedChildSilhouette() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 240, height: 120))
        let host = s.node(parent: root, rect: CGRect(x: 40, y: 30, width: 80, height: 60))
        let child = s.node(parent: host, rect: CGRect(x: 64, y: 46, width: 16, height: 16))
        s.setChildren(root, [host])
        s.setChildren(host, [child])
        s.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        s.visual(host) { SceneBuilder.put(&$0, NvTables.Visual.filter, UInt32(46)) }
        s.visual(child) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 0, 0)) }
        let mock = MockRuntime.shared
        mock.resources[46] = stagesPayload([(nvFilterStageDropShadow, [0, 0, 0, 8], SceneBuilder.rgba(0, 0, 255))])
        mock.resourceKinds[46] = NvFilterListView.resourceKind.value
        mock.scenesBySurface[74] = s
        let c = try NvSurfaceController(surfaceId: 74, getInterface: noApp, runtimeApi: MockRuntime.api)
        c.store.sync()
        let v = Canvas { ctx, _ in NvSceneRenderer.draw(store: c.store, into: &ctx) }.frame(width: 240, height: 120)
        let r = ImageRenderer(content: v); r.scale = 1
        let img = try XCTUnwrap(r.cgImage)

        let childCore = pixel(img, 72, 54)
        XCTAssertTrue(childCore.r > 220 && childCore.b < 30, "child silhouette stays red: \(childCore)")
        let nearHalo = pixel(img, 60, 54)
        XCTAssertTrue(nearHalo.b > 180 && nearHalo.r < 40, "spread follows the child, not the host box: \(nearHalo)")
        let hostCorner = pixel(img, 42, 32)
        XCTAssertTrue(hostCorner.r > 240 && hostCorner.g > 240 && hostCorner.b > 240, "empty host corner stays white: \(hostCorner)")
    }

    @MainActor
    func testSpreadShadowIgnoresHostOpacityAndTransformDuringSilhouetteCapture() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 240, height: 120))
        let faded = s.node(parent: root, rect: CGRect(x: 40, y: 30, width: 40, height: 40))
        let moved = s.node(parent: root, rect: CGRect(x: 140, y: 30, width: 40, height: 40))
        s.setChildren(root, [faded, moved])
        s.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        s.visual(faded) {
            SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 0, 0))
            SceneBuilder.put(&$0, NvTables.Visual.opacity, Float(0.5))
            SceneBuilder.put(&$0, NvTables.Visual.filter, UInt32(47))
        }
        s.visual(moved) {
            SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 0, 0))
            SceneBuilder.put(&$0, NvTables.Visual.filter, UInt32(47))
        }
        typealias T = NvTables.Transform
        s.sparse(T.key, words: T.words, defaults: T.defaults, moved) {
            SceneBuilder.put(&$0, T.translateX, Float(20)); SceneBuilder.put(&$0, T.translateY, Float(10))
            SceneBuilder.put(&$0, T.scaleX, Float(1)); SceneBuilder.put(&$0, T.scaleY, Float(1))
            SceneBuilder.put(&$0, T.originX, Float(0.5)); SceneBuilder.put(&$0, T.originY, Float(0.5))
        }
        let mock = MockRuntime.shared
        mock.resources[47] = stagesPayload([(nvFilterStageDropShadow, [0, 0, 0, 8], SceneBuilder.rgba(0, 0, 255))])
        mock.resourceKinds[47] = NvFilterListView.resourceKind.value
        mock.scenesBySurface[75] = s
        let c = try NvSurfaceController(surfaceId: 75, getInterface: noApp, runtimeApi: MockRuntime.api)
        c.store.sync()
        let v = Canvas { ctx, _ in NvSceneRenderer.draw(store: c.store, into: &ctx) }.frame(width: 240, height: 120)
        let r = ImageRenderer(content: v); r.scale = 1
        let img = try XCTUnwrap(r.cgImage)

        let fadedHalo = pixel(img, 36, 50)
        XCTAssertTrue(fadedHalo.b > 80, "opacity 0.5 still paints a visible spread halo: \(fadedHalo)")
        let movedHalo = pixel(img, 156, 60)
        XCTAssertTrue(movedHalo.b > 180 && movedHalo.r < 50, "translated host halo follows the transformed box: \(movedHalo)")
        let oldHalo = pixel(img, 136, 50)
        XCTAssertTrue(oldHalo.r > 240 && oldHalo.g > 240 && oldHalo.b > 240, "untransformed origin stays white: \(oldHalo)")
    }

    @MainActor
    func testInvertThenSpreadDropShadowKeepsShadowAndInvertsContent() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 240, height: 120))
        let box = s.node(parent: root, rect: CGRect(x: 80, y: 40, width: 40, height: 40))
        s.setChildren(root, [box])
        s.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        s.visual(box) {
            SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(0, 200, 0))
            SceneBuilder.put(&$0, NvTables.Visual.filter, UInt32(48))
        }
        let invert: [Float] = [-1, 0, 0, 0, 1, 0, -1, 0, 0, 1, 0, 0, -1, 0, 1, 0, 0, 0, 1, 0]
        let mock = MockRuntime.shared
        mock.resources[48] = stagesPayload([
            (nvFilterStageMatrix, invert, 0),
            (nvFilterStageDropShadow, [0, 0, 0, 8], SceneBuilder.rgba(0, 0, 255)),
        ])
        mock.resourceKinds[48] = NvFilterListView.resourceKind.value
        mock.scenesBySurface[76] = s
        let c = try NvSurfaceController(surfaceId: 76, getInterface: noApp, runtimeApi: MockRuntime.api)
        c.store.sync()
        let v = Canvas { ctx, _ in NvSceneRenderer.draw(store: c.store, into: &ctx) }.frame(width: 240, height: 120)
        let r = ImageRenderer(content: v); r.scale = 1
        let img = try XCTUnwrap(r.cgImage)

        let core = pixel(img, 100, 60)
        XCTAssertTrue(core.r > 200 && core.g < 80 && core.b > 200, "invert turns green magenta: \(core)")
        let halo = pixel(img, 76, 60)
        XCTAssertTrue(halo.b > 160, "spread halo remains visible beside inverted content: \(halo)")
    }

    @MainActor
    func testTranslucentSpreadShadowUsesValidPremultipliedAlpha() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 120, height: 120))
        let box = s.node(parent: root, rect: CGRect(x: 40, y: 40, width: 40, height: 40))
        s.setChildren(root, [box])
        s.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        s.visual(box) {
            SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 0, 0))
            SceneBuilder.put(&$0, NvTables.Visual.filter, UInt32(49))
        }
        let mock = MockRuntime.shared
        mock.resources[49] = stagesPayload([(nvFilterStageDropShadow, [0, 0, 0, 8], SceneBuilder.rgba(0, 0, 255, 128))])
        mock.resourceKinds[49] = NvFilterListView.resourceKind.value
        mock.scenesBySurface[77] = s
        let c = try NvSurfaceController(surfaceId: 77, getInterface: noApp, runtimeApi: MockRuntime.api)
        c.store.sync()
        let v = Canvas { ctx, _ in NvSceneRenderer.draw(store: c.store, into: &ctx) }.frame(width: 120, height: 120)
        let r = ImageRenderer(content: v); r.scale = 1
        let img = try XCTUnwrap(r.cgImage)
        // Translucent 50% blue over white blends to ~(127, 127, 255), NOT over-saturated RGB>A artifacts.
        let halo = pixel(img, 36, 60)
        XCTAssertTrue(halo.r >= 100 && halo.r <= 155 && halo.g >= 100 && halo.g <= 155 && halo.b >= 230,
                      "50% alpha blue spread halo over white must blend cleanly: \(halo)")
    }
}
