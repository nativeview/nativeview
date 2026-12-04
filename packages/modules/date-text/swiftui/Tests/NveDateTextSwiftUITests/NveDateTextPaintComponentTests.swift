import CNveAbi
import CoreGraphics
import Foundation
import NveDateTextApple
import NveDateTextSwiftUI
import NveHost
import NveSwiftUI
import NveSwiftUITestSupport
import SwiftUI
import XCTest

final class NveDateTextPaintComponentTests: XCTestCase {
    override func setUp() {
        super.setUp()
        NveSwiftUISceneDouble.shared.reset()
    }

    func testDeterministicFormattingMatchesRustAllModesAndExtremeEpochs() {
        XCTAssertEqual(NveDateTextModel(startEpochS: 1000, targetEpochS: 1095, mode: .boundedCountdown).formattedText(at: 1030), "1:05")
        XCTAssertEqual(NveDateTextModel(startEpochS: 1000, targetEpochS: 1095, mode: .boundedCountdown).formattedText(at: 2000), "0:00")
        XCTAssertEqual(NveDateTextModel(startEpochS: 1000, targetEpochS: 0, mode: .timer).formattedText(at: 4665), "1:01:05")
        XCTAssertEqual(NveDateTextModel(targetEpochS: 1300, mode: .relative).formattedText(at: 1000), "5m")
        XCTAssertEqual(NveDateTextModel(targetEpochS: 1300, mode: .offset).formattedText(at: 1000), "+5m")
        XCTAssertEqual(NveDateTextModel(targetEpochS: 700, mode: .offset).formattedText(at: 1000), "-5m")
        XCTAssertEqual(NveDateTextModel(targetEpochS: 1000, mode: .offset).formattedText(at: 1000), "now")
        XCTAssertEqual(NveDateTextModel(targetEpochS: 1_709_215_509, mode: .time).formattedText(at: 0), "14:05")
        XCTAssertEqual(NveDateTextModel(targetEpochS: 1_709_215_509, mode: .date).formattedText(at: 0), "2024-02-29")
        XCTAssertEqual(NveDateTextModel(mode: .timer, fallback: "Idle").formattedText(at: 1000), "Idle")
        // Negative & extreme epochs (no overflow / crash)
        XCTAssertEqual(NveDateTextModel(targetEpochS: -86_400, mode: .date).formattedText(at: 0), "1969-12-31")
        XCTAssertEqual(NveDateTextModel(targetEpochS: -60, mode: .time).formattedText(at: 0), "23:59")
        XCTAssertFalse(NveDateTextModel(targetEpochS: Int64.min, mode: .date).formattedText(at: 0).isEmpty)
        XCTAssertFalse(NveDateTextModel(targetEpochS: Int64.max, mode: .date).formattedText(at: 0).isEmpty)
        XCTAssertFalse(NveDateTextModel(targetEpochS: Int64.max, mode: .timer).formattedText(at: Int64.min).isEmpty)
        XCTAssertTrue(NveDateTextModel(targetEpochS: Int64.min, mode: .offset).formattedText(at: Int64.max).hasPrefix("-"))
    }

    @MainActor
    func testDateTextInheritsTypographyFromRealAncestorNode() throws {
        let d = NveSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 120, height: 40))
        let ancestor = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 120, height: 40))
        let leaf = d.addNode(parent: ancestor, rect: CGRect(x: 4, y: 4, width: 112, height: 32))
        d.setChildren(root, [ancestor])
        d.setChildren(ancestor, [leaf])

        // Only `ancestor` has `nve.typography`; `leaf` must inherit color, size, weight, and italic.
        d.edit(NveTables.Typography.key, words: NveTables.Typography.words, sparse: true, defaults: NveTables.Typography.defaults, ancestor) {
            $0[0] |= NveTables.Typography.color.explicitMask
                | NveTables.Typography.fontSize.explicitMask
                | NveTables.Typography.fontWeight.explicitMask
                | NveTables.Typography.fontStyle.explicitMask
            NveSwiftUISceneDouble.put(&$0, NveTables.Typography.color, Rgba.pack(220, 40, 200))
            NveSwiftUISceneDouble.put(&$0, NveTables.Typography.fontSize, Float(20).bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveTables.Typography.fontWeight, 700)
            NveSwiftUISceneDouble.put(&$0, NveTables.Typography.fontStyle, NveFontStyle.italic.rawValue)
        }
        d.edit(NveDateTextTables.DateText.key, words: NveDateTextTables.DateText.words, sparse: true, defaults: NveDateTextTables.DateText.defaults, leaf, primary: true) {
            NveSwiftUISceneDouble.putI64(&$0, NveDateTextTables.DateText.startEpochS, 1000)
            NveSwiftUISceneDouble.putI64(&$0, NveDateTextTables.DateText.targetEpochS, 1095)
            NveSwiftUISceneDouble.put(&$0, NveDateTextTables.DateText.mode, NveDateTextTables.Values.DateTextMode.boundedCountdown.rawValue)
            NveSwiftUISceneDouble.putStr(&$0, NveDateTextTables.DateText.fallback, d.intern("0:00"))
        }

        let controller = try d.makeController(surfaceId: 401, components: NveSwiftUIComponentRegistry([NveDateTextPaintComponent(fixedNowEpochS: 1030)]))
        controller.store.sync()
        let cg = try XCTUnwrap(nveRenderScene(controller.store, width: 120, height: 40))

        let glyphPixels = nveCountPixels(cg, in: CGRect(x: 4, y: 4, width: 112, height: 32)) { r, g, b, a in
            a > 120 && r > 120 && b > 100 && g < 80
        }
        XCTAssertGreaterThan(glyphPixels, 25, "DateTextPaintComponent must inherit ancestor magenta typography")
    }

    @MainActor
    func testDateTextIsTimeVaryingForLiveModesOnly() throws {
        let d = NveSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 120, height: 40))
        let node = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 120, height: 40))
        d.setChildren(root, [node])

        // Static `.date` mode -> false
        d.edit(NveDateTextTables.DateText.key, words: NveDateTextTables.DateText.words, sparse: true, defaults: NveDateTextTables.DateText.defaults, node, primary: true) {
            NveSwiftUISceneDouble.putI64(&$0, NveDateTextTables.DateText.targetEpochS, 1_709_215_509)
            NveSwiftUISceneDouble.put(&$0, NveDateTextTables.DateText.mode, NveDateTextTables.Values.DateTextMode.date.rawValue)
        }
        let liveCtrl = try d.makeController(surfaceId: 402, components: NveSwiftUIComponentRegistry([NveDateTextPaintComponent()]))
        liveCtrl.store.sync()
        XCTAssertFalse(liveCtrl.store.layeredSceneOverlays(includeTextInputs: false, includeSelectableText: false).hasTimeVaryingComponents)

        // Live `.boundedCountdown` -> true
        d.frameId += 1
        d.edit(NveDateTextTables.DateText.key, words: NveDateTextTables.DateText.words, sparse: true, defaults: NveDateTextTables.DateText.defaults, node, primary: true) {
            NveSwiftUISceneDouble.putI64(&$0, NveDateTextTables.DateText.startEpochS, 1000)
            NveSwiftUISceneDouble.putI64(&$0, NveDateTextTables.DateText.targetEpochS, 2000)
            NveSwiftUISceneDouble.put(&$0, NveDateTextTables.DateText.mode, NveDateTextTables.Values.DateTextMode.boundedCountdown.rawValue)
        }
        liveCtrl.store.sync()
        XCTAssertTrue(liveCtrl.store.layeredSceneOverlays(includeTextInputs: false, includeSelectableText: false).hasTimeVaryingComponents)

        // Static fallback `.timer` (zero start & target) -> false
        d.frameId += 1
        d.edit(NveDateTextTables.DateText.key, words: NveDateTextTables.DateText.words, sparse: true, defaults: NveDateTextTables.DateText.defaults, node, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveDateTextTables.DateText.mode, NveDateTextTables.Values.DateTextMode.timer.rawValue)
            NveSwiftUISceneDouble.putStr(&$0, NveDateTextTables.DateText.fallback, d.intern("Idle"))
        }
        liveCtrl.store.sync()
        XCTAssertFalse(liveCtrl.store.layeredSceneOverlays(includeTextInputs: false, includeSelectableText: false).hasTimeVaryingComponents)
    }
}
