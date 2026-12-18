import Foundation
import NativeViewHost
import NativeViewHostTestSupport
import XCTest
@testable import NativeViewSegmentedControlApple
#if canImport(SwiftUI)
import SwiftUI
#endif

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

        var nodeRows = [StubNodeRow](repeating: StubNodeRow(), count: 4)
        for i in 1...3 {
            nodeRows[i].flags = nodeRowFlagLive
            if i <= 2 { nodeRows[i].table_set.0 = UInt32(1) << slot }
        }
        let rects = [StubLayoutRect](repeating: StubLayoutRect(), count: nodeRows.count)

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
