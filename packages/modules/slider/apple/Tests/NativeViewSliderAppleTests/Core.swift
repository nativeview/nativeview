import Foundation
import NativeViewHost
import XCTest
@testable import NativeViewSliderApple
#if canImport(SwiftUI)
import SwiftUI
#endif

private struct SliderTestNodeRow: NodeRowABI {
    var table_set: (UInt32, UInt32, UInt32, UInt32) = (0, 0, 0, 0)
    var parent: UInt32 = 0; var child_off: UInt32 = 0; var child_len: UInt32 = 0
    var generation: UInt8 = 0; var primary_slot: UInt8 = primarySlotNone; var effects: UInt8 = 0; var flags: UInt8 = 0
}
private struct SliderTestLayoutRect: LayoutRectABI { var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0 }
private struct SliderTestScrollOffset: ScrollOffsetABI { var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0 }
private struct SliderTestTextRun: TextRunABI {
    var text_off: UInt32 = 0; var text_len: UInt32 = 0; var node_id: UInt32 = 0
    var color: UInt32 = 0; var background: UInt32 = 0; var font_size: Float = 0
    var letter_spacing: Float = 0; var line_height: Float = 0; var font_family_off: UInt32 = 0
    var font_family_len: UInt32 = 0; var font_weight: UInt16 = 400; var line_height_unit: UInt8 = 0
    var font_style: UInt8 = 0; var text_decoration: UInt8 = 0; var run_flags: UInt8 = 0
    var font_variations: UInt32 = 0; var font_var_off: UInt16 = 0; var font_var_len: UInt16 = 0
    var font_features: UInt32 = 0; var font_feat_off: UInt16 = 0; var font_feat_len: UInt16 = 0; var baseline_shift: Float = 0
}
private struct SliderTestParagraphSpan: ParagraphSpanABI {
    var owner_node_id: UInt32 = 0; var text_off: UInt32 = 0; var text_len: UInt32 = 0
    var run_off: UInt32 = 0; var run_len: UInt32 = 0; var max_lines: UInt32 = 0
    var text_align: UInt8 = 0; var white_space: UInt8 = 0; var word_break: UInt8 = 0
    var overflow_wrap: UInt8 = 0; var base_direction: UInt8 = 0; var flags: UInt8 = 0
}
private struct SliderTestOverlayItem: OverlayItemABI {
    var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0
    var flags: UInt16 = 0; var layer: UInt8 = 0; var _pad: UInt8 = 0
    var backdrop_color: UInt32 = 0; var anchor_node_id: UInt32 = 0
}
private struct SliderTestSceneFact: SceneFactABI {
    var fact_id: UInt64; var stride: UInt32; var count: UInt32; var data: UnsafePointer<UInt8>!
}
private struct SliderTestTableView: TableViewABI {
    var key_lo: UInt32; var key_hi: UInt32; var slot: UInt32; var words: UInt32
    var row_count: UInt32; var dirty_count: UInt32 = 0; var detached_count: UInt32 = 0
    var row_index_dir_len: UInt32; var row_index_page_count: UInt32
    var rows: UnsafePointer<UInt32>!; var owners: UnsafePointer<UInt32>!
    var dirty_owners: UnsafePointer<UInt32>! = nil; var detached_owners: UnsafePointer<UInt32>! = nil
    var row_index_dir: UnsafePointer<UInt32>!; var row_index_pages: UnsafePointer<UInt32>!
}
private struct SliderTestSceneView: SceneViewABI {
    typealias Row = SliderTestNodeRow; typealias Rect = SliderTestLayoutRect; typealias Table = SliderTestTableView
    typealias Scroll = SliderTestScrollOffset; typealias ParagraphSpan = SliderTestParagraphSpan
    typealias TextRun = SliderTestTextRun
    typealias OverlayItem = SliderTestOverlayItem; typealias Fact = SliderTestSceneFact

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

final class NativeViewSliderAppleTests: XCTestCase {
    func testDecodeSliderTableWordsRangeMathAndPolicy() throws {
        let schema = Key64(0x511D_E001)
        let textBytes = Array("Gain".utf8)
        let tint = Rgba(r: 37, g: 99, b: 235, a: 255)
        let slot: UInt32 = 8

        var nodeRows = [SliderTestNodeRow](repeating: SliderTestNodeRow(), count: 4)
        for i in 1...3 {
            nodeRows[i].flags = nodeRowFlagLive
            if i <= 2 { nodeRows[i].table_set.0 = UInt32(1) << slot }
        }
        let rects = [SliderTestLayoutRect](repeating: SliderTestLayoutRect(), count: nodeRows.count)

        var customRow = NvSliderTables.Slider.defaults
        customRow[Int(NvSliderTables.Slider.value.word)] = Float(42.5).bitPattern
        customRow[Int(NvSliderTables.Slider.min.word)] = Float(10.0).bitPattern
        customRow[Int(NvSliderTables.Slider.max.word)] = Float(90.0).bitPattern
        customRow[Int(NvSliderTables.Slider.step.word)] = Float(2.5).bitPattern
        customRow[Int(NvSliderTables.Slider.disabled.word)] = 1
        customRow[Int(NvSliderTables.Slider.vertical.word)] = 1
        customRow[Int(NvSliderTables.Slider.label.word)] = 0
        customRow[Int(NvSliderTables.Slider.label.word) + 1] = 4
        customRow[Int(NvSliderTables.Slider.tint.word)] = 1
        customRow[Int(NvSliderTables.Slider.tint.valWord)] = tint.packed

        var tableWords: [UInt32] = []
        tableWords.append(contentsOf: NvSliderTables.Slider.defaults)
        tableWords.append(contentsOf: customRow)

        let owners = (1...2).map { NodeId(index: UInt32($0), generation: 0).raw }
        let dir: [UInt32] = [0]
        var pages = [UInt32](repeating: 0, count: Int(nvRowIndexPageLen))
        for i in 1...2 { pages[i] = UInt32(i) }
        let facts = SceneFactsTable<SliderTestSceneFact>(nodeCapacity: nodeRows.count) {
            SliderTestSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }

        try nodeRows.withUnsafeBufferPointer { rp in
            try rects.withUnsafeBufferPointer { rcp in
                try textBytes.withUnsafeBufferPointer { txp in
                    try tableWords.withUnsafeBufferPointer { twp in
                        try owners.withUnsafeBufferPointer { op in
                            try dir.withUnsafeBufferPointer { dp in
                                try pages.withUnsafeBufferPointer { pp in
                                    var tv = SliderTestTableView(
                                        key_lo: NvSliderTables.Slider.key.lo,
                                        key_hi: NvSliderTables.Slider.key.hi,
                                        slot: slot,
                                        words: UInt32(NvSliderTables.Slider.words),
                                        row_count: 2,
                                        row_index_dir_len: UInt32(dir.count),
                                        row_index_page_count: 1,
                                        rows: twp.baseAddress,
                                        owners: op.baseAddress,
                                        row_index_dir: dp.baseAddress,
                                        row_index_pages: pp.baseAddress
                                    )
                                    try withUnsafePointer(to: &tv) { tvp in
                                        let view = SliderTestSceneView(
                                            schema_hash: schema.value,
                                            node_capacity: UInt32(nodeRows.count),
                                            text_slab_len: UInt32(textBytes.count),
                                            table_count: 1,
                                            rows: rp.baseAddress,
                                            rects: rcp.baseAddress,
                                            text_slab: txp.baseAddress,
                                            tables: tvp,
                                            facts: UnsafePointer(facts.entries.baseAddress),
                                            fact_count: facts.count
                                        )
                                        let reader = try SceneReader.open(view, expectedSchema: schema)

                                        let def = try XCTUnwrap(NvSliderModel.decode(reader: reader, node: 1))
                                        XCTAssertEqual(def, NvSliderModel())
                                        XCTAssertEqual(def.min, 0)
                                        XCTAssertEqual(def.max, 100)

                                        let custom = try XCTUnwrap(NvSliderModel.decode(reader: reader, node: 2))
                                        XCTAssertEqual(custom.value, 42.5)
                                        XCTAssertEqual(custom.min, 10.0)
                                        XCTAssertEqual(custom.max, 90.0)
                                        XCTAssertEqual(custom.step, 2.5)
                                        XCTAssertTrue(custom.disabled)
                                        XCTAssertTrue(custom.vertical)
                                        XCTAssertEqual(custom.label, "Gain")
                                        XCTAssertEqual(custom.tint, tint)
                                        XCTAssertEqual(custom.quantize(43.9), 45.0)
                                        XCTAssertEqual(custom.fraction, (42.5 - 10.0) / 80.0, accuracy: 1e-5)

                                        XCTAssertNil(NvSliderModel.decode(reader: reader, node: 3))
                                        XCTAssertEqual(NvSliderPolicy.sliderDefaultLengthPx, 160)
                                        XCTAssertEqual(NvSliderTables.Slider.Event.change.rawValue, 0)
                                        XCTAssertEqual(NvSliderTables.Slider.Event.commit.rawValue, 1)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    func testSliderMathHandlesEdgeCases() {
        XCTAssertEqual(NvSliderModel.quantize(value: 23.0, min: 0, max: 100, step: 5), 25.0)
        XCTAssertEqual(NvSliderModel.quantize(value: 10.0, min: 0, max: 10, step: 3), 10.0)
        XCTAssertEqual(NvSliderModel.quantize(value: 23.0, min: 100, max: 0, step: 5), 25.0)
        XCTAssertEqual(NvSliderModel.quantize(value: .nan, min: 10, max: 50, step: 5), 10.0)
        XCTAssertEqual(NvSliderModel.fraction(value: 50, min: 0, max: 100), 0.5, accuracy: 1e-6)
        XCTAssertEqual(NvSliderModel.fraction(value: 50, min: 10, max: 10), 0.0)

        XCTAssertEqual(NvSliderModel.defaultLengthPx, 160)
        XCTAssertEqual(NvSliderModel.thicknessPx, 28)
        XCTAssertEqual(NvSliderModel.railThicknessPx, 4)
        XCTAssertEqual(NvSliderModel.thumbDiameterPx, 20)
        XCTAssertEqual(NvSliderModel.defaultFillColor, Rgba(r: 0x25, g: 0x63, b: 0xEB, a: 0xFF))
        XCTAssertEqual(NvSliderModel.defaultTrackColor, Rgba(r: 0xE2, g: 0xE8, b: 0xF0, a: 0xFF))
        XCTAssertEqual(NvSliderModel.defaultThumbColor, Rgba(r: 0xFF, g: 0xFF, b: 0xFF, a: 0xFF))
        XCTAssertEqual(NvSliderModel.defaultThumbBorderColor, Rgba(r: 0x94, g: 0xA3, b: 0xB8, a: 0xFF))
        XCTAssertEqual(NvSliderModel.defaultDisabledColor, Rgba(r: 0x94, g: 0xA3, b: 0xB8, a: 0x80))

        let customTint = Rgba(r: 16, g: 185, b: 129, a: 255)
        let enabledDefault = NvSliderModel(value: 50, disabled: false)
        let enabledTinted = NvSliderModel(value: 50, disabled: false, tint: customTint)
        let disabledTinted = NvSliderModel(value: 50, disabled: true, tint: customTint)
        XCTAssertEqual(enabledDefault.effectiveFillColor(), NvSliderModel.defaultFillColor)
        XCTAssertEqual(enabledTinted.effectiveFillColor(), customTint)
        XCTAssertEqual(disabledTinted.effectiveFillColor(), NvSliderModel.defaultDisabledColor)
        XCTAssertEqual(enabledTinted.effectiveFillColor(disabled: true), NvSliderModel.defaultDisabledColor)
        XCTAssertEqual(enabledDefault.effectiveThumbBorderColor(), NvSliderModel.defaultThumbBorderColor)
        XCTAssertEqual(disabledTinted.effectiveThumbBorderColor(), NvSliderModel.defaultDisabledColor)
    }

    #if canImport(SwiftUI)
    @MainActor
    func testDisplayViewCommitsLatestValueReachesMaxOnNonDividingStepAndClearsStale() {
        final class Log: @unchecked Sendable { var changes: [Float] = []; var commits: [Float] = [] }
        let log = Log()
        let view = NvSliderDisplayView(
            model: NvSliderModel(value: 0, min: 0, max: 10, step: 3),
            onChange: { log.changes.append($0) },
            onCommit: { log.commits.append($0) }
        )
        let binding = view.makeValueBinding()
        binding.wrappedValue = 10.0
        view.handleEditingChanged(false)
        XCTAssertEqual(log.changes, [10.0], "non-dividing step=3 on [0,10] must reach max=10")
        XCTAssertEqual(log.commits, [10.0], "onCommit must receive latest interacted quantized value")

        // Next commit without drag must NOT replay stale 10.0; falls back to model.quantizedValue (0.0).
        view.handleEditingChanged(false)
        XCTAssertEqual(log.commits, [10.0, 0.0])
    }

    @MainActor
    func testDisplayViewRendersCleanly() throws {
        let renderer = ImageRenderer(content: NvSliderDisplayView(model: NvSliderModel(value: 40, min: 0, max: 100, step: 5)).frame(width: 160, height: 28))
        renderer.scale = 1
        let img = try XCTUnwrap(renderer.cgImage)
        XCTAssertGreaterThan(img.width, 0)
        XCTAssertGreaterThan(img.height, 0)
    }
    #endif
}
