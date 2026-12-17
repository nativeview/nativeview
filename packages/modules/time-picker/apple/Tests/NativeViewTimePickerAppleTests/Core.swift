import Foundation
import NativeViewHost
import XCTest
@testable import NativeViewTimePickerApple
#if canImport(SwiftUI)
import SwiftUI
#endif

private struct TimePickerTestNodeRow: NodeRowABI {
    var table_set: (UInt32, UInt32, UInt32, UInt32) = (0, 0, 0, 0)
    var parent: UInt32 = 0; var child_off: UInt32 = 0; var child_len: UInt32 = 0
    var generation: UInt8 = 0; var primary_slot: UInt8 = primarySlotNone; var effects: UInt8 = 0; var flags: UInt8 = 0
}
private struct TimePickerTestLayoutRect: LayoutRectABI { var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0 }
private struct TimePickerTestScrollOffset: ScrollOffsetABI { var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0 }
private struct TimePickerTestTextRun: TextRunABI {
    var text_off: UInt32 = 0; var text_len: UInt32 = 0; var node_id: UInt32 = 0
    var color: UInt32 = 0; var background: UInt32 = 0; var font_size: Float = 0
    var letter_spacing: Float = 0; var line_height: Float = 0; var font_family_off: UInt32 = 0
    var font_family_len: UInt32 = 0; var font_weight: UInt16 = 400; var line_height_unit: UInt8 = 0
    var font_style: UInt8 = 0; var text_decoration: UInt8 = 0; var run_flags: UInt8 = 0
    var font_variations: UInt32 = 0; var font_var_off: UInt16 = 0; var font_var_len: UInt16 = 0
    var font_features: UInt32 = 0; var font_feat_off: UInt16 = 0; var font_feat_len: UInt16 = 0; var baseline_shift: Float = 0
}
private struct TimePickerTestParagraphSpan: ParagraphSpanABI {
    var owner_node_id: UInt32 = 0; var text_off: UInt32 = 0; var text_len: UInt32 = 0
    var run_off: UInt32 = 0; var run_len: UInt32 = 0; var max_lines: UInt32 = 0
    var text_align: UInt8 = 0; var white_space: UInt8 = 0; var word_break: UInt8 = 0
    var overflow_wrap: UInt8 = 0; var base_direction: UInt8 = 0; var flags: UInt8 = 0
}
private struct TimePickerTestOverlayItem: OverlayItemABI {
    var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0
    var flags: UInt16 = 0; var layer: UInt8 = 0; var _pad: UInt8 = 0
    var backdrop_color: UInt32 = 0; var anchor_node_id: UInt32 = 0
}
private struct TimePickerTestSceneFact: SceneFactABI {
    var fact_id: UInt64; var stride: UInt32; var count: UInt32; var data: UnsafePointer<UInt8>!
}
private struct TimePickerTestTableView: TableViewABI {
    var key_lo: UInt32; var key_hi: UInt32; var slot: UInt32; var words: UInt32
    var row_count: UInt32; var dirty_count: UInt32 = 0; var detached_count: UInt32 = 0
    var row_index_dir_len: UInt32; var row_index_page_count: UInt32
    var rows: UnsafePointer<UInt32>!; var owners: UnsafePointer<UInt32>!
    var dirty_owners: UnsafePointer<UInt32>! = nil; var detached_owners: UnsafePointer<UInt32>! = nil
    var row_index_dir: UnsafePointer<UInt32>!; var row_index_pages: UnsafePointer<UInt32>!
}
private struct TimePickerTestSceneView: SceneViewABI {
    typealias Row = TimePickerTestNodeRow; typealias Rect = TimePickerTestLayoutRect; typealias Table = TimePickerTestTableView
    typealias Scroll = TimePickerTestScrollOffset; typealias ParagraphSpan = TimePickerTestParagraphSpan
    typealias TextRun = TimePickerTestTextRun; typealias OverlayItem = TimePickerTestOverlayItem; typealias Fact = TimePickerTestSceneFact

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

final class NativeViewTimePickerAppleTests: XCTestCase {
    func testWallClockMathBoundsLocaleUtcRoundtripAndFormatting() throws {
        XCTAssertEqual(NvTimePickerModel.packTime(hour: 0, minute: 0, second: 0), 0)
        XCTAssertEqual(NvTimePickerModel.packTime(hour: 23, minute: 59, second: 59), 86_399)
        XCTAssertNil(NvTimePickerModel.packTime(hour: 24, minute: 0, second: 0))
        XCTAssertNil(NvTimePickerModel.unpackTime(-1))
        XCTAssertNil(NvTimePickerModel.unpackTime(86_400))

        XCTAssertEqual(NvTimePickerModel.normalizeStepSeconds(0), 60)
        XCTAssertTrue(NvTimePickerModel.showsSeconds(15))
        XCTAssertFalse(NvTimePickerModel.showsSeconds(60))
        XCTAssertTrue(NvTimePickerModel.showsSeconds(90))
        XCTAssertFalse(NvTimePickerModel.showsSeconds(120))
        XCTAssertTrue(NvTimePickerModel.showsSeconds(150))
        XCTAssertEqual(NvTimePickerModel.iosMinuteInterval(15), 1)
        XCTAssertEqual(NvTimePickerModel.iosMinuteInterval(90), 1)
        XCTAssertEqual(NvTimePickerModel.iosMinuteInterval(120), 2)
        XCTAssertEqual(NvTimePickerModel.iosMinuteInterval(150), 1)
        XCTAssertEqual(NvTimePickerModel.iosMinuteInterval(900), 15)
        XCTAssertEqual(NvTimePickerModel.iosMinuteInterval(420), 6)
        XCTAssertEqual(NvTimePickerModel.iosMinuteInterval(3600), 30)

        let inv = NvTimePickerModel.normalizeBounds(min: 61_200, max: 32_400)
        XCTAssertEqual(inv.lo, 32_400)
        XCTAssertEqual(inv.hi, 61_200)
        XCTAssertEqual(NvTimePickerModel.clampTime(0, min: 32_400, max: 61_200), 32_400)
        XCTAssertEqual(NvTimePickerModel.clampTime(80_000, min: 32_400, max: 61_200), 61_200)
        XCTAssertEqual(NvTimePickerModel.clampTime(-1, min: 32_400, max: 61_200), -1)

        XCTAssertEqual(NvTimePickerModel.encodeTimePayload(0), 0)
        XCTAssertEqual(NvTimePickerModel.encodeTimePayload(-1), UInt32.max)
        XCTAssertEqual(NvTimePickerModel.decodeTimePayload(UInt32.max), -1)
        XCTAssertEqual(NvTimePickerModel.decodeTimePayload(52_245), 52_245)
        XCTAssertNil(NvTimePickerModel.decodeTimePayload(86_400))

        XCTAssertEqual(NvTimePickerModel.formatDisplayTime(0, use24h: false, includeSeconds: false), "12:00 AM")
        XCTAssertEqual(NvTimePickerModel.formatDisplayTime(0, use24h: true, includeSeconds: false), "00:00")
        XCTAssertEqual(NvTimePickerModel.formatDisplayTime(52_245, use24h: false, includeSeconds: true), "2:30:45 PM")
        XCTAssertEqual(NvTimePickerModel.formatDisplayTime(52_245, use24h: true, includeSeconds: true), "14:30:45")

        for secs: Int32 in [0, 3_600, 43_200, 52_245, 86_399] {
            let d = try XCTUnwrap(NvTimePickerModel.date(fromSeconds: secs))
            XCTAssertEqual(NvTimePickerModel.seconds(from: d), secs)
        }
    }

    func testDecodeTimePickerTableWordsAndPolicy() throws {
        let schema = Key64(0x71DE_0001)
        let textBytes = Array("Pick timeAlarm".utf8) // "Pick time" (0..9), "Alarm" (9..14)
        let tint = Rgba(r: 37, g: 99, b: 235, a: 255)
        let slot: UInt32 = 10

        var nodeRows = [TimePickerTestNodeRow](repeating: TimePickerTestNodeRow(), count: 4)
        for i in 1...3 {
            nodeRows[i].flags = nodeRowFlagLive
            if i <= 2 { nodeRows[i].table_set.0 = UInt32(1) << slot }
        }
        let rects = [TimePickerTestLayoutRect](repeating: TimePickerTestLayoutRect(), count: nodeRows.count)

        var customRow = NvTimePickerTables.TimePicker.defaults
        customRow[Int(NvTimePickerTables.TimePicker.value.word)] = UInt32(bitPattern: 52_245)
        customRow[Int(NvTimePickerTables.TimePicker.min.word)] = UInt32(bitPattern: 32_400)
        customRow[Int(NvTimePickerTables.TimePicker.max.word)] = UInt32(bitPattern: 61_200)
        customRow[Int(NvTimePickerTables.TimePicker.stepSeconds.word)] = 15
        customRow[Int(NvTimePickerTables.TimePicker.use24h.word)] |= (1 << NvTimePickerTables.TimePicker.use24h.shift)
        customRow[Int(NvTimePickerTables.TimePicker.disabled.word)] |= (1 << NvTimePickerTables.TimePicker.disabled.shift)
        customRow[Int(NvTimePickerTables.TimePicker.placeholder.word)] = 0
        customRow[Int(NvTimePickerTables.TimePicker.placeholder.word) + 1] = 9
        customRow[Int(NvTimePickerTables.TimePicker.label.word)] = 9
        customRow[Int(NvTimePickerTables.TimePicker.label.word) + 1] = 5
        customRow[Int(NvTimePickerTables.TimePicker.tint.word)] = 1
        customRow[Int(NvTimePickerTables.TimePicker.tint.valWord)] = tint.packed

        var tableWords: [UInt32] = []
        tableWords.append(contentsOf: NvTimePickerTables.TimePicker.defaults)
        tableWords.append(contentsOf: customRow)

        let owners = (1...2).map { NodeId(index: UInt32($0), generation: 0).raw }
        let dir: [UInt32] = [0]
        var pages = [UInt32](repeating: 0, count: Int(nvRowIndexPageLen))
        for i in 1...2 { pages[i] = UInt32(i) }
        let facts = SceneFactsTable<TimePickerTestSceneFact>(nodeCapacity: nodeRows.count) {
            TimePickerTestSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }

        try nodeRows.withUnsafeBufferPointer { rp in
            try rects.withUnsafeBufferPointer { rcp in
                try textBytes.withUnsafeBufferPointer { txp in
                    try tableWords.withUnsafeBufferPointer { twp in
                        try owners.withUnsafeBufferPointer { op in
                            try dir.withUnsafeBufferPointer { dp in
                                try pages.withUnsafeBufferPointer { pp in
                                    var tv = TimePickerTestTableView(
                                        key_lo: NvTimePickerTables.TimePicker.key.lo,
                                        key_hi: NvTimePickerTables.TimePicker.key.hi,
                                        slot: slot,
                                        words: UInt32(NvTimePickerTables.TimePicker.words),
                                        row_count: 2,
                                        row_index_dir_len: UInt32(dir.count),
                                        row_index_page_count: 1,
                                        rows: twp.baseAddress,
                                        owners: op.baseAddress,
                                        row_index_dir: dp.baseAddress,
                                        row_index_pages: pp.baseAddress
                                    )
                                    try withUnsafePointer(to: &tv) { tvp in
                                        let view = TimePickerTestSceneView(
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
                                        let defModel = try XCTUnwrap(NvTimePickerModel.decode(reader: reader, node: 1))
                                        XCTAssertEqual(defModel.value, -1)
                                        XCTAssertEqual(defModel.stepSeconds, 60)
                                        XCTAssertTrue(defModel.isShowingPlaceholder)
                                        XCTAssertFalse(defModel.disabled)

                                        let model = try XCTUnwrap(NvTimePickerModel.decode(reader: reader, node: 2))
                                        XCTAssertEqual(model.value, 52_245)
                                        XCTAssertEqual(model.min, 32_400)
                                        XCTAssertEqual(model.max, 61_200)
                                        XCTAssertEqual(model.stepSeconds, 15)
                                        XCTAssertTrue(model.use24h)
                                        XCTAssertTrue(model.showsSeconds)
                                        XCTAssertEqual(model.displayText, "14:30:45")
                                        XCTAssertEqual(model.placeholder, "Pick time")
                                        XCTAssertEqual(model.label, "Alarm")
                                        XCTAssertTrue(model.disabled)
                                        XCTAssertEqual(model.tint, tint)
                                        XCTAssertNil(NvTimePickerModel.decode(reader: reader, node: 3))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        XCTAssertEqual(NvTimePickerModel.defaultWidthPx, 156)
        XCTAssertEqual(NvTimePickerModel.defaultHeightPx, 36)
        XCTAssertEqual(NvTimePickerModel.minWidthPx, 100)
        XCTAssertEqual(NvTimePickerModel.disabledAlpha, 0.5, accuracy: 1e-6)
        XCTAssertNotEqual(NvTimePickerModel.defaultSurfaceColor(dark: false), NvTimePickerModel.defaultSurfaceColor(dark: true))
    }

    #if canImport(SwiftUI)
    @MainActor
    func testDisplayViewClampsAndBlocksDisabled() {
        final class Box: @unchecked Sendable { var values: [Int32] = [] }
        let emitted = Box()
        let model = NvTimePickerModel(value: 36_000, min: 32_400, max: 61_200, use24h: true)
        let view = NvTimePickerDisplayView(model: model, onChange: { emitted.values.append($0) })
        view.dispatchTimeChange(80_000)
        view.dispatchTimeChange(36_000) // unchanged -> suppressed
        XCTAssertEqual(emitted.values, [61_200])

        // Selecting 00:00 (0) from TIME_NONE (-1) must still dispatch.
        let unsetView = NvTimePickerDisplayView(
            model: NvTimePickerModel(value: -1),
            onChange: { emitted.values.append($0) }
        )
        unsetView.dispatchTimeChange(0)
        XCTAssertEqual(emitted.values, [61_200, 0])

        let disView = NvTimePickerDisplayView(
            model: NvTimePickerModel(value: 36_000, disabled: true),
            onChange: { emitted.values.append($0) }
        )
        disView.dispatchTimeChange(40_000)
        XCTAssertEqual(emitted.values, [61_200, 0])
    }
    #endif
}
