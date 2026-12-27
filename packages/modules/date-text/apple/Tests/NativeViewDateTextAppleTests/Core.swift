import Foundation
import NativeViewHost
import NativeViewHostTestSupport
import XCTest
@testable import NativeViewDateTextApple
#if canImport(SwiftUI)
import SwiftUI
#endif

final class NativeViewDateTextAppleTests: XCTestCase {
    func testResolvedPresentationForEveryModeAndEdgeCase() {
        let t0: Int64 = 1_700_000_000
        let t1: Int64 = 1_700_000_125
        let d0 = Date(timeIntervalSince1970: Double(t0))
        let d1 = Date(timeIntervalSince1970: Double(t1))

        // BoundedCountdown: explicit interval -> timerInterval(countsDown: true)
        XCTAssertEqual(
            NvDateTextModel(startEpochS: t0, targetEpochS: t1, mode: .boundedCountdown, fallback: "Done").resolvedPresentation,
            .timerInterval(range: d0...d1, countsDown: true)
        )
        // BoundedCountdown: start == 0 with positive target bounds from Unix epoch
        XCTAssertEqual(
            NvDateTextModel(startEpochS: 0, targetEpochS: t1, mode: .boundedCountdown, fallback: "Done").resolvedPresentation,
            .timerInterval(range: Date(timeIntervalSince1970: 0)...d1, countsDown: true)
        )
        // BoundedCountdown: inverted or zero-width valid intervals -> "0:00" (not fallback)
        XCTAssertEqual(
            NvDateTextModel(startEpochS: t1, targetEpochS: t0, mode: .boundedCountdown, fallback: "Expired").resolvedPresentation,
            .staticFallback("0:00")
        )
        XCTAssertEqual(
            NvDateTextModel(startEpochS: t0, targetEpochS: t0, mode: .boundedCountdown, fallback: "Expired").resolvedPresentation,
            .staticFallback("0:00")
        )
        // BoundedCountdown: pre-1970 intervals stay valid
        XCTAssertEqual(
            NvDateTextModel(startEpochS: 0, targetEpochS: -1000, mode: .boundedCountdown, fallback: "Old").resolvedPresentation,
            .timerInterval(
                range: Date(timeIntervalSince1970: Double(NvDateTextModel.minRepresentableEpochS))...Date(timeIntervalSince1970: -1000),
                countsDown: true
            )
        )
        XCTAssertEqual(
            NvDateTextModel(startEpochS: -2000, targetEpochS: -1000, mode: .boundedCountdown, fallback: "Old").resolvedPresentation,
            .timerInterval(
                range: Date(timeIntervalSince1970: -2000)...Date(timeIntervalSince1970: -1000),
                countsDown: true
            )
        )
        XCTAssertEqual(
            NvDateTextModel(startEpochS: 0, targetEpochS: NvDateTextModel.minRepresentableEpochS, mode: .boundedCountdown, fallback: "Old").resolvedPresentation,
            .staticFallback("0:00")
        )
        // BoundedCountdown: (0, 0) uses fallback (or "0:00" when fallback is empty)
        XCTAssertEqual(
            NvDateTextModel(startEpochS: 0, targetEpochS: 0, mode: .boundedCountdown, fallback: "Done").resolvedPresentation,
            .staticFallback("Done")
        )
        XCTAssertEqual(
            NvDateTextModel(startEpochS: 0, targetEpochS: 0, mode: .boundedCountdown, fallback: "").resolvedPresentation,
            .staticFallback("0:00")
        )

        // Timer: matches Rust/Web/Skia precedence (targetEpochS when non-zero, else startEpochS)
        XCTAssertEqual(
            NvDateTextModel(startEpochS: t0, targetEpochS: t1, mode: .timer, fallback: "--").resolvedPresentation,
            .styledDate(date: d1, style: .timer)
        )
        XCTAssertEqual(
            NvDateTextModel(startEpochS: t1, targetEpochS: t0, mode: .timer, fallback: "--").resolvedPresentation,
            .styledDate(date: d0, style: .timer)
        )
        XCTAssertEqual(
            NvDateTextModel(startEpochS: 0, targetEpochS: t1, mode: .timer, fallback: "--").resolvedPresentation,
            .styledDate(date: d1, style: .timer)
        )
        XCTAssertEqual(
            NvDateTextModel(startEpochS: t0, targetEpochS: 0, mode: .timer, fallback: "--").resolvedPresentation,
            .styledDate(date: d0, style: .timer)
        )
        XCTAssertEqual(
            NvDateTextModel(startEpochS: 0, targetEpochS: 0, mode: .timer, fallback: "Idle").resolvedPresentation,
            .staticFallback("Idle")
        )

        // Relative, offset, time, date
        XCTAssertEqual(
            NvDateTextModel(targetEpochS: t1, mode: .relative).resolvedPresentation,
            .styledDate(date: d1, style: .relative)
        )
        XCTAssertEqual(
            NvDateTextModel(targetEpochS: t1, mode: .offset).resolvedPresentation,
            .styledDate(date: d1, style: .offset)
        )
        XCTAssertEqual(
            NvDateTextModel(targetEpochS: t1, mode: .time).resolvedPresentation,
            .styledDate(date: d1, style: .time)
        )
        XCTAssertEqual(
            NvDateTextModel(targetEpochS: t1, mode: .date).resolvedPresentation,
            .styledDate(date: d1, style: .date)
        )
        // Pre-1970 negative epoch (1969-12-31T23:59:59Z) stays valid.
        XCTAssertEqual(
            NvDateTextModel(targetEpochS: -1, mode: .date).resolvedPresentation,
            .styledDate(date: Date(timeIntervalSince1970: -1), style: .date)
        )
        // target == 0 with non-empty fallback returns fallback; empty fallback formats epoch 0.
        XCTAssertEqual(
            NvDateTextModel(targetEpochS: 0, mode: .date, fallback: "N/A").resolvedPresentation,
            .staticFallback("N/A")
        )
        XCTAssertEqual(
            NvDateTextModel(targetEpochS: 0, mode: .date, fallback: "").resolvedPresentation,
            .styledDate(date: Date(timeIntervalSince1970: 0), style: .date)
        )

        // Extreme i64 epochs fall back cleanly without overflowing Date/ICU.
        for extreme in [Int64.min, Int64.max] {
            XCTAssertEqual(
                NvDateTextModel(targetEpochS: extreme, mode: .date, fallback: "OOB").resolvedPresentation,
                .staticFallback("OOB")
            )
            XCTAssertEqual(
                NvDateTextModel(startEpochS: extreme, targetEpochS: t1, mode: .boundedCountdown, fallback: "OOB").resolvedPresentation,
                .staticFallback("OOB")
            )
        }
    }

    func testDecodeAllSixModesFromSparseDateTextTable() throws {
        let schema = Key64(0xDA7E_0001)
        let textBytes = Array("Fallback--".utf8)
        let slot: UInt32 = 5

        // Nodes 1..6 = all 6 DateTextMode values; node 7 = negative epoch; node 8 = unattached.
        var nodeRows = [StubNodeRow](repeating: StubNodeRow(), count: 9)
        for i in 1...8 {
            nodeRows[i].flags = nodeRowFlagLive
            if i <= 7 { nodeRows[i].table_set.0 = UInt32(1) << slot }
        }
        let rects = [StubLayoutRect](repeating: StubLayoutRect(), count: nodeRows.count)

        func encodeRow(start: Int64, target: Int64, mode: NvDateTextTables.Values.DateTextMode, fb: (UInt32, UInt32)) -> [UInt32] {
            let s = UInt64(bitPattern: start)
            let t = UInt64(bitPattern: target)
            var words = [UInt32](repeating: 0, count: NvDateTextTables.DateText.words)
            words[0] = UInt32(truncatingIfNeeded: s)
            words[1] = UInt32(truncatingIfNeeded: s >> 32)
            words[2] = UInt32(truncatingIfNeeded: t)
            words[3] = UInt32(truncatingIfNeeded: t >> 32)
            words[4] = mode.rawValue
            words[5] = fb.0
            words[6] = fb.1
            return words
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
        var pages = [UInt32](repeating: 0, count: Int(nvRowIndexPageLen))
        for i in 1...7 { pages[i] = UInt32(i) }
        let facts = SceneFactsTable<StubSceneFact>(nodeCapacity: nodeRows.count) {
            StubSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }

        try nodeRows.withUnsafeBufferPointer { rp in
            try rects.withUnsafeBufferPointer { rcp in
                try textBytes.withUnsafeBufferPointer { txp in
                    try tableWords.withUnsafeBufferPointer { twp in
                        try owners.withUnsafeBufferPointer { op in
                            try dir.withUnsafeBufferPointer { dp in
                                try pages.withUnsafeBufferPointer { pp in
                                    var tv = StubTableView(
                                        key_lo: NvDateTextTables.DateText.key.lo,
                                        key_hi: NvDateTextTables.DateText.key.hi,
                                        slot: slot,
                                        words: UInt32(NvDateTextTables.DateText.words),
                                        row_count: 7,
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
                                            facts: UnsafePointer(facts.entries.baseAddress),
                                            fact_count: facts.count
                                        )
                                        let reader = try SceneReader.open(view, expectedSchema: schema)

                                        let modes: [NvDateTextTables.Values.DateTextMode] = [.timer, .boundedCountdown, .relative, .time, .date, .offset]
                                        for (offset, expectedMode) in modes.enumerated() {
                                            let decoded = try XCTUnwrap(NvDateTextModel.decode(reader: reader, node: offset + 1))
                                            XCTAssertEqual(decoded.mode, expectedMode)
                                            let sendable: any Sendable = decoded
                                            XCTAssertNotNil(sendable)
                                            #if canImport(SwiftUI)
                                            let v = NvDateTextView(model: decoded)
                                            XCTAssertEqual(v.model, decoded)
                                            #endif
                                        }

                                        let bounded = try XCTUnwrap(NvDateTextModel.decode(reader: reader, node: 2))
                                        XCTAssertEqual(bounded.fallback, "--")
                                        XCTAssertEqual(bounded.startEpochS, t0)
                                        XCTAssertEqual(bounded.targetEpochS, t1)

                                        let neg = try XCTUnwrap(NvDateTextModel.decode(reader: reader, node: 7))
                                        XCTAssertEqual(neg.startEpochS, Int64.min)
                                        XCTAssertEqual(neg.targetEpochS, -1)
                                        XCTAssertEqual(neg.resolvedPresentation, .staticFallback("Fallback"))

                                        XCTAssertNil(NvDateTextModel.decode(reader: reader, node: 8))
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
            var rowWords = [UInt32](repeating: 0, count: NvDateTextTables.DateText.words)
            rowWords[2] = 100
            rowWords[4] = rawMode
            try rowWords.withUnsafeBufferPointer { rwp in
                let table = try XCTUnwrap(TableReader(
                    key: NvDateTextTables.DateText.key,
                    slot: 5,
                    words: NvDateTextTables.DateText.words,
                    rowCount: 1,
                    rows: rwp
                ))
                let model = try XCTUnwrap(NvDateTextModel.decode(table: table, row: 0) { _ in "" })
                XCTAssertEqual(model.mode, .timer, "raw mode \(rawMode) must fall back to .timer")
                XCTAssertEqual(model.targetEpochS, 100)
            }
        }

        // Truncated TableReader.words (< NvDateTextTables.DateText.words) must be rejected.
        let shortWords = [UInt32](repeating: 0, count: NvDateTextTables.DateText.words - 1)
        shortWords.withUnsafeBufferPointer { swp in
            guard let shortTable = TableReader(
                key: NvDateTextTables.DateText.key,
                slot: 5,
                words: NvDateTextTables.DateText.words - 1,
                rowCount: 1,
                rows: swp
            ) else {
                XCTFail("failed to construct truncated TableReader")
                return
            }
            XCTAssertNil(NvDateTextModel.decode(table: shortTable, row: 0) { _ in "" })
        }
    }

    #if canImport(SwiftUI)
    @MainActor
    func testImageRendererRendersAllDateTextModesAndFallbacks() throws {
        let now = Int64(Date().timeIntervalSince1970)
        let models: [NvDateTextModel] = [
            NvDateTextModel(startEpochS: now - 30, targetEpochS: now + 90, mode: .timer, fallback: "--"),
            NvDateTextModel(startEpochS: now - 30, targetEpochS: now + 90, mode: .boundedCountdown, fallback: "--"),
            NvDateTextModel(startEpochS: now, targetEpochS: now, mode: .boundedCountdown, fallback: "Done"),
            NvDateTextModel(targetEpochS: now + 120, mode: .relative),
            NvDateTextModel(targetEpochS: now + 120, mode: .offset),
            NvDateTextModel(targetEpochS: now, mode: .time),
            NvDateTextModel(targetEpochS: now, mode: .date),
            NvDateTextModel(startEpochS: .min, targetEpochS: .max, mode: .boundedCountdown, fallback: "OOB"),
        ]
        for model in models {
            let renderer = ImageRenderer(content: NvDateText(model: model))
            renderer.scale = 1
            let image = try XCTUnwrap(renderer.cgImage, "failed to render DateText mode \(model.mode)")
            XCTAssertGreaterThan(image.width, 0)
            XCTAssertGreaterThan(image.height, 0)
        }

        // Standalone NvDateText direct initializers (epoch s, epoch ms, generated Row).
        let direct = NvDateText(targetEpochMs: 1_095_000, startEpochMs: 1_000_000, mode: .boundedCountdown, fallback: "0:00")
        XCTAssertEqual(direct.model.startEpochS, 1_000)
        XCTAssertEqual(direct.model.targetEpochS, 1_095)
        XCTAssertTrue(direct.model.isTimeVarying)
        XCTAssertEqual(direct.model.formattedText(at: 1_030), "1:05")

        let row = NvDateTextTables.DateText.Row(startEpochS: 0, targetEpochS: 1_709_215_509, mode: NvDateTextTables.Values.DateTextMode.date.rawValue)
        let fromRow = NvDateText(row: row)
        XCTAssertFalse(fromRow.model.isTimeVarying)
        XCTAssertEqual(fromRow.model.formattedText(at: 0), "2024-02-29")
    }
    #endif
}
