import Foundation
import NativeViewHost
import XCTest
@testable import NativeViewButtonApple

private struct ButtonTestNodeRow: NodeRowABI {
    var table_set: (UInt32, UInt32, UInt32, UInt32) = (0, 0, 0, 0)
    var parent: UInt32 = 0; var child_off: UInt32 = 0; var child_len: UInt32 = 0
    var generation: UInt8 = 0; var primary_slot: UInt8 = primarySlotNone; var effects: UInt8 = 0; var flags: UInt8 = 0
}
private struct ButtonTestLayoutRect: LayoutRectABI { var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0 }
private struct ButtonTestScrollOffset: ScrollOffsetABI { var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0 }
private struct ButtonTestTextRun: TextRunABI {
    var text_off: UInt32 = 0; var text_len: UInt32 = 0; var node_id: UInt32 = 0
    var color: UInt32 = 0; var background: UInt32 = 0; var font_size: Float = 0
    var letter_spacing: Float = 0; var line_height: Float = 0; var font_family_off: UInt32 = 0
    var font_family_len: UInt32 = 0; var font_weight: UInt16 = 400; var line_height_unit: UInt8 = 0
    var font_style: UInt8 = 0; var text_decoration: UInt8 = 0; var run_flags: UInt8 = 0
    var font_variations: UInt32 = 0; var font_var_off: UInt16 = 0; var font_var_len: UInt16 = 0
    var font_features: UInt32 = 0; var font_feat_off: UInt16 = 0; var font_feat_len: UInt16 = 0; var baseline_shift: Float = 0
}
private struct ButtonTestParagraphSpan: ParagraphSpanABI {
    var owner_node_id: UInt32 = 0; var text_off: UInt32 = 0; var text_len: UInt32 = 0
    var run_off: UInt32 = 0; var run_len: UInt32 = 0; var max_lines: UInt32 = 0
    var text_align: UInt8 = 0; var white_space: UInt8 = 0; var word_break: UInt8 = 0
    var overflow_wrap: UInt8 = 0; var base_direction: UInt8 = 0; var flags: UInt8 = 0
}
private struct ButtonTestOverlayItem: OverlayItemABI {
    var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0
    var flags: UInt16 = 0; var layer: UInt8 = 0; var _pad: UInt8 = 0
    var backdrop_color: UInt32 = 0; var anchor_node_id: UInt32 = 0
}
private struct ButtonTestSceneFact: SceneFactABI {
    var fact_id: UInt64; var stride: UInt32; var count: UInt32; var data: UnsafePointer<UInt8>!
}
private struct ButtonTestTableView: TableViewABI {
    var key_lo: UInt32; var key_hi: UInt32; var slot: UInt32; var words: UInt32
    var row_count: UInt32; var dirty_count: UInt32 = 0; var detached_count: UInt32 = 0
    var row_index_dir_len: UInt32; var row_index_page_count: UInt32
    var rows: UnsafePointer<UInt32>!; var owners: UnsafePointer<UInt32>!
    var dirty_owners: UnsafePointer<UInt32>! = nil; var detached_owners: UnsafePointer<UInt32>! = nil
    var row_index_dir: UnsafePointer<UInt32>!; var row_index_pages: UnsafePointer<UInt32>!
}
private struct ButtonTestSceneView: SceneViewABI {
    typealias Row = ButtonTestNodeRow; typealias Rect = ButtonTestLayoutRect; typealias Table = ButtonTestTableView
    typealias Scroll = ButtonTestScrollOffset; typealias ParagraphSpan = ButtonTestParagraphSpan
    typealias TextRun = ButtonTestTextRun
    typealias OverlayItem = ButtonTestOverlayItem; typealias Fact = ButtonTestSceneFact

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

final class NativeViewButtonAppleTests: XCTestCase {
    func testGeneratedTablesValueSetsAndPolicyMetrics() {
        XCTAssertEqual(NvButtonTables.all.count, 2)
        XCTAssertEqual(NvButtonTables.all[0].name, "nv.button")
        XCTAssertEqual(NvButtonTables.all[1].name, "nv.pressable")
        XCTAssertEqual(NvButtonTables.Button.words, 8)
        XCTAssertEqual(NvButtonTables.Pressable.words, 2)
        XCTAssertEqual(NvButtonVariant.allCases.count, 5)
        XCTAssertEqual(NvButtonSize.allCases.count, 3)
        XCTAssertEqual(NvButtonRole.allCases.count, 3)

        let sm = NvButtonMetrics.forSize(.sm)
        let md = NvButtonMetrics.forSize(.md)
        let lg = NvButtonMetrics.forSize(.lg)
        XCTAssertEqual(sm.heightPx, Double(NvButtonPolicy.buttonHeightPx[0]))
        XCTAssertEqual(md.heightPx, Double(NvButtonPolicy.buttonHeightPx[1]))
        XCTAssertEqual(lg.heightPx, Double(NvButtonPolicy.buttonHeightPx[2]))
        XCTAssertLessThan(sm.heightPx, md.heightPx)
        XCTAssertLessThan(md.heightPx, lg.heightPx)
        XCTAssertEqual(md.cornerRadiusPx, Double(NvButtonPolicy.buttonRadiusPx))
        XCTAssertEqual(md.borderWidthPx, Double(NvButtonPolicy.buttonBorderPx))

        let primary = NvButtonPalette.forVariant(.primary)
        let ghost = NvButtonPalette.forVariant(.ghost)
        let outline = NvButtonPalette.forVariant(.outline)
        let destructive = NvButtonPalette.forVariant(.destructive)
        XCTAssertGreaterThan(primary.fill.a, 0)
        XCTAssertEqual(ghost.fill.a, 0)
        XCTAssertEqual(outline.fill.a, 0)
        XCTAssertGreaterThan(outline.border.a, 0)
        XCTAssertGreaterThan(destructive.fill.r, destructive.fill.b)

        let secondaryDark = NvButtonPalette.forVariant(.secondary, dark: true)
        XCTAssertEqual(secondaryDark.fill.packed, UInt32(truncatingIfNeeded: NvButtonPolicy.buttonVariantFillDarkRgba[1]))
        XCTAssertNotEqual(secondaryDark.fill, NvButtonPalette.forVariant(.secondary).fill)
        XCTAssertEqual(NvButtonPalette.forVariant(.ghost, dark: true).foreground.packed,
                       UInt32(truncatingIfNeeded: NvButtonPolicy.buttonVariantFgDarkRgba[2]))
        XCTAssertEqual(NvButtonPalette.forVariant(.outline, dark: true).border.packed,
                       UInt32(truncatingIfNeeded: NvButtonPolicy.buttonVariantBorderDarkRgba[4]))
        XCTAssertEqual(NvButtonPalette.forVariant(.primary, dark: true), NvButtonPalette.forVariant(.primary))
    }

    func testDecodeButtonAndPressableRows() throws {
        let schema = Key64(0x7066_1E02)
        let textBytes = Array("SaveDelete".utf8)
        let tint = Rgba(r: 220, g: 38, b: 38, a: 255)
        let btnSlot: UInt32 = 8
        let pressSlot: UInt32 = 9

        var nodeRows = [ButtonTestNodeRow](repeating: ButtonTestNodeRow(), count: 6)
        for i in 1...5 { nodeRows[i].flags = nodeRowFlagLive }
        nodeRows[1].table_set.0 = UInt32(1) << btnSlot
        nodeRows[2].table_set.0 = UInt32(1) << btnSlot
        nodeRows[3].table_set.0 = UInt32(1) << pressSlot
        nodeRows[4].table_set.0 = UInt32(1) << pressSlot
        let rects = [ButtonTestLayoutRect](repeating: ButtonTestLayoutRect(), count: nodeRows.count)

        var btnWords: [UInt32] = []
        btnWords.append(contentsOf: NvButtonTables.Button.defaults)
        // Row 1: label="Delete" (off=4, len=6), variant=.destructive(3) | tintPresent(1<<3), size=.lg(2),
        // role=.submit(1), disabled=1, loading=1, tint=tint.packed
        btnWords.append(contentsOf: [
            4, 6,
            NvButtonVariant.destructive.rawValue | (1 << 3),
            NvButtonSize.lg.rawValue,
            NvButtonRole.submit.rawValue,
            1, 1,
            tint.packed,
        ])
        let btnOwners = [1, 2].map { NodeId(index: UInt32($0), generation: 0).raw }
        let dir: [UInt32] = [0]
        var btnPages = [UInt32](repeating: 0, count: Int(nvRowIndexPageLen))
        btnPages[1] = 1
        btnPages[2] = 2

        var pressWords: [UInt32] = []
        pressWords.append(contentsOf: NvButtonTables.Pressable.defaults)
        pressWords.append(contentsOf: [NvButtonRole.reset.rawValue, 1 | (1 << 1)])
        let pressOwners = [3, 4].map { NodeId(index: UInt32($0), generation: 0).raw }
        var pressPages = [UInt32](repeating: 0, count: Int(nvRowIndexPageLen))
        pressPages[3] = 1
        pressPages[4] = 2

        let facts = SceneFactsTable<ButtonTestSceneFact>(nodeCapacity: nodeRows.count) {
            ButtonTestSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }

        try nodeRows.withUnsafeBufferPointer { rp in
            try rects.withUnsafeBufferPointer { rcp in
                try textBytes.withUnsafeBufferPointer { txp in
                    try btnWords.withUnsafeBufferPointer { bwp in
                        try btnOwners.withUnsafeBufferPointer { bop in
                            try dir.withUnsafeBufferPointer { dp in
                                try btnPages.withUnsafeBufferPointer { bpp in
                                    try pressWords.withUnsafeBufferPointer { pwp in
                                        try pressOwners.withUnsafeBufferPointer { pop in
                                            try pressPages.withUnsafeBufferPointer { ppp in
                                                let tables = [
                                                    ButtonTestTableView(
                                                        key_lo: NvButtonTables.Button.key.lo,
                                                        key_hi: NvButtonTables.Button.key.hi,
                                                        slot: btnSlot,
                                                        words: UInt32(NvButtonTables.Button.words),
                                                        row_count: 2,
                                                        row_index_dir_len: UInt32(dir.count),
                                                        row_index_page_count: 1,
                                                        rows: bwp.baseAddress,
                                                        owners: bop.baseAddress,
                                                        row_index_dir: dp.baseAddress,
                                                        row_index_pages: bpp.baseAddress
                                                    ),
                                                    ButtonTestTableView(
                                                        key_lo: NvButtonTables.Pressable.key.lo,
                                                        key_hi: NvButtonTables.Pressable.key.hi,
                                                        slot: pressSlot,
                                                        words: UInt32(NvButtonTables.Pressable.words),
                                                        row_count: 2,
                                                        row_index_dir_len: UInt32(dir.count),
                                                        row_index_page_count: 1,
                                                        rows: pwp.baseAddress,
                                                        owners: pop.baseAddress,
                                                        row_index_dir: dp.baseAddress,
                                                        row_index_pages: ppp.baseAddress
                                                    ),
                                                ]
                                                try tables.withUnsafeBufferPointer { tvp in
                                                    let view = ButtonTestSceneView(
                                                        schema_hash: schema.value,
                                                        node_capacity: UInt32(nodeRows.count),
                                                        text_slab_len: UInt32(textBytes.count),
                                                        table_count: UInt32(tables.count),
                                                        rows: rp.baseAddress,
                                                        rects: rcp.baseAddress,
                                                        text_slab: txp.baseAddress,
                                                        tables: tvp.baseAddress,
                                                        facts: UnsafePointer(facts.entries.baseAddress),
                                                        fact_count: facts.count
                                                    )
                                                    let reader = try SceneReader.open(view, expectedSchema: schema)

                                                    let defBtn = try XCTUnwrap(NvButtonModel.decode(reader: reader, node: 1))
                                                    XCTAssertEqual(defBtn, NvButtonModel())
                                                    XCTAssertFalse(defBtn.isEffectivelyDisabled)

                                                    let fullBtn = try XCTUnwrap(NvButtonModel.decode(reader: reader, node: 2))
                                                    XCTAssertEqual(fullBtn.label, "Delete")
                                                    XCTAssertEqual(fullBtn.variant, .destructive)
                                                    XCTAssertEqual(fullBtn.size, .lg)
                                                    XCTAssertEqual(fullBtn.role, .submit)
                                                    XCTAssertTrue(fullBtn.disabled)
                                                    XCTAssertTrue(fullBtn.loading)
                                                    XCTAssertEqual(fullBtn.tint, tint)
                                                    XCTAssertTrue(fullBtn.isEffectivelyDisabled)

                                                    let defPress = try XCTUnwrap(NvPressableModel.decode(reader: reader, node: 3))
                                                    XCTAssertEqual(defPress, NvPressableModel())
                                                    XCTAssertFalse(defPress.isEffectivelyDisabled)

                                                    let fullPress = try XCTUnwrap(NvPressableModel.decode(reader: reader, node: 4))
                                                    XCTAssertEqual(fullPress.role, .reset)
                                                    XCTAssertTrue(fullPress.disabled)
                                                    XCTAssertTrue(fullPress.loading)
                                                    XCTAssertTrue(fullPress.isEffectivelyDisabled)

                                                    XCTAssertNil(NvButtonModel.decode(reader: reader, node: 5))
                                                    XCTAssertNil(NvPressableModel.decode(reader: reader, node: 5))
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    func testRejectsTruncatedTables() {
        let shortBtn = [UInt32](repeating: 0, count: NvButtonTables.Button.words - 1)
        shortBtn.withUnsafeBufferPointer { ptr in
            let table = TableReader(
                key: NvButtonTables.Button.key, slot: 8, words: NvButtonTables.Button.words - 1, rowCount: 1, rows: ptr
            )
            XCTAssertNil(table.flatMap { NvButtonModel.decode(table: $0, row: 0) { _ in "" } })
        }

        let shortPress = [UInt32](repeating: 0, count: NvButtonTables.Pressable.words - 1)
        shortPress.withUnsafeBufferPointer { ptr in
            let table = TableReader(
                key: NvButtonTables.Pressable.key, slot: 9, words: NvButtonTables.Pressable.words - 1, rowCount: 1, rows: ptr
            )
            XCTAssertNil(table.flatMap { NvPressableModel.decode(table: $0, row: 0) })
        }
    }
}
