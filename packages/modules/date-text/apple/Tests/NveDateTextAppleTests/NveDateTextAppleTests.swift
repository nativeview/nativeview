import Foundation
import NveHost
import XCTest
@testable import NveDateTextApple
#if canImport(SwiftUI)
import SwiftUI
#endif

private struct DateTextTestNodeRow: NodeRowABI {
    var table_set: (UInt32, UInt32, UInt32, UInt32) = (0, 0, 0, 0)
    var parent: UInt32 = 0; var child_off: UInt32 = 0; var child_len: UInt32 = 0
    var generation: UInt8 = 0; var primary_slot: UInt8 = primarySlotNone; var effects: UInt8 = 0; var flags: UInt8 = 0
}
private struct DateTextTestLayoutRect: LayoutRectABI { var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0 }
private struct DateTextTestScrollOffset: ScrollOffsetABI { var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0 }
private struct DateTextTestTextRun: TextRunABI {
    var text_off: UInt32 = 0; var text_len: UInt32 = 0; var node_id: UInt32 = 0
    var color: UInt32 = 0; var background: UInt32 = 0; var font_size: Float = 0
    var letter_spacing: Float = 0; var line_height: Float = 0; var font_family_off: UInt32 = 0
    var font_family_len: UInt32 = 0; var font_weight: UInt16 = 400; var line_height_unit: UInt8 = 0
    var font_style: UInt8 = 0; var text_decoration: UInt8 = 0; var vertical_align: UInt8 = 0; var run_flags: UInt8 = 0
}
private struct DateTextTestParagraphSpan: ParagraphSpanABI {
    var owner_node_id: UInt32 = 0; var text_off: UInt32 = 0; var text_len: UInt32 = 0
    var run_off: UInt32 = 0; var run_len: UInt32 = 0; var max_lines: UInt32 = 0
    var text_align: UInt8 = 0; var white_space: UInt8 = 0; var word_break: UInt8 = 0
    var overflow_wrap: UInt8 = 0; var base_direction: UInt8 = 0; var flags: UInt8 = 0
}
private struct DateTextTestTableCommand: TableCommandABI {
    var table_key_lo: UInt32 = 0; var table_key_hi: UInt32 = 0; var node: UInt32 = 0
    var op: UInt32 = 0; var payload_off: UInt32 = 0; var payload_len: UInt32 = 0
}
private struct DateTextTestOverlayItem: OverlayItemABI {
    var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0
    var flags: UInt16 = 0; var layer: UInt8 = 0; var _pad: UInt8 = 0
    var backdrop_color: UInt32 = 0; var anchor_node_id: UInt32 = 0
}
private struct DateTextTestSceneFact: SceneFactABI {
    var fact_id: UInt64; var stride: UInt32; var count: UInt32; var data: UnsafePointer<UInt8>!
}
private struct DateTextTestTableView: TableViewABI {
    var key_lo: UInt32; var key_hi: UInt32; var slot: UInt32; var words: UInt32
    var row_count: UInt32; var dirty_count: UInt32 = 0; var detached_count: UInt32 = 0
    var row_index_dir_len: UInt32; var row_index_page_count: UInt32
    var rows: UnsafePointer<UInt32>!; var owners: UnsafePointer<UInt32>!
    var dirty_owners: UnsafePointer<UInt32>! = nil; var detached_owners: UnsafePointer<UInt32>! = nil
    var row_index_dir: UnsafePointer<UInt32>!; var row_index_pages: UnsafePointer<UInt32>!
}
private struct DateTextTestSceneView: SceneViewABI {
    typealias Row = DateTextTestNodeRow; typealias Rect = DateTextTestLayoutRect; typealias Table = DateTextTestTableView
    typealias Scroll = DateTextTestScrollOffset; typealias ParagraphSpan = DateTextTestParagraphSpan
    typealias TextRun = DateTextTestTextRun; typealias TableCommand = DateTextTestTableCommand
    typealias OverlayItem = DateTextTestOverlayItem; typealias Fact = DateTextTestSceneFact

    var schema_hash: UInt64; var frame_id: UInt64 = 1; var node_capacity: UInt32
    var dirty_count: UInt32 = 0; var removed_count: UInt32 = 0; var text_slab_len: UInt32
    var children_slab_len: UInt32 = 0; var table_count: UInt32; var scroll_count: UInt32 = 0
    var scene_epoch: UInt32 = 1; var dirty_resource_count: UInt32 = 0; var moved_count: UInt32 = 0
    var paragraph_count: UInt32 = 0; var paragraph_run_count: UInt32 = 0; var paragraph_text_len: UInt32 = 0
    var command_count: UInt32 = 0; var command_bytes_len: UInt32 = 0; var overlay_count: UInt32 = 0
    var rows: UnsafePointer<Row>!; var rects: UnsafePointer<Rect>!
    var text_slab: UnsafePointer<UInt8>!; var children_slab: UnsafePointer<UInt32>! = nil
    var dirty_indices: UnsafePointer<UInt32>! = nil; var removed_ids: UnsafePointer<UInt32>! = nil
    var tables: UnsafePointer<Table>!; var scroll_offsets: UnsafePointer<Scroll>! = nil
    var dirty_resources: UnsafePointer<UInt32>! = nil; var moved_indices: UnsafePointer<UInt32>! = nil
    var node_to_paragraph: UnsafePointer<UInt32>! = nil; var paragraphs: UnsafePointer<ParagraphSpan>! = nil
    var paragraph_runs: UnsafePointer<TextRun>! = nil; var paragraph_text: UnsafePointer<UInt8>! = nil
    var commands: UnsafePointer<TableCommand>! = nil; var command_bytes: UnsafePointer<UInt8>! = nil
    var overlays: UnsafePointer<OverlayItem>! = nil; var facts: UnsafePointer<Fact>!; var fact_count: UInt32
}

final class NveDateTextAppleTests: XCTestCase {
    func testResolvedPresentationForEveryModeAndEdgeCase() {
        let t0: Int64 = 1_700_000_000
        let t1: Int64 = 1_700_000_125
        let d0 = Date(timeIntervalSince1970: Double(t0))
        let d1 = Date(timeIntervalSince1970: Double(t1))

        // BoundedCountdown: explicit interval -> timerInterval(countsDown: true)
        XCTAssertEqual(
            NveDateTextModel(startEpochS: t0, targetEpochS: t1, mode: .boundedCountdown, fallback: "Done").resolvedPresentation,
            .timerInterval(range: d0...d1, countsDown: true)
        )
        // BoundedCountdown: start == 0 with positive target bounds from Unix epoch
        XCTAssertEqual(
            NveDateTextModel(startEpochS: 0, targetEpochS: t1, mode: .boundedCountdown, fallback: "Done").resolvedPresentation,
            .timerInterval(range: Date(timeIntervalSince1970: 0)...d1, countsDown: true)
        )
        // BoundedCountdown: inverted or zero-width valid intervals -> "0:00" (not fallback)
        XCTAssertEqual(
            NveDateTextModel(startEpochS: t1, targetEpochS: t0, mode: .boundedCountdown, fallback: "Expired").resolvedPresentation,
            .staticFallback("0:00")
        )
        XCTAssertEqual(
            NveDateTextModel(startEpochS: t0, targetEpochS: t0, mode: .boundedCountdown, fallback: "Expired").resolvedPresentation,
            .staticFallback("0:00")
        )
        // BoundedCountdown: pre-1970 intervals stay valid
        XCTAssertEqual(
            NveDateTextModel(startEpochS: 0, targetEpochS: -1000, mode: .boundedCountdown, fallback: "Old").resolvedPresentation,
            .timerInterval(
                range: Date(timeIntervalSince1970: Double(NveDateTextModel.minRepresentableEpochS))...Date(timeIntervalSince1970: -1000),
                countsDown: true
            )
        )
        XCTAssertEqual(
            NveDateTextModel(startEpochS: -2000, targetEpochS: -1000, mode: .boundedCountdown, fallback: "Old").resolvedPresentation,
            .timerInterval(
                range: Date(timeIntervalSince1970: -2000)...Date(timeIntervalSince1970: -1000),
                countsDown: true
            )
        )
        XCTAssertEqual(
            NveDateTextModel(startEpochS: 0, targetEpochS: NveDateTextModel.minRepresentableEpochS, mode: .boundedCountdown, fallback: "Old").resolvedPresentation,
            .staticFallback("0:00")
        )
        // BoundedCountdown: (0, 0) uses fallback (or "0:00" when fallback is empty)
        XCTAssertEqual(
            NveDateTextModel(startEpochS: 0, targetEpochS: 0, mode: .boundedCountdown, fallback: "Done").resolvedPresentation,
            .staticFallback("Done")
        )
        XCTAssertEqual(
            NveDateTextModel(startEpochS: 0, targetEpochS: 0, mode: .boundedCountdown, fallback: "").resolvedPresentation,
            .staticFallback("0:00")
        )

        // Timer: matches Rust/Web/Skia precedence (targetEpochS when non-zero, else startEpochS)
        XCTAssertEqual(
            NveDateTextModel(startEpochS: t0, targetEpochS: t1, mode: .timer, fallback: "--").resolvedPresentation,
            .styledDate(date: d1, style: .timer)
        )
        XCTAssertEqual(
            NveDateTextModel(startEpochS: t1, targetEpochS: t0, mode: .timer, fallback: "--").resolvedPresentation,
            .styledDate(date: d0, style: .timer)
        )
        XCTAssertEqual(
            NveDateTextModel(startEpochS: 0, targetEpochS: t1, mode: .timer, fallback: "--").resolvedPresentation,
            .styledDate(date: d1, style: .timer)
        )
        XCTAssertEqual(
            NveDateTextModel(startEpochS: t0, targetEpochS: 0, mode: .timer, fallback: "--").resolvedPresentation,
            .styledDate(date: d0, style: .timer)
        )
        XCTAssertEqual(
            NveDateTextModel(startEpochS: 0, targetEpochS: 0, mode: .timer, fallback: "Idle").resolvedPresentation,
            .staticFallback("Idle")
        )

        // Relative, offset, time, date
        XCTAssertEqual(
            NveDateTextModel(targetEpochS: t1, mode: .relative).resolvedPresentation,
            .styledDate(date: d1, style: .relative)
        )
        XCTAssertEqual(
            NveDateTextModel(targetEpochS: t1, mode: .offset).resolvedPresentation,
            .styledDate(date: d1, style: .offset)
        )
        XCTAssertEqual(
            NveDateTextModel(targetEpochS: t1, mode: .time).resolvedPresentation,
            .styledDate(date: d1, style: .time)
        )
        XCTAssertEqual(
            NveDateTextModel(targetEpochS: t1, mode: .date).resolvedPresentation,
            .styledDate(date: d1, style: .date)
        )
        // Pre-1970 negative epoch (1969-12-31T23:59:59Z) stays valid.
        XCTAssertEqual(
            NveDateTextModel(targetEpochS: -1, mode: .date).resolvedPresentation,
            .styledDate(date: Date(timeIntervalSince1970: -1), style: .date)
        )
        // target == 0 with non-empty fallback returns fallback; empty fallback formats epoch 0.
        XCTAssertEqual(
            NveDateTextModel(targetEpochS: 0, mode: .date, fallback: "N/A").resolvedPresentation,
            .staticFallback("N/A")
        )
        XCTAssertEqual(
            NveDateTextModel(targetEpochS: 0, mode: .date, fallback: "").resolvedPresentation,
            .styledDate(date: Date(timeIntervalSince1970: 0), style: .date)
        )

        // Extreme i64 epochs fall back cleanly without overflowing Date/ICU.
        for extreme in [Int64.min, Int64.max] {
            XCTAssertEqual(
                NveDateTextModel(targetEpochS: extreme, mode: .date, fallback: "OOB").resolvedPresentation,
                .staticFallback("OOB")
            )
            XCTAssertEqual(
                NveDateTextModel(startEpochS: extreme, targetEpochS: t1, mode: .boundedCountdown, fallback: "OOB").resolvedPresentation,
                .staticFallback("OOB")
            )
        }
    }

    func testDecodeAllSixModesFromSparseDateTextTable() throws {
        let schema = Key64(0xDA7E_0001)
        let textBytes = Array("Fallback--".utf8)
        let slot: UInt32 = 5

        // Nodes 1..6 = all 6 DateTextMode values; node 7 = negative epoch; node 8 = unattached.
        var nodeRows = [DateTextTestNodeRow](repeating: DateTextTestNodeRow(), count: 9)
        for i in 1...8 {
            nodeRows[i].flags = nodeRowFlagLive
            if i <= 7 { nodeRows[i].table_set.0 = UInt32(1) << slot }
        }
        let rects = [DateTextTestLayoutRect](repeating: DateTextTestLayoutRect(), count: nodeRows.count)

        func encodeRow(start: Int64, target: Int64, mode: NveDateTextMode, fb: (UInt32, UInt32)) -> [UInt32] {
            let s = UInt64(bitPattern: start)
            let t = UInt64(bitPattern: target)
            return [
                UInt32(truncatingIfNeeded: s), UInt32(truncatingIfNeeded: s >> 32),
                UInt32(truncatingIfNeeded: t), UInt32(truncatingIfNeeded: t >> 32),
                mode.rawValue, fb.0, fb.1,
            ]
        }

        let t0: Int64 = 1_700_000_000
        let t1: Int64 = 1_700_000_300
        var tableWords: [UInt32] = []
        tableWords.append(contentsOf: encodeRow(start: t0, target: 0, mode: .timer, fb: (0, 8)))
        tableWords.append(contentsOf: encodeRow(start: t0, target: t1, mode: .boundedCountdown, fb: (8, 2)))
        tableWords.append(contentsOf: encodeRow(start: 0, target: t1, mode: .relative, fb: (0, 8)))
        tableWords.append(contentsOf: encodeRow(start: 0, target: t1, mode: .time, fb: (0, 0)))
        tableWords.append(contentsOf: encodeRow(start: 0, target: t1, mode: .date, fb: (0, 0)))
        tableWords.append(contentsOf: encodeRow(start: 0, target: t1, mode: .offset, fb: (0, 0)))
        tableWords.append(contentsOf: encodeRow(start: Int64.min, target: -1, mode: .boundedCountdown, fb: (0, 8)))

        let owners = (1...7).map { NodeId(index: UInt32($0), generation: 0).raw }
        let dir: [UInt32] = [0]
        var pages = [UInt32](repeating: 0, count: Int(nveRowIndexPageLen))
        for i in 1...7 { pages[i] = UInt32(i) }
        let facts = SceneFactsTable<DateTextTestSceneFact>(nodeCapacity: nodeRows.count) {
            DateTextTestSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }

        try nodeRows.withUnsafeBufferPointer { rp in
            try rects.withUnsafeBufferPointer { rcp in
                try textBytes.withUnsafeBufferPointer { txp in
                    try tableWords.withUnsafeBufferPointer { twp in
                        try owners.withUnsafeBufferPointer { op in
                            try dir.withUnsafeBufferPointer { dp in
                                try pages.withUnsafeBufferPointer { pp in
                                    var tv = DateTextTestTableView(
                                        key_lo: NveModuleTables.DateText.key.lo,
                                        key_hi: NveModuleTables.DateText.key.hi,
                                        slot: slot,
                                        words: UInt32(NveModuleTables.DateText.words),
                                        row_count: 7,
                                        row_index_dir_len: UInt32(dir.count),
                                        row_index_page_count: 1,
                                        rows: twp.baseAddress,
                                        owners: op.baseAddress,
                                        row_index_dir: dp.baseAddress,
                                        row_index_pages: pp.baseAddress
                                    )
                                    try withUnsafePointer(to: &tv) { tvp in
                                        let view = DateTextTestSceneView(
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

                                        let modes: [NveDateTextMode] = [.timer, .boundedCountdown, .relative, .time, .date, .offset]
                                        for (offset, expectedMode) in modes.enumerated() {
                                            let decoded = try XCTUnwrap(NveDateTextModel.decode(reader: reader, node: offset + 1))
                                            XCTAssertEqual(decoded.mode, expectedMode)
                                            let sendable: any Sendable = decoded
                                            XCTAssertNotNil(sendable)
                                            #if canImport(SwiftUI)
                                            let v = NveDateTextView(model: decoded)
                                            XCTAssertEqual(v.model, decoded)
                                            #endif
                                        }

                                        let bounded = try XCTUnwrap(NveDateTextModel.decode(reader: reader, node: 2))
                                        XCTAssertEqual(bounded.fallback, "--")
                                        XCTAssertEqual(bounded.startEpochS, t0)
                                        XCTAssertEqual(bounded.targetEpochS, t1)

                                        let neg = try XCTUnwrap(NveDateTextModel.decode(reader: reader, node: 7))
                                        XCTAssertEqual(neg.startEpochS, Int64.min)
                                        XCTAssertEqual(neg.targetEpochS, -1)
                                        XCTAssertEqual(neg.resolvedPresentation, .staticFallback("Fallback"))

                                        XCTAssertNil(NveDateTextModel.decode(reader: reader, node: 8))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    func testOutOfRangeModeDiscriminantsAndTruncatedTableWords() throws {
        // Out-of-range 3-bit DateTextMode discriminants (6, 7) normalize cleanly to `.timer`.
        for rawMode: UInt32 in [6, 7] {
            let rowWords: [UInt32] = [0, 0, 100, 0, rawMode, 0, 0]
            try rowWords.withUnsafeBufferPointer { rwp in
                let table = try XCTUnwrap(TableReader(
                    key: NveModuleTables.DateText.key,
                    slot: 5,
                    words: NveModuleTables.DateText.words,
                    rowCount: 1,
                    rows: rwp
                ))
                let model = try XCTUnwrap(NveDateTextModel.decode(table: table, row: 0) { _ in "" })
                XCTAssertEqual(model.mode, .timer, "raw mode \(rawMode) must fall back to .timer")
                XCTAssertEqual(model.targetEpochS, 100)
            }
        }

        // Truncated TableReader.words (< NveModuleTables.DateText.words) must be rejected.
        let shortWords = [UInt32](repeating: 0, count: NveModuleTables.DateText.words - 1)
        shortWords.withUnsafeBufferPointer { swp in
            guard let shortTable = TableReader(
                key: NveModuleTables.DateText.key,
                slot: 5,
                words: NveModuleTables.DateText.words - 1,
                rowCount: 1,
                rows: swp
            ) else {
                XCTFail("failed to construct truncated TableReader")
                return
            }
            XCTAssertNil(NveDateTextModel.decode(table: shortTable, row: 0) { _ in "" })
        }
    }

    #if canImport(SwiftUI)
    @MainActor
    func testImageRendererRendersAllDateTextModesAndFallbacks() throws {
        let now = Int64(Date().timeIntervalSince1970)
        let models: [NveDateTextModel] = [
            NveDateTextModel(startEpochS: now - 30, targetEpochS: now + 90, mode: .timer, fallback: "--"),
            NveDateTextModel(startEpochS: now - 30, targetEpochS: now + 90, mode: .boundedCountdown, fallback: "--"),
            NveDateTextModel(startEpochS: now, targetEpochS: now, mode: .boundedCountdown, fallback: "Done"),
            NveDateTextModel(targetEpochS: now + 120, mode: .relative),
            NveDateTextModel(targetEpochS: now + 120, mode: .offset),
            NveDateTextModel(targetEpochS: now, mode: .time),
            NveDateTextModel(targetEpochS: now, mode: .date),
            NveDateTextModel(startEpochS: .min, targetEpochS: .max, mode: .boundedCountdown, fallback: "OOB"),
        ]
        for model in models {
            let renderer = ImageRenderer(content: NveDateTextView(model: model))
            renderer.scale = 1
            let image = try XCTUnwrap(renderer.cgImage, "failed to render DateText mode \(model.mode)")
            XCTAssertGreaterThan(image.width, 0)
            XCTAssertGreaterThan(image.height, 0)
        }
    }
    #endif
}
