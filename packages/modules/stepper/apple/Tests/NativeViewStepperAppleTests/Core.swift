import Foundation
import NativeViewHost
import NativeViewHostTestSupport
import XCTest
@testable import NativeViewStepperApple
#if canImport(SwiftUI)
import SwiftUI
#endif

final class NativeViewStepperAppleTests: XCTestCase {
    func testStepperMathBoundsWrappingAndPayloadCodecs() {
        let inv = NvStepperModel.normalizeBounds(min: 10, max: 2)
        XCTAssertEqual(inv.lo, 2)
        XCTAssertEqual(inv.hi, 10)
        let bad = NvStepperModel.normalizeBounds(min: .nan, max: 10)
        XCTAssertEqual(bad.lo, 0)
        XCTAssertEqual(bad.hi, 0)

        XCTAssertEqual(NvStepperModel.normalizeStep(0), 1)
        XCTAssertEqual(NvStepperModel.normalizeStep(-5), 1)
        XCTAssertEqual(NvStepperModel.normalizeStep(0.5), 0.5)

        XCTAssertEqual(NvStepperModel.clampValue(15, min: 0, max: 10), 10)
        XCTAssertEqual(NvStepperModel.clampValue(-5, min: 0, max: 10), 0)
        XCTAssertNil(NvStepperModel.stepValue(current: 0, min: 0, max: 10, step: 1, wraps: false, deltaSteps: -1))
        XCTAssertNil(NvStepperModel.stepValue(current: 10, min: 0, max: 10, step: 1, wraps: false, deltaSteps: 1))
        XCTAssertEqual(NvStepperModel.stepValue(current: 10, min: 0, max: 10, step: 1, wraps: true, deltaSteps: 1), 0)
        XCTAssertEqual(NvStepperModel.stepValue(current: 0, min: 0, max: 10, step: 1, wraps: true, deltaSteps: -1), 10)

        // Decimal grid-aligned regressions matching Rust `step_stepper_value`.
        var v: Float = 0.0
        for _ in 0..<10 {
            v = NvStepperModel.stepValue(current: v, min: 0.0, max: 1.0, step: 0.1, wraps: true, deltaSteps: 1) ?? -1
        }
        XCTAssertEqual(v, 1.0)
        XCTAssertEqual(NvStepperModel.stepValue(current: v, min: 0.0, max: 1.0, step: 0.1, wraps: true, deltaSteps: 1), 0.0)

        v = 1.0
        for _ in 0..<10 {
            v = NvStepperModel.stepValue(current: v, min: 0.0, max: 1.0, step: 0.1, wraps: true, deltaSteps: -1) ?? -1
        }
        XCTAssertEqual(v, 0.0)
        XCTAssertEqual(NvStepperModel.stepValue(current: v, min: 0.0, max: 1.0, step: 0.1, wraps: true, deltaSteps: -1), 1.0)

        XCTAssertEqual(NvStepperModel.stepValue(current: 0.6, min: 0.1, max: 0.7, step: 0.1, wraps: true, deltaSteps: 1), 0.7)
        XCTAssertEqual(NvStepperModel.stepValue(current: 0.9, min: 0.0, max: 1.0, step: 0.3, wraps: true, deltaSteps: 1), 1.0)

        // Large equal bounds (|min| >= 2^53) never step and clamp safely.
        XCTAssertNil(NvStepperModel.stepValue(current: 1e20, min: 1e20, max: 1e20, step: 1.0, wraps: true, deltaSteps: 1))
        XCTAssertFalse(NvStepperModel.canDecrement(current: 1e20, min: 1e20, max: 1e20, wraps: true, disabled: false))
        XCTAssertFalse(NvStepperModel.canIncrement(current: 1e20, min: 1e20, max: 1e20, wraps: true, disabled: false))

        XCTAssertEqual(NvStepperModel.encodeValue(-0.0), Float(0).bitPattern)
        XCTAssertEqual(NvStepperModel.decodeValue(Float(5.5).bitPattern), 5.5)
        XCTAssertNil(NvStepperModel.decodeValue(Float.nan.bitPattern))
    }

    func testDecodeStepperTableWordsAndPolicy() throws {
        let schema = Key64(0x57E9_0001)
        let textBytes = Array("Copies".utf8)
        let tint = Rgba(r: 37, g: 99, b: 235, a: 255)
        let slot: UInt32 = 10

        var nodeRows = [StubNodeRow](repeating: StubNodeRow(), count: 4)
        for i in 1...3 {
            nodeRows[i].flags = nodeRowFlagLive
            if i <= 2 { nodeRows[i].table_set.0 = UInt32(1) << slot }
        }
        let rects = [StubLayoutRect](repeating: StubLayoutRect(), count: nodeRows.count)

        var customRow = NvStepperTables.Stepper.defaults
        customRow[Int(NvStepperTables.Stepper.value.word)] = Float(5).bitPattern
        customRow[Int(NvStepperTables.Stepper.min.word)] = Float(1).bitPattern
        customRow[Int(NvStepperTables.Stepper.max.word)] = Float(10).bitPattern
        customRow[Int(NvStepperTables.Stepper.step.word)] = Float(0.5).bitPattern
        customRow[Int(NvStepperTables.Stepper.wraps.word)] = (1 << NvStepperTables.Stepper.wraps.shift)
            | (1 << NvStepperTables.Stepper.disabled.shift)
        customRow[Int(NvStepperTables.Stepper.label.word)] = 0
        customRow[Int(NvStepperTables.Stepper.label.word) + 1] = 6
        customRow[Int(NvStepperTables.Stepper.tint.word)] = 1
        customRow[Int(NvStepperTables.Stepper.tint.valWord)] = tint.packed

        var tableWords: [UInt32] = []
        tableWords.append(contentsOf: NvStepperTables.Stepper.defaults)
        tableWords.append(contentsOf: customRow)

        let owners = (1...2).map { NodeId(index: UInt32($0), generation: 0).raw }
        let dir: [UInt32] = [0]
        var pages = [UInt32](repeating: 0, count: Int(nvRowIndexPageLen))
        for i in 1...2 { pages[i] = UInt32(i) }
        let facts = stubSceneFacts(nodeCapacity: nodeRows.count)

        try nodeRows.withUnsafeBufferPointer { rp in
            try rects.withUnsafeBufferPointer { rcp in
                try textBytes.withUnsafeBufferPointer { txp in
                    try tableWords.withUnsafeBufferPointer { twp in
                        try owners.withUnsafeBufferPointer { op in
                            try dir.withUnsafeBufferPointer { dp in
                                try pages.withUnsafeBufferPointer { pp in
                                    var tv = StubTableView(
                                        key_lo: NvStepperTables.Stepper.key.lo,
                                        key_hi: NvStepperTables.Stepper.key.hi,
                                        slot: slot,
                                        words: UInt32(NvStepperTables.Stepper.words),
                                        row_count: 2,
                                        row_index_dir_len: UInt32(dir.count),
                                        row_index_page_count: 1,
                                        rows: twp.baseAddress,
                                        owners: op.baseAddress,
                                        row_index_dir: dp.baseAddress,
                                        row_index_pages: pp.baseAddress
                                    )
                                    try withUnsafePointer(to: &tv) { tvp in
                                        let view = StubSceneView(
                                            schema_hash: schema.value,
                                            node_capacity: UInt32(nodeRows.count),
                                            text_slab_len: UInt32(textBytes.count),
                                            table_count: 1,
                                            rows: rp.baseAddress,
                                            rects: rcp.baseAddress,
                                            text_slab: txp.baseAddress,
                                            tables: tvp,
                                            facts: facts.entries.baseAddress,
                                            fact_count: facts.count
                                        )
                                        let reader = try SceneReader.open(view, expectedSchema: schema)
                                        let defModel = try XCTUnwrap(NvStepperModel.decode(reader: reader, node: 1))
                                        XCTAssertEqual(defModel.value, 0)
                                        XCTAssertEqual(defModel.min, 0)
                                        XCTAssertEqual(defModel.max, 100)
                                        XCTAssertEqual(defModel.step, 1)
                                        XCTAssertFalse(defModel.wraps)
                                        XCTAssertFalse(defModel.disabled)

                                        let model = try XCTUnwrap(NvStepperModel.decode(reader: reader, node: 2))
                                        XCTAssertEqual(model.value, 5)
                                        XCTAssertEqual(model.min, 1)
                                        XCTAssertEqual(model.max, 10)
                                        XCTAssertEqual(model.step, 0.5)
                                        XCTAssertTrue(model.wraps)
                                        XCTAssertTrue(model.disabled)
                                        XCTAssertEqual(model.label, "Copies")
                                        XCTAssertEqual(model.tint, tint)
                                        XCTAssertNil(NvStepperModel.decode(reader: reader, node: 3))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        XCTAssertEqual(NvStepperModel.defaultWidthPx, 94)
        XCTAssertEqual(NvStepperModel.defaultHeightPx, 32)
        XCTAssertEqual(NvStepperModel.minWidthPx, 64)
        XCTAssertEqual(NvStepperModel.disabledAlpha, 0.5, accuracy: 1e-6)
        XCTAssertNotEqual(NvStepperModel.defaultSurfaceColor(dark: false), NvStepperModel.defaultSurfaceColor(dark: true))
    }

    #if canImport(SwiftUI)
    @MainActor
    func testDisplayViewDispatchesChangeAndCommitAndBlocksDisabled() {
        final class Box: @unchecked Sendable { var changes: [Float] = []; var commits: [Float] = [] }
        let box = Box()
        let model = NvStepperModel(value: 5, min: 0, max: 10, step: 1)
        let view = NvStepperDisplayView(
            model: model,
            onChange: { box.changes.append($0) },
            onCommit: { box.commits.append($0) }
        )
        view.dispatchStep(6)
        view.dispatchStep(5) // unchanged -> suppressed
        XCTAssertEqual(box.changes, [6])
        XCTAssertEqual(box.commits, [6])

        let disView = NvStepperDisplayView(
            model: NvStepperModel(value: 5, disabled: true),
            onChange: { box.changes.append($0) },
            onCommit: { box.commits.append($0) }
        )
        disView.dispatchStep(6)
        XCTAssertEqual(box.changes, [6])
        XCTAssertEqual(box.commits, [6])
    }
    #endif
}
