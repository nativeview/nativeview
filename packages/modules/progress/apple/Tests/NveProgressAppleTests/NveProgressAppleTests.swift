import Foundation
import NveHost
import XCTest
@testable import NveProgressApple
#if canImport(SwiftUI)
import SwiftUI
#endif

private struct ProgressTestNodeRow: NodeRowABI {
    var table_set: (UInt32, UInt32, UInt32, UInt32) = (0, 0, 0, 0)
    var parent: UInt32 = 0; var child_off: UInt32 = 0; var child_len: UInt32 = 0
    var generation: UInt8 = 0; var primary_slot: UInt8 = primarySlotNone; var effects: UInt8 = 0; var flags: UInt8 = 0
}
private struct ProgressTestLayoutRect: LayoutRectABI { var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0 }
private struct ProgressTestScrollOffset: ScrollOffsetABI { var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0 }
private struct ProgressTestTextRun: TextRunABI {
    var text_off: UInt32 = 0; var text_len: UInt32 = 0; var node_id: UInt32 = 0
    var color: UInt32 = 0; var background: UInt32 = 0; var font_size: Float = 0
    var letter_spacing: Float = 0; var line_height: Float = 0; var font_family_off: UInt32 = 0
    var font_family_len: UInt32 = 0; var font_weight: UInt16 = 400; var line_height_unit: UInt8 = 0
    var font_style: UInt8 = 0; var text_decoration: UInt8 = 0; var vertical_align: UInt8 = 0; var run_flags: UInt8 = 0
}
private struct ProgressTestParagraphSpan: ParagraphSpanABI {
    var owner_node_id: UInt32 = 0; var text_off: UInt32 = 0; var text_len: UInt32 = 0
    var run_off: UInt32 = 0; var run_len: UInt32 = 0; var max_lines: UInt32 = 0
    var text_align: UInt8 = 0; var white_space: UInt8 = 0; var word_break: UInt8 = 0
    var overflow_wrap: UInt8 = 0; var base_direction: UInt8 = 0; var flags: UInt8 = 0
}
private struct ProgressTestTableCommand: TableCommandABI {
    var table_key_lo: UInt32 = 0; var table_key_hi: UInt32 = 0; var node: UInt32 = 0
    var op: UInt32 = 0; var payload_off: UInt32 = 0; var payload_len: UInt32 = 0
}
private struct ProgressTestOverlayItem: OverlayItemABI {
    var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0
    var flags: UInt16 = 0; var layer: UInt8 = 0; var _pad: UInt8 = 0
    var backdrop_color: UInt32 = 0; var anchor_node_id: UInt32 = 0
}
private struct ProgressTestSceneFact: SceneFactABI {
    var fact_id: UInt64; var stride: UInt32; var count: UInt32; var data: UnsafePointer<UInt8>!
}
private struct ProgressTestTableView: TableViewABI {
    var key_lo: UInt32; var key_hi: UInt32; var slot: UInt32; var words: UInt32
    var row_count: UInt32; var dirty_count: UInt32 = 0; var detached_count: UInt32 = 0
    var row_index_dir_len: UInt32; var row_index_page_count: UInt32
    var rows: UnsafePointer<UInt32>!; var owners: UnsafePointer<UInt32>!
    var dirty_owners: UnsafePointer<UInt32>! = nil; var detached_owners: UnsafePointer<UInt32>! = nil
    var row_index_dir: UnsafePointer<UInt32>!; var row_index_pages: UnsafePointer<UInt32>!
}
private struct ProgressTestSceneView: SceneViewABI {
    typealias Row = ProgressTestNodeRow; typealias Rect = ProgressTestLayoutRect; typealias Table = ProgressTestTableView
    typealias Scroll = ProgressTestScrollOffset; typealias ParagraphSpan = ProgressTestParagraphSpan
    typealias TextRun = ProgressTestTextRun; typealias TableCommand = ProgressTestTableCommand
    typealias OverlayItem = ProgressTestOverlayItem; typealias Fact = ProgressTestSceneFact

    var schema_hash: UInt64; var frame_id: UInt64 = 1; var node_capacity: UInt32
    var dirty_count: UInt32 = 0; var removed_count: UInt32 = 0; var text_slab_len: UInt32 = 0
    var children_slab_len: UInt32 = 0; var table_count: UInt32; var scroll_count: UInt32 = 0
    var scene_epoch: UInt32 = 1; var dirty_resource_count: UInt32 = 0; var moved_count: UInt32 = 0
    var paragraph_count: UInt32 = 0; var paragraph_run_count: UInt32 = 0; var paragraph_text_len: UInt32 = 0
    var command_count: UInt32 = 0; var command_bytes_len: UInt32 = 0; var overlay_count: UInt32 = 0
    var rows: UnsafePointer<Row>!; var rects: UnsafePointer<Rect>!
    var text_slab: UnsafePointer<UInt8>! = nil; var children_slab: UnsafePointer<UInt32>! = nil
    var dirty_indices: UnsafePointer<UInt32>! = nil; var removed_ids: UnsafePointer<UInt32>! = nil
    var tables: UnsafePointer<Table>!; var scroll_offsets: UnsafePointer<Scroll>! = nil
    var dirty_resources: UnsafePointer<UInt32>! = nil; var moved_indices: UnsafePointer<UInt32>! = nil
    var node_to_paragraph: UnsafePointer<UInt32>! = nil; var paragraphs: UnsafePointer<ParagraphSpan>! = nil
    var paragraph_runs: UnsafePointer<TextRun>! = nil; var paragraph_text: UnsafePointer<UInt8>! = nil
    var commands: UnsafePointer<TableCommand>! = nil; var command_bytes: UnsafePointer<UInt8>! = nil
    var overlays: UnsafePointer<OverlayItem>! = nil; var facts: UnsafePointer<Fact>!; var fact_count: UInt32
}

final class NveProgressAppleTests: XCTestCase {
    func testFractionMatchesRustDeterminateIndeterminateTimerAndDegenerateCases() throws {
        // Indeterminate wins regardless of countsDown or timer interval.
        XCTAssertNil(NveProgressModel(value: 50, total: 100, indeterminate: true, countsDown: false, timerStartEpochS: 100, timerEndEpochS: 200).fraction(at: 150))
        XCTAssertNil(NveProgressModel(value: 50, total: 100, indeterminate: true, countsDown: true, timerStartEpochS: 100, timerEndEpochS: 200).fraction(at: 150))

        // Determinate clamping & degenerate guards.
        XCTAssertEqual(NveProgressModel(value: 25, total: 100).fraction(at: 0), 0.25)
        XCTAssertEqual(NveProgressModel(value: -5, total: 100).fraction(at: 0), 0.0)
        XCTAssertEqual(NveProgressModel(value: 250, total: 100).fraction(at: 0), 1.0)
        XCTAssertEqual(NveProgressModel(value: .nan, total: 100).fraction(at: 0), 0.0)
        XCTAssertEqual(NveProgressModel(value: 10, total: 0).fraction(at: 0), 0.0)
        XCTAssertEqual(NveProgressModel(value: 10, total: -4).fraction(at: 0), 0.0)
        XCTAssertEqual(NveProgressModel(value: 10, total: .infinity).fraction(at: 0), 0.0)
        XCTAssertEqual(NveProgressModel(value: 10, total: -.infinity).fraction(at: 0), 0.0)

        // Degenerate bounds still yield 0.0 even when countsDown == true.
        XCTAssertEqual(NveProgressModel(value: 10, total: 0, countsDown: true).fraction(at: 0), 0.0)
        XCTAssertEqual(NveProgressModel(value: 10, total: -4, countsDown: true).fraction(at: 0), 0.0)
        XCTAssertEqual(NveProgressModel(value: .nan, total: 100, countsDown: true).fraction(at: 0), 0.0)

        // -0.0 normalizes strictly to +0.0.
        let nz = try XCTUnwrap(NveProgressModel(value: -0.0, total: 100).fraction(at: 0))
        XCTAssertEqual(nz, 0.0)
        XCTAssertEqual(nz.sign, .plus)

        // countsDown inverts determinate values.
        XCTAssertEqual(NveProgressModel(value: 25, total: 100, countsDown: true).fraction(at: 0), 0.75)
        XCTAssertEqual(NveProgressModel(value: 0, total: 100, countsDown: true).fraction(at: 0), 1.0)
        XCTAssertEqual(NveProgressModel(value: 100, total: 100, countsDown: true).fraction(at: 0), 0.0)

        // Timer interval clamping before, during, and after.
        let up = NveProgressModel(timerStartEpochS: 1000, timerEndEpochS: 1100)
        XCTAssertEqual(up.fraction(at: 900), 0.0)
        XCTAssertEqual(up.fraction(at: 1025), 0.25)
        XCTAssertEqual(up.fraction(at: 1200), 1.0)
        XCTAssertNotNil(up.timerInterval)

        let down = NveProgressModel(countsDown: true, timerStartEpochS: 1000, timerEndEpochS: 1100)
        XCTAssertEqual(down.fraction(at: 900), 1.0)
        XCTAssertEqual(down.fraction(at: 1025), 0.75)
        XCTAssertEqual(down.fraction(at: 1200), 0.0)

        // Extreme i64 range never overflows.
        let extreme = try XCTUnwrap(NveProgressModel(timerStartEpochS: .min, timerEndEpochS: .max).fraction(at: 0))
        XCTAssertEqual(extreme, 0.5, accuracy: 1e-6)

        // Degenerate and out-of-ICU-range timer intervals return nil timerInterval.
        XCTAssertNil(NveProgressModel(timerStartEpochS: 1000, timerEndEpochS: 1000).timerInterval)
        XCTAssertNil(NveProgressModel(timerStartEpochS: 1100, timerEndEpochS: 1000).timerInterval)
        XCTAssertNil(NveProgressModel(timerStartEpochS: Int64.max - 1, timerEndEpochS: .max).timerInterval)
        XCTAssertNil(NveProgressModel(timerStartEpochS: .min, timerEndEpochS: .max).timerInterval)
        XCTAssertNil(NveProgressModel(timerStartEpochS: NveProgressModel.minRepresentableEpochS - 1, timerEndEpochS: 100).timerInterval)
        XCTAssertNil(NveProgressModel(timerStartEpochS: 100, timerEndEpochS: NveProgressModel.maxRepresentableEpochS + 1).timerInterval)
        XCTAssertNotNil(NveProgressModel(
            timerStartEpochS: NveProgressModel.minRepresentableEpochS,
            timerEndEpochS: NveProgressModel.maxRepresentableEpochS
        ).timerInterval)

        // Safe determinate values always satisfy total > 0, 0 <= value <= total, and no -0.0.
        let degPair = NveProgressModel(value: .nan, total: -10).safeDeterminateValues
        XCTAssertEqual(degPair.value, 0.0)
        XCTAssertEqual(degPair.value.sign, .plus)
        XCTAssertEqual(degPair.total, 1.0)

        let negValue = NveProgressModel(value: -15, total: 100).safeDeterminateValues
        XCTAssertEqual(negValue.value, 0.0)
        XCTAssertEqual(negValue.value.sign, .plus)
        XCTAssertEqual(negValue.total, 100.0)

        let overTotal = NveProgressModel(value: 250, total: 100).safeDeterminateValues
        XCTAssertEqual(overTotal.value, 100.0)
        XCTAssertEqual(overTotal.total, 100.0)

        let negZeroDet = NveProgressModel(value: -0.0, total: 100).safeDeterminateValues
        XCTAssertEqual(negZeroDet.value, 0.0)
        XCTAssertEqual(negZeroDet.value.sign, .plus)
        XCTAssertEqual(negZeroDet.total, 100.0)

        let cdMid = NveProgressModel(value: 25, total: 100, countsDown: true).safeDeterminateValues
        XCTAssertEqual(cdMid.value, 0.75, accuracy: 1e-9)
        XCTAssertEqual(cdMid.total, 1.0)

        let cdNeg = NveProgressModel(value: -10, total: 100, countsDown: true).safeDeterminateValues
        XCTAssertEqual(cdNeg.value, 1.0)
        XCTAssertEqual(cdNeg.total, 1.0)

        let cdOver = NveProgressModel(value: 150, total: 100, countsDown: true).safeDeterminateValues
        XCTAssertEqual(cdOver.value, 0.0)
        XCTAssertEqual(cdOver.value.sign, .plus)
        XCTAssertEqual(cdOver.total, 1.0)
    }

    func testDecodeFromSparseProgressTableInSceneReader() throws {
        let schema = Key64(0x9806_0001)
        let tint = Rgba(r: 0, g: 122, b: 255, a: 255)
        let slot: UInt32 = 4

        var nodeRows = [ProgressTestNodeRow](repeating: ProgressTestNodeRow(), count: 6)
        for i in 1...5 {
            nodeRows[i].flags = nodeRowFlagLive
            if i <= 4 { nodeRows[i].table_set.0 = UInt32(1) << slot }
        }
        let rects = [ProgressTestLayoutRect](repeating: ProgressTestLayoutRect(), count: nodeRows.count)

        func encodeRow(
            value: Float, total: Float, indeterminate: Bool, countsDown: Bool,
            start: Int64, end: Int64, tint: Rgba?
        ) -> [UInt32] {
            let flags: UInt32 = (indeterminate ? 1 : 0) | (countsDown ? 2 : 0) | (tint != nil ? 4 : 0)
            let s = UInt64(bitPattern: start)
            let e = UInt64(bitPattern: end)
            return [
                value.bitPattern, total.bitPattern, flags,
                UInt32(truncatingIfNeeded: s), UInt32(truncatingIfNeeded: s >> 32),
                UInt32(truncatingIfNeeded: e), UInt32(truncatingIfNeeded: e >> 32),
                tint?.packed ?? 0,
            ]
        }

        var tableWords: [UInt32] = []
        tableWords.append(contentsOf: NveModuleTables.Progress.defaults)
        tableWords.append(contentsOf: encodeRow(value: 0, total: 1, indeterminate: false, countsDown: true, start: 1_700_000_000, end: 1_700_000_600, tint: tint))
        tableWords.append(contentsOf: encodeRow(value: 0, total: 1, indeterminate: true, countsDown: false, start: 0, end: 0, tint: nil))
        tableWords.append(contentsOf: encodeRow(value: -0.0, total: -5, indeterminate: false, countsDown: false, start: 0, end: 0, tint: nil))

        let owners = (1...4).map { NodeId(index: UInt32($0), generation: 0).raw }
        let dir: [UInt32] = [0]
        var pages = [UInt32](repeating: 0, count: Int(nveRowIndexPageLen))
        for i in 1...4 { pages[i] = UInt32(i) }
        let facts = SceneFactsTable<ProgressTestSceneFact>(nodeCapacity: nodeRows.count) {
            ProgressTestSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }

        try nodeRows.withUnsafeBufferPointer { rp in
            try rects.withUnsafeBufferPointer { rcp in
                try tableWords.withUnsafeBufferPointer { twp in
                    try owners.withUnsafeBufferPointer { op in
                        try dir.withUnsafeBufferPointer { dp in
                            try pages.withUnsafeBufferPointer { pp in
                                var tv = ProgressTestTableView(
                                    key_lo: NveModuleTables.Progress.key.lo,
                                    key_hi: NveModuleTables.Progress.key.hi,
                                    slot: slot,
                                    words: UInt32(NveModuleTables.Progress.words),
                                    row_count: 4,
                                    row_index_dir_len: UInt32(dir.count),
                                    row_index_page_count: 1,
                                    rows: twp.baseAddress,
                                    owners: op.baseAddress,
                                    row_index_dir: dp.baseAddress,
                                    row_index_pages: pp.baseAddress
                                )
                                try withUnsafePointer(to: &tv) { tvp in
                                    let view = ProgressTestSceneView(
                                        schema_hash: schema.value,
                                        node_capacity: UInt32(nodeRows.count),
                                        table_count: 1,
                                        rows: rp.baseAddress,
                                        rects: rcp.baseAddress,
                                        tables: tvp,
                                        facts: UnsafePointer(facts.entries.baseAddress),
                                        fact_count: facts.count
                                    )
                                    let reader = try SceneReader.open(view, expectedSchema: schema)

                                    let def = try XCTUnwrap(NveProgressModel.decode(reader: reader, node: 1))
                                    XCTAssertEqual(def, NveProgressModel())
                                    XCTAssertFalse(def.hasTimerInterval)

                                    let timer = try XCTUnwrap(NveProgressModel.decode(reader: reader, node: 2))
                                    XCTAssertTrue(timer.hasTimerInterval)
                                    XCTAssertTrue(timer.countsDown)
                                    XCTAssertEqual(timer.timerStartEpochS, 1_700_000_000)
                                    XCTAssertEqual(timer.timerEndEpochS, 1_700_000_600)
                                    XCTAssertEqual(timer.tint, tint)
                                    XCTAssertEqual(try XCTUnwrap(timer.fraction(at: 1_700_000_150)), 0.75, accuracy: 1e-6)

                                    let ind = try XCTUnwrap(NveProgressModel.decode(reader: reader, node: 3))
                                    XCTAssertTrue(ind.indeterminate)
                                    XCTAssertNil(ind.timerInterval)

                                    let deg = try XCTUnwrap(NveProgressModel.decode(reader: reader, node: 4))
                                    XCTAssertEqual(deg.fraction(at: 0), 0.0)

                                    XCTAssertNil(NveProgressModel.decode(reader: reader, node: 5))
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    func testRejectsTruncatedTableWords() {
        let shortWords = [UInt32](repeating: 0, count: NveModuleTables.Progress.words - 1)
        shortWords.withUnsafeBufferPointer { swp in
            guard let shortTable = TableReader(
                key: NveModuleTables.Progress.key,
                slot: 4,
                words: NveModuleTables.Progress.words - 1,
                rowCount: 1,
                rows: swp
            ) else {
                XCTFail("failed to construct truncated TableReader")
                return
            }
            XCTAssertNil(NveProgressModel.decode(table: shortTable, row: 0))
        }
    }

    #if canImport(SwiftUI)
    @MainActor
    func testImageRendererExtremeTimerBoundsNoCrashAndTimerBarHeightMatchesDeterminate() throws {
        // Extreme Int64 timer bounds must never trap inside SwiftUICore.
        let extremeModel = NveProgressModel(
            value: 0,
            total: 1,
            indeterminate: false,
            countsDown: false,
            timerStartEpochS: .min,
            timerEndEpochS: .max,
            tint: Rgba(r: 0, g: 122, b: 255, a: 255)
        )
        XCTAssertTrue(extremeModel.hasTimerInterval)
        XCTAssertNil(extremeModel.timerInterval)
        let extremeRenderer = ImageRenderer(content: NveProgressView(model: extremeModel).frame(width: 120))
        extremeRenderer.scale = 1
        let extremeImg = try XCTUnwrap(extremeRenderer.cgImage)
        XCTAssertGreaterThan(extremeImg.width, 0)
        XCTAssertGreaterThan(extremeImg.height, 0)

        let extremeDownRenderer = ImageRenderer(
            content: NveProgressView(
                model: NveProgressModel(countsDown: true, timerStartEpochS: .min, timerEndEpochS: .max),
                tintOverride: .green
            ).frame(width: 120)
        )
        extremeDownRenderer.scale = 1
        XCTAssertNotNil(extremeDownRenderer.cgImage)

        // Live timer-interval ProgressView must suppress DefaultDateProgressLabel so its bar height
        // matches determinate ProgressView(value:total:).
        let now = Int64(Date().timeIntervalSince1970)
        let determinateModel = NveProgressModel(value: 0.5, total: 1.0)
        let timerUpModel = NveProgressModel(countsDown: false, timerStartEpochS: now - 60, timerEndEpochS: now + 60)
        let timerDownModel = NveProgressModel(countsDown: true, timerStartEpochS: now - 60, timerEndEpochS: now + 60)

        let detRenderer = ImageRenderer(content: NveProgressView(model: determinateModel).frame(width: 120))
        detRenderer.scale = 1
        let detImg = try XCTUnwrap(detRenderer.cgImage)

        let timerUpRenderer = ImageRenderer(content: NveProgressView(model: timerUpModel).frame(width: 120))
        timerUpRenderer.scale = 1
        let timerUpImg = try XCTUnwrap(timerUpRenderer.cgImage)

        let timerDownRenderer = ImageRenderer(content: NveProgressView(model: timerDownModel).frame(width: 120))
        timerDownRenderer.scale = 1
        let timerDownImg = try XCTUnwrap(timerDownRenderer.cgImage)

        XCTAssertEqual(
            timerUpImg.height,
            detImg.height,
            "timer-interval progress bar must not inflate height with DefaultDateProgressLabel"
        )
        XCTAssertEqual(
            timerDownImg.height,
            detImg.height,
            "countdown timer-interval progress bar must match determinate bar height"
        )

        // Snapshot-evaluated timer-interval progress renders at the exact determinate height.
        let snapRenderer = ImageRenderer(
            content: NveProgressView(model: timerDownModel, snapshotEpochS: now).frame(width: 120)
        )
        snapRenderer.scale = 1
        let snapImg = try XCTUnwrap(snapRenderer.cgImage)
        XCTAssertEqual(snapImg.height, detImg.height)
        XCTAssertEqual(snapImg.width, detImg.width)

        // Indeterminate progress renders cleanly too.
        let indRenderer = ImageRenderer(content: NveProgressView(model: NveProgressModel(indeterminate: true)).frame(width: 120))
        indRenderer.scale = 1
        let indImg = try XCTUnwrap(indRenderer.cgImage)
        XCTAssertGreaterThan(indImg.width, 0)
        XCTAssertGreaterThan(indImg.height, 0)
    }
    #endif
}
