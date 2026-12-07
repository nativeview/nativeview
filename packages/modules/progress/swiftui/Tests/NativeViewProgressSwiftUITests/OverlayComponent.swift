import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewProgressApple
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import SwiftUI
import XCTest
@testable import NativeViewProgressSwiftUI

final class NvProgressOverlayComponentTests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testProgressOverlayDescriptorsChromeSkipPassiveFallbackAndAccessibility() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 100, height: 100))
        let det = d.addNode(parent: root, rect: CGRect(x: 0, y: 4, width: 100, height: 12))
        let timer = d.addNode(parent: root, rect: CGRect(x: 0, y: 24, width: 100, height: 12))
        let countdown = d.addNode(parent: root, rect: CGRect(x: 0, y: 44, width: 100, height: 12))
        let indet = d.addNode(parent: root, rect: CGRect(x: 0, y: 64, width: 100, height: 12))
        let degen = d.addNode(parent: root, rect: CGRect(x: 0, y: 84, width: 100, height: 12))
        d.setChildren(root, [det, timer, countdown, indet, degen])

        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, det) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(220, 40, 180))
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderColor, Rgba.pack(140, 20, 100))
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderWidth, Float(1).bitPattern)
        }
        d.edit(NvProgressTables.Progress.key, words: NvProgressTables.Progress.words, sparse: true, defaults: NvProgressTables.Progress.defaults, det, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.value, Float(0.5).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.total, Float(1.0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.tint, Rgba.pack(20, 200, 90))
        }
        d.edit(NvProgressTables.Progress.key, words: NvProgressTables.Progress.words, sparse: true, defaults: NvProgressTables.Progress.defaults, timer, primary: true) {
            NvSwiftUISceneDouble.putI64(&$0, NvProgressTables.Progress.timerStartS, 1000)
            NvSwiftUISceneDouble.putI64(&$0, NvProgressTables.Progress.timerEndS, 1100)
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.tint, Rgba.pack(230, 40, 40))
        }
        d.edit(NvProgressTables.Progress.key, words: NvProgressTables.Progress.words, sparse: true, defaults: NvProgressTables.Progress.defaults, countdown, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.countsDown, 1)
            NvSwiftUISceneDouble.putI64(&$0, NvProgressTables.Progress.timerStartS, 1000)
            NvSwiftUISceneDouble.putI64(&$0, NvProgressTables.Progress.timerEndS, 1100)
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.tint, Rgba.pack(240, 160, 20))
        }
        d.edit(NvProgressTables.Progress.key, words: NvProgressTables.Progress.words, sparse: true, defaults: NvProgressTables.Progress.defaults, indet, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.indeterminate, 1)
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.tint, Rgba.pack(30, 100, 240))
        }
        d.edit(NvProgressTables.Progress.key, words: NvProgressTables.Progress.words, sparse: true, defaults: NvProgressTables.Progress.defaults, degen, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.value, Float.nan.bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.total, Float(-5).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.tint, Rgba.pack(220, 40, 220))
        }

        let comp = NvProgressOverlayComponent(fixedNowEpochS: 1025)
        XCTAssertTrue(comp.paintsOwnChrome)
        let controller = try d.makeController(surfaceId: 301, components: NvSwiftUIComponentRegistry(overlays: [comp]))
        controller.store.sync()

        let bars = controller.store.progressIndicators()
        XCTAssertEqual(bars.count, 5)
        XCTAssertEqual(bars[0].model.fraction(at: 1025), 0.5)
        XCTAssertEqual(bars[1].model.fraction(at: 1025), 0.25)
        XCTAssertEqual(bars[2].model.fraction(at: 1025), 0.75)
        XCTAssertNil(bars[3].model.fraction(at: 1025))
        XCTAssertEqual(bars[4].model.fraction(at: 1025), 0.0)

        let a11yById = Dictionary(uniqueKeysWithValues: controller.store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(a11yById[det]?.value, "50%")
        XCTAssertEqual(a11yById[countdown]?.value, "75%")
        XCTAssertNil(a11yById[indet]?.value, "indeterminate progress must not report stale value")

        // Passive fallback renders all 5 variants cleanly.
        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 100, height: 100))
        XCTAssertGreaterThan(nvPixelAt(cg, x: 25, y: 10).1, 170)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 10, y: 30).0, 180)
        XCTAssertLessThan(nvPixelAt(cg, x: 45, y: 30).3, 100)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 65, y: 50).0, 180)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 65, y: 50).3, 220)
        XCTAssertLessThan(nvPixelAt(cg, x: 90, y: 50).3, 100)
        XCTAssertLessThan(nvPixelAt(cg, x: 10, y: 70).3, 100)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 50, y: 70).2, 180)
        XCTAssertLessThan(nvPixelAt(cg, x: 90, y: 70).3, 100)
        XCTAssertLessThan(nvPixelAt(cg, x: 10, y: 90).3, 100)

        // Mounted chrome-owning overlay skips canvas background/border/fallback!
        let skippedCanvas = Canvas { ctx, _ in
            NvSceneRenderer.draw(store: controller.store, into: &ctx, skipOverlayIds: [det])
        }.frame(width: 100, height: 100)
        let r = ImageRenderer(content: skippedCanvas)
        r.scale = 1
        let skippedCg = try XCTUnwrap(r.cgImage)
        let nonZeroInDet = nvCountPixels(skippedCg, in: CGRect(x: 0, y: 4, width: 100, height: 12)) { _, _, _, a in a > 0 }
        XCTAssertEqual(nonZeroInDet, 0, "mounted progress overlay skips canvas bg/border/fallback")

        // Render SwiftUI native ProgressView variants (determinate, timerInterval live, indeterminate).
        let liveComp = NvProgressOverlayComponent()
        let liveCtrl = try d.makeController(surfaceId: 302, components: NvSwiftUIComponentRegistry(overlays: [liveComp]))
        liveCtrl.store.sync()
        for desc in liveCtrl.store.progressIndicators() {
            let renderer = ImageRenderer(content: NvSwiftUIProgressView(descriptor: desc))
            renderer.scale = 1
            let img = try XCTUnwrap(renderer.cgImage)
            XCTAssertGreaterThan(img.width, 0)
            XCTAssertGreaterThan(img.height, 0)
        }
    }

    @MainActor
    func testProgressDefersToVisualChildButMountsWithDisplayNoneChild() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 220, height: 24))
        let composite = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 100, height: 24))
        let visChild = d.addNode(parent: composite, rect: CGRect(x: 0, y: 0, width: 100, height: 24))
        let withHidden = d.addNode(parent: root, rect: CGRect(x: 110, y: 6, width: 100, height: 12))
        let hiddenChild = d.addNode(parent: withHidden, rect: CGRect(x: 110, y: 6, width: 100, height: 12))
        d.setChildren(root, [composite, withHidden])
        d.setChildren(composite, [visChild])
        d.setChildren(withHidden, [hiddenChild])
        d.setDisplayNone(hiddenChild, true)

        for p in [composite, withHidden] {
            d.edit(NvProgressTables.Progress.key, words: NvProgressTables.Progress.words, sparse: true, defaults: NvProgressTables.Progress.defaults, p, primary: true) {
                NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.value, Float(0.8).bitPattern)
                NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.total, Float(1.0).bitPattern)
                NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.tint, Rgba.pack(20, 200, 90))
            }
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, visChild) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(220, 30, 30))
        }

        let controller = try d.makeController(
            surfaceId: 303,
            components: NvSwiftUIComponentRegistry(overlays: [NvProgressOverlayComponent()])
        )
        controller.store.sync()

        let bars = controller.store.progressIndicators()
        XCTAssertEqual(bars.map(\.id), [withHidden], "visual child defers overlay; display:none child does not")

        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 220, height: 24))
        let childPx = nvPixelAt(cg, x: 50, y: 12)
        XCTAssertGreaterThan(childPx.0, 180)
        XCTAssertLessThan(childPx.1, 60)
    }

    @MainActor
    func testProgressOverlayIsTimeVaryingOnlyForLiveTimerIntervals() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 100, height: 40))
        let bar = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 100, height: 12))
        d.setChildren(root, [bar])

        d.edit(NvProgressTables.Progress.key, words: NvProgressTables.Progress.words, sparse: true, defaults: NvProgressTables.Progress.defaults, bar, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.value, Float(0.4).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.total, Float(1.0).bitPattern)
        }
        let liveCtrl = try d.makeController(surfaceId: 304, components: NvSwiftUIComponentRegistry(overlays: [NvProgressOverlayComponent()]))
        liveCtrl.store.sync()
        XCTAssertFalse(liveCtrl.store.layeredSceneOverlays(includeOverlays: true, includeSelectableText: false).hasTimeVaryingComponents)

        d.frameId += 1
        d.edit(NvProgressTables.Progress.key, words: NvProgressTables.Progress.words, sparse: true, defaults: NvProgressTables.Progress.defaults, bar, primary: true) {
            NvSwiftUISceneDouble.putI64(&$0, NvProgressTables.Progress.timerStartS, 1000)
            NvSwiftUISceneDouble.putI64(&$0, NvProgressTables.Progress.timerEndS, 2000)
        }
        liveCtrl.store.sync()
        XCTAssertTrue(liveCtrl.store.layeredSceneOverlays(includeOverlays: true, includeSelectableText: false).hasTimeVaryingComponents)

        let fixedCtrl = try d.makeController(surfaceId: 305, components: NvSwiftUIComponentRegistry(overlays: [NvProgressOverlayComponent(fixedNowEpochS: 1500)]))
        fixedCtrl.store.sync()
        XCTAssertFalse(fixedCtrl.store.layeredSceneOverlays(includeOverlays: true, includeSelectableText: false).hasTimeVaryingComponents)
    }
}
