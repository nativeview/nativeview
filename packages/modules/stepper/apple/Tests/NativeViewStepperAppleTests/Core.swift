import Foundation
import NativeViewHost
import XCTest
@testable import NativeViewStepperApple
#if canImport(SwiftUI)
import SwiftUI
#endif

private struct StepperTestNodeRow: NodeRowABI {
    var table_set: (UInt32, UInt32, UInt32, UInt32) = (0, 0, 0, 0)
    var parent: UInt32 = 0; var child_off: UInt32 = 0; var child_len: UInt32 = 0
    var generation: UInt8 = 0; var primary_slot: UInt8 = primarySlotNone; var effects: UInt8 = 0; var flags: UInt8 = 0
}
private struct StepperTestLayoutRect: LayoutRectABI { var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0 }
private struct StepperTestScrollOffset: ScrollOffsetABI { var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0 }
private struct StepperTestTextRun: TextRunABI {
    var text_off: UInt32 = 0; var text_len: UInt32 = 0; var node_id: UInt32 = 0
    var color: UInt32 = 0; var background: UInt32 = 0; var font_size: Float = 0
    var letter_spacing: Float = 0; var line_height: Float = 0; var font_family_off: UInt32 = 0
    var font_family_len: UInt32 = 0; var font_weight: UInt16 = 400; var line_height_unit: UInt8 = 0
    var font_style: UInt8 = 0; var text_decoration: UInt8 = 0; var run_flags: UInt8 = 0
    var font_variations: UInt32 = 0; var font_var_off: UInt16 = 0; var font_var_len: UInt16 = 0
    var font_features: UInt32 = 0; var font_feat_off: UInt16 = 0; var font_feat_len: UInt16 = 0; var baseline_shift: Float = 0
}
private struct StepperTestParagraphSpan: ParagraphSpanABI {
    var owner_node_id: UInt32 = 0; var text_off: UInt32 = 0; var text_len: UInt32 = 0
    var run_off: UInt32 = 0; var run_len: UInt32 = 0; var max_lines: UInt32 = 0
    var text_align: UInt8 = 0; var white_space: UInt8 = 0; var word_break: UInt8 = 0
    var overflow_wrap: UInt8 = 0; var base_direction: UInt8 = 0; var flags: UInt8 = 0
}
private struct StepperTestOverlayItem: OverlayItemABI {
    var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0
    var flags: UInt16 = 0; var layer: UInt8 = 0; var _pad: UInt8 = 0
    var backdrop_color: UInt32 = 0; var anchor_node_id: UInt32 = 0
}
private struct StepperTestSceneFact: SceneFactABI {
    var fact_id: UInt64; var stride: UInt32; var count: UInt32; var data: UnsafePointer<UInt8>!
}
private struct StepperTestTableView: TableViewABI {
    var key_lo: UInt32; var key_hi: UInt32; var slot: UInt32; var words: UInt32
    var row_count: UInt32; var dirty_count: UInt32 = 0; var detached_count: UInt32 = 0
    var row_index_dir_len: UInt32; var row_index_page_count: UInt32
    var rows: UnsafePointer<UInt32>!; var owners: UnsafePointer<UInt32>!
    var dirty_owners: UnsafePointer<UInt32>! = nil; var detached_owners: UnsafePointer<UInt32>! = nil
    var row_index_dir: UnsafePointer<UInt32>!; var row_index_pages: UnsafePointer<UInt32>!
}
private struct StepperTestSceneView: SceneViewABI {
    typealias Row = StepperTestNodeRow; typealias Rect = StepperTestLayoutRect; typealias Table = StepperTestTableView
    typealias Scroll = StepperTestScrollOffset; typealias ParagraphSpan = StepperTestParagraphSpan
    typealias TextRun = StepperTestTextRun; typealias OverlayItem = StepperTestOverlayItem; typealias Fact = StepperTestSceneFact

    var schema_hash: UInt64; var frame_id: UInt64 = 1; var node_capacity: UInt32
    var dirty_count: UInt32 = 0; var removed_count: UInt32 = 0; var text_slab_len: UInt32
    var children_slab_len: UInt32 = 0; var table_count: UInt32; var scroll_count: UInt32 = 0
    var scene_epoch: UInt32 = 1; var dirty_resource_count: UInt32 = 0; var moved_count: UInt32 = 0
    var paragraph_count: UInt32 = 0; var paragraph_run_count: UInt32 = 0; var paragraph_text_len: UInt32 = 0
    var overlay_count: UInt32 = 0
    var rows: UnsafePointer<Row>!; var rects: UnsafePointer<Rect>!
    var text_slab: UnsafePointer<UInt8>!; var children_slab: UnsafePointer<UInt32>! = nil
    var dirty_indices: UnsafePointer<UInt32>! = nil; var removed_ids: UnsafePointer<UInt32>! = nil
    var tables: UnsafePointer<Table>!; var scroll_offsets: UnsafePointer<Scroll>! = nil
    var dirty_resources: UnsafePointer<UInt32>! = nil; var moved_indices: UnsafePointer<UInt32>! = nil
    var node_to_paragraph: UnsafePointer<UInt32>! = nil; var paragraphs: UnsafePointer<ParagraphSpan>! = nil
    var paragraph_runs: UnsafePointer<TextRun>! = nil; var paragraph_text: UnsafePointer<UInt8>! = nil
    var overlays: UnsafePointer<OverlayItem>! = nil; var facts: UnsafePointer<Fact>!; var fact_count: UInt32
}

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

        var nodeRows = [StepperTestNodeRow](repeating: StepperTestNodeRow(), count: 4)
        for i in 1...3 {
            nodeRows[i].flags = nodeRowFlagLive
            if i <= 2 { nodeRows[i].table_set.0 = UInt32(1) << slot }
        }
        let rects = [StepperTestLayoutRect](repeating: StepperTestLayoutRect(), count: nodeRows.count)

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
        let facts = SceneFactsTable<StepperTestSceneFact>(nodeCapacity: nodeRows.count) {
            StepperTestSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }

        try nodeRows.withUnsafeBufferPointer { rp in
            try rects.withUnsafeBufferPointer { rcp in
                try textBytes.withUnsafeBufferPointer { txp in
                    try tableWords.withUnsafeBufferPointer { twp in
                        try owners.withUnsafeBufferPointer { op in
                            try dir.withUnsafeBufferPointer { dp in
                                try pages.withUnsafeBufferPointer { pp in
                                    var tv = StepperTestTableView(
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
                                        let view = StepperTestSceneView(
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
