import CNveAbi
import CoreGraphics
import Foundation
import NveHost
import NveProgressApple
import NveProgressSwiftUI
import NveSwiftUI
import NveSwiftUITestSupport
import SwiftUI
import XCTest

final class NveProgressPaintComponentTests: XCTestCase {
    override func setUp() {
        super.setUp()
        NveSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testProgressRendersDeterminateTimerCountsDownDegenerateAndIndeterminate() throws {
        let d = NveSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 100, height: 100))
        let det = d.addNode(parent: root, rect: CGRect(x: 0, y: 4, width: 100, height: 12))
        let timer = d.addNode(parent: root, rect: CGRect(x: 0, y: 24, width: 100, height: 12))
        let countdown = d.addNode(parent: root, rect: CGRect(x: 0, y: 44, width: 100, height: 12))
        let indet = d.addNode(parent: root, rect: CGRect(x: 0, y: 64, width: 100, height: 12))
        let degen = d.addNode(parent: root, rect: CGRect(x: 0, y: 84, width: 100, height: 12))
        d.setChildren(root, [det, timer, countdown, indet, degen])

        d.edit(NveProgressTables.Progress.key, words: NveProgressTables.Progress.words, sparse: true, defaults: NveProgressTables.Progress.defaults, det, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveProgressTables.Progress.value, Float(0.5).bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveProgressTables.Progress.total, Float(1.0).bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveProgressTables.Progress.tint, Rgba.pack(20, 200, 90))
        }
        d.edit(NveProgressTables.Progress.key, words: NveProgressTables.Progress.words, sparse: true, defaults: NveProgressTables.Progress.defaults, timer, primary: true) {
            NveSwiftUISceneDouble.putI64(&$0, NveProgressTables.Progress.timerStartS, 1000)
            NveSwiftUISceneDouble.putI64(&$0, NveProgressTables.Progress.timerEndS, 1100)
            NveSwiftUISceneDouble.put(&$0, NveProgressTables.Progress.tint, Rgba.pack(230, 40, 40))
        }
        // Counts down from 1000..1100 at 1025 -> 75% remaining!
        d.edit(NveProgressTables.Progress.key, words: NveProgressTables.Progress.words, sparse: true, defaults: NveProgressTables.Progress.defaults, countdown, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveProgressTables.Progress.countsDown, 1)
            NveSwiftUISceneDouble.putI64(&$0, NveProgressTables.Progress.timerStartS, 1000)
            NveSwiftUISceneDouble.putI64(&$0, NveProgressTables.Progress.timerEndS, 1100)
            NveSwiftUISceneDouble.put(&$0, NveProgressTables.Progress.tint, Rgba.pack(240, 160, 20))
        }
        d.edit(NveProgressTables.Progress.key, words: NveProgressTables.Progress.words, sparse: true, defaults: NveProgressTables.Progress.defaults, indet, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveProgressTables.Progress.indeterminate, 1)
            NveSwiftUISceneDouble.put(&$0, NveProgressTables.Progress.tint, Rgba.pack(30, 100, 240))
        }
        // Degenerate: NaN value and total <= 0 -> 0% fill (only track painted)
        d.edit(NveProgressTables.Progress.key, words: NveProgressTables.Progress.words, sparse: true, defaults: NveProgressTables.Progress.defaults, degen, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveProgressTables.Progress.value, Float.nan.bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveProgressTables.Progress.total, Float(-5).bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveProgressTables.Progress.tint, Rgba.pack(220, 40, 220))
        }

        let controller = try d.makeController(surfaceId: 301, components: NveSwiftUIComponentRegistry([NveProgressPaintComponent(fixedNowEpochS: 1025)]))
        controller.store.sync()
        let cg = try XCTUnwrap(nveRenderScene(controller.store, width: 100, height: 100))

        // Determinate 50%
        XCTAssertGreaterThan(nvePixelAt(cg, x: 25, y: 10).1, 170)
        XCTAssertLessThan(nvePixelAt(cg, x: 80, y: 10).3, 100)
        // Timer 25%
        XCTAssertGreaterThan(nvePixelAt(cg, x: 10, y: 30).0, 180)
        XCTAssertLessThan(nvePixelAt(cg, x: 45, y: 30).3, 100)
        // Counts-down 75%
        XCTAssertGreaterThan(nvePixelAt(cg, x: 65, y: 50).0, 180)
        XCTAssertGreaterThan(nvePixelAt(cg, x: 65, y: 50).3, 220)
        XCTAssertLessThan(nvePixelAt(cg, x: 90, y: 50).3, 100)
        // Indeterminate centered capsule
        XCTAssertLessThan(nvePixelAt(cg, x: 10, y: 70).3, 100)
        XCTAssertGreaterThan(nvePixelAt(cg, x: 50, y: 70).2, 180)
        XCTAssertLessThan(nvePixelAt(cg, x: 90, y: 70).3, 100)
        // Degenerate -> 0% fill, only low-alpha track
        XCTAssertLessThan(nvePixelAt(cg, x: 10, y: 90).3, 100)
    }

    @MainActor
    func testProgressIsTimeVaryingOnlyForLiveTimerIntervals() throws {
        let d = NveSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 100, height: 40))
        let bar = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 100, height: 12))
        d.setChildren(root, [bar])

        // Static determinate bar -> false
        d.edit(NveProgressTables.Progress.key, words: NveProgressTables.Progress.words, sparse: true, defaults: NveProgressTables.Progress.defaults, bar, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveProgressTables.Progress.value, Float(0.4).bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveProgressTables.Progress.total, Float(1.0).bitPattern)
        }
        let liveCtrl = try d.makeController(surfaceId: 302, components: NveSwiftUIComponentRegistry([NveProgressPaintComponent()]))
        liveCtrl.store.sync()
        XCTAssertFalse(liveCtrl.store.layeredSceneOverlays(includeTextInputs: false, includeSelectableText: false).hasTimeVaryingComponents)

        // Switch to live timer interval -> true
        d.frameId += 1
        d.edit(NveProgressTables.Progress.key, words: NveProgressTables.Progress.words, sparse: true, defaults: NveProgressTables.Progress.defaults, bar, primary: true) {
            NveSwiftUISceneDouble.putI64(&$0, NveProgressTables.Progress.timerStartS, 1000)
            NveSwiftUISceneDouble.putI64(&$0, NveProgressTables.Progress.timerEndS, 2000)
        }
        liveCtrl.store.sync()
        XCTAssertTrue(liveCtrl.store.layeredSceneOverlays(includeTextInputs: false, includeSelectableText: false).hasTimeVaryingComponents)

        // Pinned fixedNowEpochS -> false
        let fixedCtrl = try d.makeController(surfaceId: 303, components: NveSwiftUIComponentRegistry([NveProgressPaintComponent(fixedNowEpochS: 1500)]))
        fixedCtrl.store.sync()
        XCTAssertFalse(fixedCtrl.store.layeredSceneOverlays(includeTextInputs: false, includeSelectableText: false).hasTimeVaryingComponents)
    }
}
