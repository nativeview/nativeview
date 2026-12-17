import Foundation
import NativeViewHost
import XCTest
@testable import NativeViewCheckboxApple
#if canImport(SwiftUI)
import SwiftUI
#endif

private struct CheckboxTestNodeRow: NodeRowABI {
    var table_set: (UInt32, UInt32, UInt32, UInt32) = (0, 0, 0, 0)
    var parent: UInt32 = 0; var child_off: UInt32 = 0; var child_len: UInt32 = 0
    var generation: UInt8 = 0; var primary_slot: UInt8 = primarySlotNone; var effects: UInt8 = 0; var flags: UInt8 = 0
}
private struct CheckboxTestLayoutRect: LayoutRectABI { var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0 }
private struct CheckboxTestScrollOffset: ScrollOffsetABI { var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0 }
private struct CheckboxTestTextRun: TextRunABI {
    var text_off: UInt32 = 0; var text_len: UInt32 = 0; var node_id: UInt32 = 0
    var color: UInt32 = 0; var background: UInt32 = 0; var font_size: Float = 0
    var letter_spacing: Float = 0; var line_height: Float = 0; var font_family_off: UInt32 = 0
    var font_family_len: UInt32 = 0; var font_weight: UInt16 = 400; var line_height_unit: UInt8 = 0
    var font_style: UInt8 = 0; var text_decoration: UInt8 = 0; var run_flags: UInt8 = 0
    var font_variations: UInt32 = 0; var font_var_off: UInt16 = 0; var font_var_len: UInt16 = 0
    var font_features: UInt32 = 0; var font_feat_off: UInt16 = 0; var font_feat_len: UInt16 = 0; var baseline_shift: Float = 0
}
private struct CheckboxTestParagraphSpan: ParagraphSpanABI {
    var owner_node_id: UInt32 = 0; var text_off: UInt32 = 0; var text_len: UInt32 = 0
    var run_off: UInt32 = 0; var run_len: UInt32 = 0; var max_lines: UInt32 = 0
    var text_align: UInt8 = 0; var white_space: UInt8 = 0; var word_break: UInt8 = 0
    var overflow_wrap: UInt8 = 0; var base_direction: UInt8 = 0; var flags: UInt8 = 0
}
private struct CheckboxTestOverlayItem: OverlayItemABI {
    var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0
    var flags: UInt16 = 0; var layer: UInt8 = 0; var _pad: UInt8 = 0
    var backdrop_color: UInt32 = 0; var anchor_node_id: UInt32 = 0
}
private struct CheckboxTestSceneFact: SceneFactABI {
    var fact_id: UInt64; var stride: UInt32; var count: UInt32; var data: UnsafePointer<UInt8>!
}
private struct CheckboxTestTableView: TableViewABI {
    var key_lo: UInt32; var key_hi: UInt32; var slot: UInt32; var words: UInt32
    var row_count: UInt32; var dirty_count: UInt32 = 0; var detached_count: UInt32 = 0
    var row_index_dir_len: UInt32; var row_index_page_count: UInt32
    var rows: UnsafePointer<UInt32>!; var owners: UnsafePointer<UInt32>!
    var dirty_owners: UnsafePointer<UInt32>! = nil; var detached_owners: UnsafePointer<UInt32>! = nil
    var row_index_dir: UnsafePointer<UInt32>!; var row_index_pages: UnsafePointer<UInt32>!
}
private struct CheckboxTestSceneView: SceneViewABI {
    typealias Row = CheckboxTestNodeRow; typealias Rect = CheckboxTestLayoutRect; typealias Table = CheckboxTestTableView
    typealias Scroll = CheckboxTestScrollOffset; typealias ParagraphSpan = CheckboxTestParagraphSpan
    typealias TextRun = CheckboxTestTextRun
    typealias OverlayItem = CheckboxTestOverlayItem; typealias Fact = CheckboxTestSceneFact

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

final class NativeViewCheckboxAppleTests: XCTestCase {
    func testDecodeCheckboxTriStateAndPolicyConstants() throws {
        let schema = Key64(0xC4EC_B001)
        let textBytes = Array("Accept termsSelect all".utf8)
        let tint = Rgba(r: 16, g: 185, b: 129, a: 255)
        let slot: UInt32 = 7

        var nodeRows = [CheckboxTestNodeRow](repeating: CheckboxTestNodeRow(), count: 5)
        for i in 1...4 {
            nodeRows[i].flags = nodeRowFlagLive
            if i <= 3 { nodeRows[i].table_set.0 = UInt32(1) << slot }
        }
        let rects = [CheckboxTestLayoutRect](repeating: CheckboxTestLayoutRect(), count: nodeRows.count)

        func encodeRow(state: NvCheckboxState, disabled: Bool, label: (UInt32, UInt32), tint: Rgba?) -> [UInt32] {
            var row = NvCheckboxTables.Checkbox.defaults
            row[Int(NvCheckboxTables.Checkbox.state.word)] |= state.rawValue << UInt32(NvCheckboxTables.Checkbox.state.shift)
            if disabled {
                row[Int(NvCheckboxTables.Checkbox.disabled.word)] |= UInt32(1) << UInt32(NvCheckboxTables.Checkbox.disabled.shift)
            }
            row[Int(NvCheckboxTables.Checkbox.label.word)] = label.0
            row[Int(NvCheckboxTables.Checkbox.label.word) + 1] = label.1
            if let tint {
                row[Int(NvCheckboxTables.Checkbox.tint.word)] |= UInt32(1) << UInt32(NvCheckboxTables.Checkbox.tint.shift)
                row[Int(NvCheckboxTables.Checkbox.tint.valWord)] = tint.packed
            }
            return row
        }

        var tableWords: [UInt32] = []
        tableWords.append(contentsOf: NvCheckboxTables.Checkbox.defaults)
        tableWords.append(contentsOf: encodeRow(state: .checked, disabled: true, label: (0, 12), tint: tint))
        tableWords.append(contentsOf: encodeRow(state: .indeterminate, disabled: false, label: (12, 10), tint: nil))

        let owners = (1...3).map { NodeId(index: UInt32($0), generation: 0).raw }
        let dir: [UInt32] = [0]
        var pages = [UInt32](repeating: 0, count: Int(nvRowIndexPageLen))
        for i in 1...3 { pages[i] = UInt32(i) }
        let facts = SceneFactsTable<CheckboxTestSceneFact>(nodeCapacity: nodeRows.count) {
            CheckboxTestSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }

        try nodeRows.withUnsafeBufferPointer { rp in
            try rects.withUnsafeBufferPointer { rcp in
                try textBytes.withUnsafeBufferPointer { txp in
                    try tableWords.withUnsafeBufferPointer { twp in
                        try owners.withUnsafeBufferPointer { op in
                            try dir.withUnsafeBufferPointer { dp in
                                try pages.withUnsafeBufferPointer { pp in
                                    var tv = CheckboxTestTableView(
                                        key_lo: NvCheckboxTables.Checkbox.key.lo,
                                        key_hi: NvCheckboxTables.Checkbox.key.hi,
                                        slot: slot,
                                        words: UInt32(NvCheckboxTables.Checkbox.words),
                                        row_count: 3,
                                        row_index_dir_len: UInt32(dir.count),
                                        row_index_page_count: 1,
                                        rows: twp.baseAddress,
                                        owners: op.baseAddress,
                                        row_index_dir: dp.baseAddress,
                                        row_index_pages: pp.baseAddress
                                    )
                                    try withUnsafePointer(to: &tv) { tvp in
                                        let view = CheckboxTestSceneView(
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

                                        let def = try XCTUnwrap(NvCheckboxModel.decode(reader: reader, node: 1))
                                        XCTAssertEqual(def, NvCheckboxModel())
                                        XCTAssertEqual(def.state, .unchecked)
                                        XCTAssertEqual(def.ariaCheckedToken, "false")
                                        XCTAssertTrue(def.toggledTargetValue)

                                        let checked = try XCTUnwrap(NvCheckboxModel.decode(reader: reader, node: 2))
                                        XCTAssertEqual(checked.state, .checked)
                                        XCTAssertTrue(checked.isChecked)
                                        XCTAssertTrue(checked.disabled)
                                        XCTAssertEqual(checked.label, "Accept terms")
                                        XCTAssertEqual(checked.tint, tint)
                                        XCTAssertEqual(checked.ariaCheckedToken, "true")
                                        XCTAssertFalse(checked.toggledTargetValue)
                                        XCTAssertEqual(checked.toggledState, .unchecked)

                                        let mixed = try XCTUnwrap(NvCheckboxModel.decode(reader: reader, node: 3))
                                        XCTAssertEqual(mixed.state, .indeterminate)
                                        XCTAssertTrue(mixed.isIndeterminate)
                                        XCTAssertFalse(mixed.isChecked)
                                        XCTAssertEqual(mixed.label, "Select all")
                                        XCTAssertEqual(mixed.ariaCheckedToken, "mixed")
                                        XCTAssertTrue(mixed.toggledTargetValue)
                                        XCTAssertEqual(mixed.toggledState, .checked)

                                        XCTAssertNil(NvCheckboxModel.decode(reader: reader, node: 4))
                                        XCTAssertEqual(NvCheckboxPolicy.checkboxBoxSizePx, 20)
                                        XCTAssertEqual(NvCheckboxModel.defaultAccentColor, Rgba(r: 0x25, g: 0x63, b: 0xEB, a: 0xFF))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    func testRejectsTruncatedCheckboxTableWords() {
        let shortWords = [UInt32](repeating: 0, count: NvCheckboxTables.Checkbox.words - 1)
        shortWords.withUnsafeBufferPointer { swp in
            guard let shortTable = TableReader(
                key: NvCheckboxTables.Checkbox.key,
                slot: 7,
                words: NvCheckboxTables.Checkbox.words - 1,
                rowCount: 1,
                rows: swp
            ) else {
                XCTFail("failed to construct truncated TableReader")
                return
            }
            XCTAssertNil(NvCheckboxModel.decode(table: shortTable, row: 0) { _ in "" })
        }
    }

    func testPolicyGeometryAndDisabledTintSelection() {
        XCTAssertEqual(NvCheckboxModel.defaultBoxSizePx, 20)
        XCTAssertEqual(NvCheckboxModel.cornerRadiusPx, 5)
        XCTAssertEqual(NvCheckboxModel.borderWidthPx, 2)
        XCTAssertEqual(NvCheckboxModel.defaultAccentColor, Rgba(r: 0x25, g: 0x63, b: 0xEB, a: 0xFF))
        XCTAssertEqual(NvCheckboxModel.defaultBorderColor, Rgba(r: 0x94, g: 0xA3, b: 0xB8, a: 0xFF))
        XCTAssertEqual(NvCheckboxModel.defaultCheckColor, Rgba(r: 0xFF, g: 0xFF, b: 0xFF, a: 0xFF))
        XCTAssertEqual(NvCheckboxModel.defaultFillColor, Rgba(r: 0, g: 0, b: 0, a: 0))
        XCTAssertEqual(NvCheckboxModel.defaultDisabledColor, Rgba(r: 0x94, g: 0xA3, b: 0xB8, a: 0x80))

        let customTint = Rgba(r: 16, g: 185, b: 129, a: 255)
        let enabledDefault = NvCheckboxModel(state: .checked, disabled: false)
        let enabledTinted = NvCheckboxModel(state: .checked, disabled: false, tint: customTint)
        let disabledTinted = NvCheckboxModel(state: .checked, disabled: true, tint: customTint)
        XCTAssertEqual(enabledDefault.effectiveFillColor(), NvCheckboxModel.defaultAccentColor)
        XCTAssertEqual(enabledTinted.effectiveFillColor(), customTint)
        XCTAssertEqual(disabledTinted.effectiveFillColor(), NvCheckboxModel.defaultDisabledColor)
        XCTAssertEqual(enabledTinted.effectiveFillColor(disabled: true), NvCheckboxModel.defaultDisabledColor)
        XCTAssertEqual(enabledDefault.effectiveBorderColor(), NvCheckboxModel.defaultBorderColor)
        XCTAssertEqual(disabledTinted.effectiveBorderColor(), NvCheckboxModel.defaultDisabledColor)
    }

    #if canImport(SwiftUI)
    @MainActor
    func testDisplayViewMixedBindingsFireExactlyOnce() {
        final class Counter: @unchecked Sendable { var values: [Bool] = [] }
        let c = Counter()
        let view = NvCheckboxDisplayView(model: NvCheckboxModel(state: .indeterminate, label: "All")) { v in
            c.values.append(v)
        }
        let bindings = view.makeMixedBindings()
        XCTAssertEqual(bindings.count, 2)
        // Simulate AppKit/SwiftUI resolving mixed -> true across all source bindings.
        for b in bindings { b.wrappedValue = true }
        XCTAssertEqual(c.values, [true], "resolving mixed -> true must dispatch exactly once")
        // Simulate resolving mixed -> false across all source bindings.
        c.values.removeAll()
        for b in bindings { b.wrappedValue = false }
        XCTAssertEqual(c.values, [true], "resolving mixed -> false must dispatch exactly once")
    }

    @MainActor
    func testDisplayViewRendersAllTriStates() throws {
        for st in NvCheckboxState.allCases {
            let renderer = ImageRenderer(content: NvCheckboxDisplayView(model: NvCheckboxModel(state: st, label: "Item")))
            renderer.scale = 1
            let img = try XCTUnwrap(renderer.cgImage)
            XCTAssertGreaterThan(img.width, 0)
            XCTAssertGreaterThan(img.height, 0)
        }
    }
    #endif
}
