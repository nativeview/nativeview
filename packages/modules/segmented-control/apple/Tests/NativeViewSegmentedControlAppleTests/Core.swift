import Foundation
import NativeViewHost
import XCTest
@testable import NativeViewSegmentedControlApple
#if canImport(SwiftUI)
import SwiftUI
#endif

private struct SegTestNodeRow: NodeRowABI {
    var table_set: (UInt32, UInt32, UInt32, UInt32) = (0, 0, 0, 0)
    var parent: UInt32 = 0; var child_off: UInt32 = 0; var child_len: UInt32 = 0
    var generation: UInt8 = 0; var primary_slot: UInt8 = primarySlotNone; var effects: UInt8 = 0; var flags: UInt8 = 0
}
private struct SegTestLayoutRect: LayoutRectABI { var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0 }
private struct SegTestScrollOffset: ScrollOffsetABI { var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0 }
private struct SegTestTextRun: TextRunABI {
    var text_off: UInt32 = 0; var text_len: UInt32 = 0; var node_id: UInt32 = 0
    var color: UInt32 = 0; var background: UInt32 = 0; var font_size: Float = 0
    var letter_spacing: Float = 0; var line_height: Float = 0; var font_family_off: UInt32 = 0
    var font_family_len: UInt32 = 0; var font_weight: UInt16 = 400; var line_height_unit: UInt8 = 0
    var font_style: UInt8 = 0; var text_decoration: UInt8 = 0; var run_flags: UInt8 = 0
    var font_variations: UInt32 = 0; var font_var_off: UInt16 = 0; var font_var_len: UInt16 = 0
    var font_features: UInt32 = 0; var font_feat_off: UInt16 = 0; var font_feat_len: UInt16 = 0; var baseline_shift: Float = 0
}
private struct SegTestParagraphSpan: ParagraphSpanABI {
    var owner_node_id: UInt32 = 0; var text_off: UInt32 = 0; var text_len: UInt32 = 0
    var run_off: UInt32 = 0; var run_len: UInt32 = 0; var max_lines: UInt32 = 0
    var text_align: UInt8 = 0; var white_space: UInt8 = 0; var word_break: UInt8 = 0
    var overflow_wrap: UInt8 = 0; var base_direction: UInt8 = 0; var flags: UInt8 = 0
}
private struct SegTestOverlayItem: OverlayItemABI {
    var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0
    var flags: UInt16 = 0; var layer: UInt8 = 0; var _pad: UInt8 = 0
    var backdrop_color: UInt32 = 0; var anchor_node_id: UInt32 = 0
}
private struct SegTestSceneFact: SceneFactABI {
    var fact_id: UInt64; var stride: UInt32; var count: UInt32; var data: UnsafePointer<UInt8>!
}
private struct SegTestTableView: TableViewABI {
    var key_lo: UInt32; var key_hi: UInt32; var slot: UInt32; var words: UInt32
    var row_count: UInt32; var dirty_count: UInt32 = 0; var detached_count: UInt32 = 0
    var row_index_dir_len: UInt32; var row_index_page_count: UInt32
    var rows: UnsafePointer<UInt32>!; var owners: UnsafePointer<UInt32>!
    var dirty_owners: UnsafePointer<UInt32>! = nil; var detached_owners: UnsafePointer<UInt32>! = nil
    var row_index_dir: UnsafePointer<UInt32>!; var row_index_pages: UnsafePointer<UInt32>!
}
private struct SegTestSceneView: SceneViewABI {
    typealias Row = SegTestNodeRow; typealias Rect = SegTestLayoutRect; typealias Table = SegTestTableView
    typealias Scroll = SegTestScrollOffset; typealias ParagraphSpan = SegTestParagraphSpan
    typealias TextRun = SegTestTextRun; typealias OverlayItem = SegTestOverlayItem; typealias Fact = SegTestSceneFact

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

final class NativeViewSegmentedControlAppleTests: XCTestCase {
    func testSegmentedOptionsCodecRoundtripAndMalformedRejection() throws {
        let items = [
            NvSegmentOption(value: "day", label: "Day"),
            NvSegmentOption(value: "week", label: "Week", disabled: true),
            NvSegmentOption(value: "month", label: "Μήνας"),
        ]
        let encoded = try XCTUnwrap(NvSegmentedOptionsCodec.encode(items))
        XCTAssertEqual(NvSegmentedOptionsCodec.decode(bytes: encoded), items)

        XCTAssertEqual(NvSegmentedOptionsCodec.decode(bytes: [0, 0, 0, 0]), [])
        XCTAssertNil(NvSegmentedOptionsCodec.decode(bytes: []))
        XCTAssertNil(NvSegmentedOptionsCodec.decode(bytes: [0, 0, 0]))

        // Over maxSegments (33 > 32) rejected.
        XCTAssertNil(NvSegmentedOptionsCodec.decode(bytes: [33, 0, 0, 0]))
        XCTAssertNil(NvSegmentedOptionsCodec.decode(bytes: [0x00, 0x00, 0x00, 0x80]))
        XCTAssertNil(NvSegmentedOptionsCodec.decode(bytes: [0xFF, 0xFF, 0xFF, 0xFF]))

        // Unknown flag bits rejected.
        var badFlags = encoded
        badFlags[4] = 0b10
        XCTAssertNil(NvSegmentedOptionsCodec.decode(bytes: badFlags))

        // Non-zero trailing padding byte on 3-byte "day" value rejected.
        var badPad = encoded
        badPad[15] = 0xFF
        XCTAssertNil(NvSegmentedOptionsCodec.decode(bytes: badPad))

        // Invalid UTF-8 rejected.
        var badUtf8 = encoded
        badUtf8[12] = 0xFF
        XCTAssertNil(NvSegmentedOptionsCodec.decode(bytes: badUtf8))

        // Extra trailing word and truncation rejected.
        var extra = encoded
        extra.append(contentsOf: [0, 0, 0, 0])
        XCTAssertNil(NvSegmentedOptionsCodec.decode(bytes: extra))
        XCTAssertNil(NvSegmentedOptionsCodec.decode(bytes: Array(encoded.dropLast(4))))

        // Overlong list (> 32) and overlong string fail encode cleanly.
        let tooMany = (0...NvSegmentedOptionsCodec.maxSegments).map { NvSegmentOption(value: "v\($0)", label: "L\($0)") }
        XCTAssertNil(NvSegmentedOptionsCodec.encode(tooMany))
        let overlong = [NvSegmentOption(value: String(repeating: "x", count: NvSegmentedOptionsCodec.maxStrBytes + 1), label: "ok")]
        XCTAssertNil(NvSegmentedOptionsCodec.encode(overlong))
    }

    func testDecodeSegmentedControlTableWordsAndPolicy() throws {
        let schema = Key64(0x5E60_0001)
        let textBytes = Array("Time range".utf8)
        let tint = Rgba(r: 37, g: 99, b: 235, a: 255)
        let slot: UInt32 = 11
        let options = [
            NvSegmentOption(value: "day", label: "Day"),
            NvSegmentOption(value: "week", label: "Week", disabled: true),
            NvSegmentOption(value: "month", label: "Month"),
        ]
        let optBytes = try XCTUnwrap(NvSegmentedOptionsCodec.encode(options))

        var nodeRows = [SegTestNodeRow](repeating: SegTestNodeRow(), count: 4)
        for i in 1...3 {
            nodeRows[i].flags = nodeRowFlagLive
            if i <= 2 { nodeRows[i].table_set.0 = UInt32(1) << slot }
        }
        let rects = [SegTestLayoutRect](repeating: SegTestLayoutRect(), count: nodeRows.count)

        var customRow = NvSegmentedControlTables.SegmentedControl.defaults
        customRow[Int(NvSegmentedControlTables.SegmentedControl.options.word)] = 9
        customRow[Int(NvSegmentedControlTables.SegmentedControl.selectedIndex.word)] = UInt32(bitPattern: 2)
        customRow[Int(NvSegmentedControlTables.SegmentedControl.disabled.word)] = 1
        customRow[Int(NvSegmentedControlTables.SegmentedControl.label.word)] = 0
        customRow[Int(NvSegmentedControlTables.SegmentedControl.label.word) + 1] = UInt32(textBytes.count)
        customRow[Int(NvSegmentedControlTables.SegmentedControl.tint.word)] = 1
        customRow[Int(NvSegmentedControlTables.SegmentedControl.tint.valWord)] = tint.packed

        var tableWords: [UInt32] = []
        tableWords.append(contentsOf: NvSegmentedControlTables.SegmentedControl.defaults)
        tableWords.append(contentsOf: customRow)

        let owners = (1...2).map { NodeId(index: UInt32($0), generation: 0).raw }
        let dir: [UInt32] = [0]
        var pages = [UInt32](repeating: 0, count: Int(nvRowIndexPageLen))
        for i in 1...2 { pages[i] = UInt32(i) }
        let facts = SceneFactsTable<SegTestSceneFact>(nodeCapacity: nodeRows.count) {
            SegTestSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }

        try nodeRows.withUnsafeBufferPointer { rp in
            try rects.withUnsafeBufferPointer { rcp in
                try textBytes.withUnsafeBufferPointer { txp in
                    try tableWords.withUnsafeBufferPointer { twp in
                        try owners.withUnsafeBufferPointer { op in
                            try dir.withUnsafeBufferPointer { dp in
                                try pages.withUnsafeBufferPointer { pp in
                                    var tv = SegTestTableView(
                                        key_lo: NvSegmentedControlTables.SegmentedControl.key.lo,
                                        key_hi: NvSegmentedControlTables.SegmentedControl.key.hi,
                                        slot: slot,
                                        words: UInt32(NvSegmentedControlTables.SegmentedControl.words),
                                        row_count: 2,
                                        row_index_dir_len: UInt32(dir.count),
                                        row_index_page_count: 1,
                                        rows: twp.baseAddress,
                                        owners: op.baseAddress,
                                        row_index_dir: dp.baseAddress,
                                        row_index_pages: pp.baseAddress
                                    )
                                    try withUnsafePointer(to: &tv) { tvp in
                                        let view = SegTestSceneView(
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
                                        let defModel = try XCTUnwrap(NvSegmentedControlModel.decode(reader: reader, node: 1))
                                        XCTAssertEqual(defModel.selectedIndex, -1)
                                        XCTAssertNil(defModel.validSelectedIndex)
                                        XCTAssertFalse(defModel.disabled)
                                        XCTAssertEqual(defModel.options, [])

                                        let model = try XCTUnwrap(NvSegmentedControlModel.decode(reader: reader, node: 2) { resId, kind in
                                            resId == 9 && kind == NvSegmentedOptionsCodec.resourceKind ? optBytes : nil
                                        })
                                        XCTAssertEqual(model.options, options)
                                        XCTAssertEqual(model.selectedIndex, 2)
                                        XCTAssertEqual(model.validSelectedIndex, 2)
                                        XCTAssertEqual(model.displayText, "Month")
                                        XCTAssertEqual(model.label, "Time range")
                                        XCTAssertTrue(model.disabled)
                                        XCTAssertEqual(model.tint, tint)
                                        XCTAssertNil(NvSegmentedControlModel.decode(reader: reader, node: 3))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        XCTAssertEqual(NvSegmentedControlPolicy.segmentedControlDefaultHeightPx, 32)
        XCTAssertEqual(NvSegmentedControlPolicy.segmentedControlMinSegmentWidthPx, 64)
        XCTAssertEqual(NvSegmentedControlModel.disabledAlpha, 0.5, accuracy: 1e-6)
        XCTAssertNotEqual(NvSegmentedControlModel.defaultTrackColor(dark: false), NvSegmentedControlModel.defaultTrackColor(dark: true))
    }

    #if canImport(SwiftUI)
    @MainActor
    func testDisplayViewGuardsDisabledSegmentsAndRendersCleanly() {
        final class Box: @unchecked Sendable { var values: [Int] = [] }
        let emitted = Box()
        let model = NvSegmentedControlModel(
            options: [
                NvSegmentOption(value: "day", label: "Day"),
                NvSegmentOption(value: "week", label: "Week", disabled: true),
                NvSegmentOption(value: "month", label: "Month"),
            ],
            selectedIndex: 0
        )
        let view = NvSegmentedControlDisplayView(model: model, onChange: { emitted.values.append($0) })
        view.selectSegment(0)  // already-selected no-op blocked
        view.selectSegment(1)  // disabled segment blocked
        view.selectSegment(-1) // out-of-range blocked
        view.selectSegment(99) // out-of-range blocked
        view.selectSegment(2)  // valid segment forwarded
        XCTAssertEqual(emitted.values, [2])
        let renderer = ImageRenderer(content: view.frame(width: 220, height: 32))
        renderer.scale = 1
        XCTAssertNotNil(renderer.cgImage)
    }
    #endif
}
