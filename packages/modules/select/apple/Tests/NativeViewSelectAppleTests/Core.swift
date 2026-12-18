import Foundation
import NativeViewHost
import NativeViewHostTestSupport
import XCTest
@testable import NativeViewSelectApple
#if canImport(SwiftUI)
import SwiftUI
#endif

final class NativeViewSelectAppleTests: XCTestCase {
    func testSelectOptionsCodecRoundtripAndMalformedRejection() throws {
        let items = [
            NvSelectOption(value: "a", label: "Alpha"),
            NvSelectOption(value: "b", label: "Beta", disabled: true),
            NvSelectOption(value: "c", label: "Γάμμα"),
        ]
        let encoded = try XCTUnwrap(NvSelectOptionsCodec.encode(items))
        XCTAssertEqual(NvSelectOptionsCodec.decode(bytes: encoded), items)

        // Valid empty list.
        XCTAssertEqual(NvSelectOptionsCodec.decode(bytes: [0, 0, 0, 0]), [])

        // Rejected: empty / unaligned.
        XCTAssertNil(NvSelectOptionsCodec.decode(bytes: []))
        XCTAssertNil(NvSelectOptionsCodec.decode(bytes: [0, 0, 0]))

        // Rejected: count > maxOptions.
        let overCount = UInt32(NvSelectOptionsCodec.maxOptions + 1)
        XCTAssertNil(NvSelectOptionsCodec.decode(bytes: [
            UInt8(truncatingIfNeeded: overCount),
            UInt8(truncatingIfNeeded: overCount >> 8),
            UInt8(truncatingIfNeeded: overCount >> 16),
            UInt8(truncatingIfNeeded: overCount >> 24),
        ]))

        // Rejected: count >= 0x8000_0000 and 0xFFFF_FFFF (must not trap Int(UInt32) on 32-bit watchOS).
        XCTAssertNil(NvSelectOptionsCodec.decode(bytes: [0x00, 0x00, 0x00, 0x80]))
        XCTAssertNil(NvSelectOptionsCodec.decode(bytes: [0xFF, 0xFF, 0xFF, 0xFF]))

        // Rejected: string length >= 0x8000_0000 and 0xFFFF_FFFF inside option record.
        XCTAssertNil(NvSelectOptionsCodec.decode(bytes: [
            1, 0, 0, 0,          // count = 1
            0, 0, 0, 0,          // flags = 0
            0x00, 0x00, 0x00, 0x80, // value_len = 0x8000_0000
            0, 0, 0, 0,
        ]))
        XCTAssertNil(NvSelectOptionsCodec.decode(bytes: [
            1, 0, 0, 0,          // count = 1
            0, 0, 0, 0,          // flags = 0
            0, 0, 0, 0,          // value_len = 0
            0xFF, 0xFF, 0xFF, 0xFF, // label_len = 0xFFFF_FFFF
        ]))

        // Rejected: unknown flag bits.
        var badFlags = encoded
        badFlags[4] = 0b10
        XCTAssertNil(NvSelectOptionsCodec.decode(bytes: badFlags))

        // Rejected: non-zero trailing padding byte on 1-byte "a" value (word index 3 -> byte offset 12..15).
        var badPad = encoded
        badPad[13] = 0xFF
        XCTAssertNil(NvSelectOptionsCodec.decode(bytes: badPad))

        // Rejected: invalid UTF-8 byte in value.
        var badUtf8 = encoded
        badUtf8[12] = 0xFF
        XCTAssertNil(NvSelectOptionsCodec.decode(bytes: badUtf8))

        // Rejected: trailing extra word.
        var extra = encoded
        extra.append(contentsOf: [0, 0, 0, 0])
        XCTAssertNil(NvSelectOptionsCodec.decode(bytes: extra))

        // Rejected: truncated buffer.
        XCTAssertNil(NvSelectOptionsCodec.decode(bytes: Array(encoded.dropLast(4))))

        // Rejected: overlong string fails encode cleanly.
        let overlong = [NvSelectOption(value: String(repeating: "x", count: NvSelectOptionsCodec.maxStrBytes + 1), label: "ok")]
        XCTAssertNil(NvSelectOptionsCodec.encode(overlong))
    }

    func testDecodeSelectTableWordsAndPolicy() throws {
        let schema = Key64(0x5E1E_C701)
        let textBytes = Array("Pick oneCountry".utf8) // "Pick one" (0..8), "Country" (8..15)
        let tint = Rgba(r: 37, g: 99, b: 235, a: 255)
        let slot: UInt32 = 9
        let options = [
            NvSelectOption(value: "us", label: "United States"),
            NvSelectOption(value: "de", label: "Germany", disabled: true),
            NvSelectOption(value: "jp", label: "Japan"),
        ]
        let optBytes = try XCTUnwrap(NvSelectOptionsCodec.encode(options))

        var nodeRows = [StubNodeRow](repeating: StubNodeRow(), count: 4)
        for i in 1...3 {
            nodeRows[i].flags = nodeRowFlagLive
            if i <= 2 { nodeRows[i].table_set.0 = UInt32(1) << slot }
        }
        let rects = [StubLayoutRect](repeating: StubLayoutRect(), count: nodeRows.count)

        var customRow = NvSelectTables.Select.defaults
        customRow[Int(NvSelectTables.Select.options.word)] = 7
        customRow[Int(NvSelectTables.Select.selectedIndex.word)] = UInt32(bitPattern: 2)
        customRow[Int(NvSelectTables.Select.placeholder.word)] = 0
        customRow[Int(NvSelectTables.Select.placeholder.word) + 1] = 8
        customRow[Int(NvSelectTables.Select.disabled.word)] = 1
        customRow[Int(NvSelectTables.Select.label.word)] = 8
        customRow[Int(NvSelectTables.Select.label.word) + 1] = 7
        customRow[Int(NvSelectTables.Select.tint.word)] = 1
        customRow[Int(NvSelectTables.Select.tint.valWord)] = tint.packed

        var tableWords: [UInt32] = []
        tableWords.append(contentsOf: NvSelectTables.Select.defaults)
        tableWords.append(contentsOf: customRow)

        let owners = (1...2).map { NodeId(index: UInt32($0), generation: 0).raw }
        let dir: [UInt32] = [0]
        var pages = [UInt32](repeating: 0, count: Int(nvRowIndexPageLen))
        for i in 1...2 { pages[i] = UInt32(i) }
        let facts = stubSceneFacts(nodeCapacity: nodeRows.count)

        try nodeRows.withUnsafeBufferPointer { rp in
            try rects.withUnsafeBufferPointer { rcp in
                try textBytes.withUnsafeBufferPointer { txp in
                    try tableWords.withUnsafeBufferPointer { twp in
                        try owners.withUnsafeBufferPointer { op in
                            try dir.withUnsafeBufferPointer { dp in
                                try pages.withUnsafeBufferPointer { pp in
                                    var tv = StubTableView(
                                        key_lo: NvSelectTables.Select.key.lo,
                                        key_hi: NvSelectTables.Select.key.hi,
                                        slot: slot,
                                        words: UInt32(NvSelectTables.Select.words),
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
                                        let defModel = try XCTUnwrap(NvSelectModel.decode(reader: reader, node: 1))
                                        XCTAssertEqual(defModel.selectedIndex, -1)
                                        XCTAssertNil(defModel.validSelectedIndex)
                                        XCTAssertTrue(defModel.isShowingPlaceholder)
                                        XCTAssertFalse(defModel.disabled)
                                        XCTAssertEqual(defModel.options, [])

                                        let model = try XCTUnwrap(NvSelectModel.decode(reader: reader, node: 2) { resId, kind in
                                            resId == 7 && kind == NvSelectOptionsCodec.resourceKind ? optBytes : nil
                                        })
                                        XCTAssertEqual(model.options, options)
                                        XCTAssertEqual(model.selectedIndex, 2)
                                        XCTAssertEqual(model.validSelectedIndex, 2)
                                        XCTAssertEqual(model.displayText, "Japan")
                                        XCTAssertFalse(model.isShowingPlaceholder)
                                        XCTAssertEqual(model.placeholder, "Pick one")
                                        XCTAssertEqual(model.label, "Country")
                                        XCTAssertTrue(model.disabled)
                                        XCTAssertEqual(model.tint, tint)
                                        XCTAssertNil(NvSelectModel.decode(reader: reader, node: 3))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        XCTAssertEqual(NvSelectModel.defaultHeightPx, 36)
        XCTAssertEqual(NvSelectModel.minWidthPx, 64)
        XCTAssertEqual(NvSelectModel.cornerRadiusPx, 6)
        XCTAssertEqual(NvSelectModel.popupMaxRadiusPx, 12)
        XCTAssertEqual(NvSelectModel.paddingXPx, 10)
        XCTAssertEqual(NvSelectModel.chevronSizePx, 14)
        XCTAssertEqual(NvSelectModel.chevronGapPx, 6)
        XCTAssertEqual(NvSelectModel.fontSizePx, 14)
        XCTAssertEqual(NvSelectModel.preferredTriggerWidth(textWidth: 0, paddingX: 0, borderWidth: 0), 64)
        XCTAssertEqual(NvSelectModel.preferredTriggerWidth(textWidth: 100, paddingX: 0, borderWidth: 0), 140)
        XCTAssertEqual(NvSelectModel.defaultTintColor, Rgba(r: 0x25, g: 0x63, b: 0xEB, a: 0xFF))
        XCTAssertEqual(NvSelectModel.disabledAlpha, 0.5, accuracy: 1e-6)
        XCTAssertEqual(NvSelectModel.clampedPopupCornerRadius(999), 12)
        XCTAssertEqual(NvSelectModel.clampedPopupCornerRadius(6), 6)
        XCTAssertEqual(NvSelectModel.clampedPopupCornerRadius(-4), 0)
        XCTAssertEqual(NvSelectModel.clampedPopupCornerRadius(.nan), 0)
        XCTAssertEqual(NvSelectModel.defaultBgColor(dark: false), NvSelectModel.defaultBgColor)
        XCTAssertEqual(NvSelectModel.defaultBgColor(dark: true), NvSelectModel.defaultDarkBgColor)
        XCTAssertNotEqual(NvSelectModel.defaultBgColor(dark: false), NvSelectModel.defaultBgColor(dark: true))
        XCTAssertEqual(NvSelectModel.defaultBorderColor(dark: true), NvSelectModel.defaultDarkBorderColor)
        XCTAssertNotEqual(NvSelectModel.defaultBorderColor(dark: false), NvSelectModel.defaultBorderColor(dark: true))
        XCTAssertEqual(NvSelectModel.defaultTextColor(dark: true), NvSelectModel.defaultDarkTextColor)
        XCTAssertNotEqual(NvSelectModel.defaultTextColor(dark: false), NvSelectModel.defaultTextColor(dark: true))
        XCTAssertEqual(NvSelectModel.defaultPlaceholderColor(dark: true), NvSelectModel.defaultDarkPlaceholderColor)
        XCTAssertNotEqual(NvSelectModel.defaultPlaceholderColor(dark: false), NvSelectModel.defaultPlaceholderColor(dark: true))
    }

    #if canImport(SwiftUI)
    @MainActor
    func testDisplayViewGuardsDisabledOptionsAndRendersCleanly() {
        final class Box: @unchecked Sendable { var values: [Int] = [] }
        let emitted = Box()
        let model = NvSelectModel(
            options: [
                NvSelectOption(value: "a", label: "Alpha"),
                NvSelectOption(value: "b", label: "Beta", disabled: true),
                NvSelectOption(value: "c", label: "Gamma"),
            ],
            selectedIndex: 0,
            placeholder: "Choose"
        )
        let view = NvSelectDisplayView(model: model, onChange: { emitted.values.append($0) })
        view.selectOption(1)  // disabled option blocked
        view.selectOption(-1) // out-of-range blocked
        view.selectOption(99) // out-of-range blocked
        view.selectOption(2)  // valid option forwarded
        XCTAssertEqual(emitted.values, [2])
        let renderer = ImageRenderer(content: view.frame(width: 180, height: 36))
        renderer.scale = 1
        XCTAssertNotNil(renderer.cgImage)
    }
    #endif
}
