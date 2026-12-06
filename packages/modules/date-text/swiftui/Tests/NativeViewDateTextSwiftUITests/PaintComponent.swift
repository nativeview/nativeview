import CNvAbi
import CoreGraphics
import Foundation
import NativeViewDateTextApple
import NativeViewDateTextSwiftUI
import NativeViewHost
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import SwiftUI
import XCTest

final class NvDateTextPaintComponentTests: XCTestCase {
    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    func testDeterministicFormattingMatchesRustAllModesAndExtremeEpochs() {
        XCTAssertEqual(NvDateTextModel(startEpochS: 1000, targetEpochS: 1095, mode: .boundedCountdown).formattedText(at: 1030), "1:05")
        XCTAssertEqual(NvDateTextModel(startEpochS: 1000, targetEpochS: 1095, mode: .boundedCountdown).formattedText(at: 2000), "0:00")
        XCTAssertEqual(NvDateTextModel(startEpochS: 1000, targetEpochS: 0, mode: .timer).formattedText(at: 4665), "1:01:05")
        XCTAssertEqual(NvDateTextModel(targetEpochS: 1300, mode: .relative).formattedText(at: 1000), "5m")
        XCTAssertEqual(NvDateTextModel(targetEpochS: 1300, mode: .offset).formattedText(at: 1000), "+5m")
        XCTAssertEqual(NvDateTextModel(targetEpochS: 700, mode: .offset).formattedText(at: 1000), "-5m")
        XCTAssertEqual(NvDateTextModel(targetEpochS: 1000, mode: .offset).formattedText(at: 1000), "now")
        XCTAssertEqual(NvDateTextModel(targetEpochS: 1_709_215_509, mode: .time).formattedText(at: 0), "14:05")
        XCTAssertEqual(NvDateTextModel(targetEpochS: 1_709_215_509, mode: .date).formattedText(at: 0), "2024-02-29")
        XCTAssertEqual(NvDateTextModel(mode: .timer, fallback: "Idle").formattedText(at: 1000), "Idle")
        // Negative & extreme epochs (no overflow / crash)
        XCTAssertEqual(NvDateTextModel(targetEpochS: -86_400, mode: .date).formattedText(at: 0), "1969-12-31")
        XCTAssertEqual(NvDateTextModel(targetEpochS: -60, mode: .time).formattedText(at: 0), "23:59")
        XCTAssertFalse(NvDateTextModel(targetEpochS: Int64.min, mode: .date).formattedText(at: 0).isEmpty)
        XCTAssertFalse(NvDateTextModel(targetEpochS: Int64.max, mode: .date).formattedText(at: 0).isEmpty)
        XCTAssertFalse(NvDateTextModel(targetEpochS: Int64.max, mode: .timer).formattedText(at: Int64.min).isEmpty)
        XCTAssertTrue(NvDateTextModel(targetEpochS: Int64.min, mode: .offset).formattedText(at: Int64.max).hasPrefix("-"))
    }

    @MainActor
    func testDateTextInheritsTypographyFromRealAncestorNode() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 120, height: 40))
        let ancestor = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 120, height: 40))
        let leaf = d.addNode(parent: ancestor, rect: CGRect(x: 4, y: 4, width: 112, height: 32))
        d.setChildren(root, [ancestor])
        d.setChildren(ancestor, [leaf])

        // Only `ancestor` has `nv.typography`; `leaf` must inherit color, size, weight, and italic.
        d.edit(NvTables.Typography.key, words: NvTables.Typography.words, sparse: true, defaults: NvTables.Typography.defaults, ancestor) {
            $0[0] |= NvTables.Typography.color.explicitMask
                | NvTables.Typography.fontSize.explicitMask
                | NvTables.Typography.fontWeight.explicitMask
                | NvTables.Typography.fontStyle.explicitMask
            NvSwiftUISceneDouble.put(&$0, NvTables.Typography.color, Rgba.pack(220, 40, 200))
            NvSwiftUISceneDouble.put(&$0, NvTables.Typography.fontSize, Float(20).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvTables.Typography.fontWeight, 700)
            NvSwiftUISceneDouble.put(&$0, NvTables.Typography.fontStyle, NvFontStyle.italic.rawValue)
        }
        d.edit(NvDateTextTables.DateText.key, words: NvDateTextTables.DateText.words, sparse: true, defaults: NvDateTextTables.DateText.defaults, leaf, primary: true) {
            NvSwiftUISceneDouble.putI64(&$0, NvDateTextTables.DateText.startEpochS, 1000)
            NvSwiftUISceneDouble.putI64(&$0, NvDateTextTables.DateText.targetEpochS, 1095)
            NvSwiftUISceneDouble.put(&$0, NvDateTextTables.DateText.mode, NvDateTextTables.Values.DateTextMode.boundedCountdown.rawValue)
            NvSwiftUISceneDouble.putStr(&$0, NvDateTextTables.DateText.fallback, d.intern("0:00"))
        }

        let controller = try d.makeController(surfaceId: 401, components: NvSwiftUIComponentRegistry([NvDateTextPaintComponent(fixedNowEpochS: 1030)]))
        controller.store.sync()
        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 120, height: 40))

        let glyphPixels = nvCountPixels(cg, in: CGRect(x: 4, y: 4, width: 112, height: 32)) { r, g, b, a in
            a > 120 && r > 120 && b > 100 && g < 80
        }
        XCTAssertGreaterThan(glyphPixels, 25, "DateTextPaintComponent must inherit ancestor magenta typography")
    }

    @MainActor
    func testDateTextIsTimeVaryingForLiveModesOnly() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 120, height: 40))
        let node = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 120, height: 40))
        d.setChildren(root, [node])

        // Static `.date` mode -> false
        d.edit(NvDateTextTables.DateText.key, words: NvDateTextTables.DateText.words, sparse: true, defaults: NvDateTextTables.DateText.defaults, node, primary: true) {
            NvSwiftUISceneDouble.putI64(&$0, NvDateTextTables.DateText.targetEpochS, 1_709_215_509)
            NvSwiftUISceneDouble.put(&$0, NvDateTextTables.DateText.mode, NvDateTextTables.Values.DateTextMode.date.rawValue)
        }
        let liveCtrl = try d.makeController(surfaceId: 402, components: NvSwiftUIComponentRegistry([NvDateTextPaintComponent()]))
        liveCtrl.store.sync()
        XCTAssertFalse(liveCtrl.store.layeredSceneOverlays(includeOverlays: false, includeSelectableText: false).hasTimeVaryingComponents)

        // Live `.boundedCountdown` -> true
        d.frameId += 1
        d.edit(NvDateTextTables.DateText.key, words: NvDateTextTables.DateText.words, sparse: true, defaults: NvDateTextTables.DateText.defaults, node, primary: true) {
            NvSwiftUISceneDouble.putI64(&$0, NvDateTextTables.DateText.startEpochS, 1000)
            NvSwiftUISceneDouble.putI64(&$0, NvDateTextTables.DateText.targetEpochS, 2000)
            NvSwiftUISceneDouble.put(&$0, NvDateTextTables.DateText.mode, NvDateTextTables.Values.DateTextMode.boundedCountdown.rawValue)
        }
        liveCtrl.store.sync()
        XCTAssertTrue(liveCtrl.store.layeredSceneOverlays(includeOverlays: false, includeSelectableText: false).hasTimeVaryingComponents)

        // Static fallback `.timer` (zero start & target) -> false
        d.frameId += 1
        d.edit(NvDateTextTables.DateText.key, words: NvDateTextTables.DateText.words, sparse: true, defaults: NvDateTextTables.DateText.defaults, node, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvDateTextTables.DateText.mode, NvDateTextTables.Values.DateTextMode.timer.rawValue)
            NvSwiftUISceneDouble.putStr(&$0, NvDateTextTables.DateText.fallback, d.intern("Idle"))
        }
        liveCtrl.store.sync()
        XCTAssertFalse(liveCtrl.store.layeredSceneOverlays(includeOverlays: false, includeSelectableText: false).hasTimeVaryingComponents)
    }
}
