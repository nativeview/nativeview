import Foundation
import NativeViewHost
import NativeViewHostTestSupport
import XCTest
@testable import NativeViewDatePickerApple
#if canImport(SwiftUI)
import SwiftUI
#endif

final class NativeViewDatePickerAppleTests: XCTestCase {
    func testCivilDateMathBoundsUtcRoundtripAndIsoFormatting() throws {
        XCTAssertTrue(NvDatePickerModel.isLeapYear(2000))
        XCTAssertTrue(NvDatePickerModel.isLeapYear(2024))
        XCTAssertFalse(NvDatePickerModel.isLeapYear(1900))
        XCTAssertFalse(NvDatePickerModel.isLeapYear(2026))
        XCTAssertFalse(NvDatePickerModel.isLeapYear(2100))
        XCTAssertEqual(NvDatePickerModel.daysInMonth(year: 2024, month: 2), 29)
        XCTAssertEqual(NvDatePickerModel.daysInMonth(year: 2026, month: 2), 28)
        XCTAssertEqual(NvDatePickerModel.daysInMonth(year: 2100, month: 2), 28)

        XCTAssertEqual(NvDatePickerModel.packDate(year: 2024, month: 2, day: 29), 20240229)
        XCTAssertEqual(NvDatePickerModel.packDate(year: 2100, month: 2, day: 28), 21000228)
        XCTAssertNil(NvDatePickerModel.packDate(year: 2100, month: 2, day: 29))
        XCTAssertNil(NvDatePickerModel.packDate(year: 2026, month: 2, day: 29))
        XCTAssertNil(NvDatePickerModel.unpackDate(0))
        XCTAssertNil(NvDatePickerModel.unpackDate(-20260101))
        XCTAssertNil(NvDatePickerModel.unpackDate(20260230))
        let u = try XCTUnwrap(NvDatePickerModel.unpackDate(20240229))
        XCTAssertEqual(u.year, 2024)
        XCTAssertEqual(u.month, 2)
        XCTAssertEqual(u.day, 29)

        let inv = NvDatePickerModel.normalizeBounds(min: 20261231, max: 20260101)
        XCTAssertEqual(inv.lo, 20260101)
        XCTAssertEqual(inv.hi, 20261231)
        let partialInvalid = NvDatePickerModel.normalizeBounds(min: 20260230, max: 20261231)
        XCTAssertEqual(partialInvalid.lo, 0)
        XCTAssertEqual(partialInvalid.hi, 20261231)

        XCTAssertEqual(NvDatePickerModel.clampDate(20250601, min: 20260101, max: 20261231), 20260101)
        XCTAssertEqual(NvDatePickerModel.clampDate(20270601, min: 20260101, max: 20261231), 20261231)
        XCTAssertEqual(NvDatePickerModel.clampDate(0, min: 20260101, max: 20261231), 0)

        XCTAssertEqual(NvDatePickerModel.formatIsoDate(20261207), "2026-12-07")
        XCTAssertEqual(NvDatePickerModel.formatIsoDate(50304), "0005-03-04")
        XCTAssertNil(NvDatePickerModel.formatIsoDate(0))

        // Timezone-free UTC roundtrip across DST transition dates, non-leap 2100, and extreme year boundaries.
        for packed: Int32 in [20240229, 20260308, 20261101, 20261207, 19700101, 20991231, 21000228] {
            let midnight = try XCTUnwrap(NvDatePickerModel.date(fromPacked: packed, hour: 0, minute: 0, second: 0))
            let noon = try XCTUnwrap(NvDatePickerModel.date(fromPacked: packed, hour: 12, minute: 0, second: 0))
            let endOfDay = try XCTUnwrap(NvDatePickerModel.date(fromPacked: packed, hour: 23, minute: 59, second: 59))
            XCTAssertEqual(NvDatePickerModel.packed(from: midnight), packed)
            XCTAssertEqual(NvDatePickerModel.packed(from: noon), packed)
            XCTAssertEqual(NvDatePickerModel.packed(from: endOfDay), packed)
        }

        // BCE dates (`era == 0`) must be rejected rather than aliasing into CE years.
        var bceDc = DateComponents()
        bceDc.calendar = NvDatePickerModel.utcGregorianCalendar
        bceDc.timeZone = NvDatePickerModel.utcTimeZone
        bceDc.era = 0
        bceDc.year = 44
        bceDc.month = 3
        bceDc.day = 15
        bceDc.hour = 12
        let bceDate = try XCTUnwrap(NvDatePickerModel.utcGregorianCalendar.date(from: bceDc))
        XCTAssertNil(NvDatePickerModel.packed(from: bceDate), "BCE dates must return nil instead of 0044-03-15 CE")
    }

    func testDecodeDatePickerTableWordsAndPolicy() throws {
        let schema = Key64(0xDA7E_0001)
        let textBytes = Array("Pick dateBirthday".utf8) // "Pick date" (0..9), "Birthday" (9..17)
        let tint = Rgba(r: 37, g: 99, b: 235, a: 255)
        let slot: UInt32 = 10

        var nodeRows = [StubNodeRow](repeating: StubNodeRow(), count: 4)
        for i in 1...3 {
            nodeRows[i].flags = nodeRowFlagLive
            if i <= 2 { nodeRows[i].table_set.0 = UInt32(1) << slot }
        }
        let rects = [StubLayoutRect](repeating: StubLayoutRect(), count: nodeRows.count)

        var customRow = NvDatePickerTables.DatePicker.defaults
        customRow[Int(NvDatePickerTables.DatePicker.value.word)] = UInt32(bitPattern: 20261207)
        customRow[Int(NvDatePickerTables.DatePicker.min.word)] = UInt32(bitPattern: 20260101)
        customRow[Int(NvDatePickerTables.DatePicker.max.word)] = UInt32(bitPattern: 20261231)
        customRow[Int(NvDatePickerTables.DatePicker.disabled.word)] = 1
        customRow[Int(NvDatePickerTables.DatePicker.placeholder.word)] = 0
        customRow[Int(NvDatePickerTables.DatePicker.placeholder.word) + 1] = 9
        customRow[Int(NvDatePickerTables.DatePicker.label.word)] = 9
        customRow[Int(NvDatePickerTables.DatePicker.label.word) + 1] = 8
        customRow[Int(NvDatePickerTables.DatePicker.tint.word)] = 1
        customRow[Int(NvDatePickerTables.DatePicker.tint.valWord)] = tint.packed

        var tableWords: [UInt32] = []
        tableWords.append(contentsOf: NvDatePickerTables.DatePicker.defaults)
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
                                        key_lo: NvDatePickerTables.DatePicker.key.lo,
                                        key_hi: NvDatePickerTables.DatePicker.key.hi,
                                        slot: slot,
                                        words: UInt32(NvDatePickerTables.DatePicker.words),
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
                                        let defModel = try XCTUnwrap(NvDatePickerModel.decode(reader: reader, node: 1))
                                        XCTAssertEqual(defModel.value, 0)
                                        XCTAssertTrue(defModel.isShowingPlaceholder)
                                        XCTAssertFalse(defModel.disabled)

                                        let model = try XCTUnwrap(NvDatePickerModel.decode(reader: reader, node: 2))
                                        XCTAssertEqual(model.value, 20261207)
                                        XCTAssertEqual(model.min, 20260101)
                                        XCTAssertEqual(model.max, 20261231)
                                        XCTAssertEqual(model.displayText, "2026-12-07")
                                        XCTAssertEqual(model.placeholder, "Pick date")
                                        XCTAssertEqual(model.label, "Birthday")
                                        XCTAssertTrue(model.disabled)
                                        XCTAssertEqual(model.tint, tint)
                                        XCTAssertNil(NvDatePickerModel.decode(reader: reader, node: 3))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        XCTAssertEqual(NvDatePickerModel.defaultWidthPx, 160)
        XCTAssertEqual(NvDatePickerModel.defaultHeightPx, 36)
        XCTAssertEqual(NvDatePickerModel.minWidthPx, 100)
        XCTAssertEqual(NvDatePickerModel.cornerRadiusPx, 6)
        XCTAssertEqual(NvDatePickerModel.paddingXPx, 10)
        XCTAssertEqual(NvDatePickerModel.iconSizePx, 16)
        XCTAssertEqual(NvDatePickerModel.defaultTintColor, Rgba(r: 0x25, g: 0x63, b: 0xEB, a: 0xFF))
        XCTAssertEqual(NvDatePickerModel.disabledAlpha, 0.5, accuracy: 1e-6)
        XCTAssertEqual(NvDatePickerModel.defaultBgColor(dark: false), NvDatePickerModel.defaultBgColor)
        XCTAssertEqual(NvDatePickerModel.defaultBgColor(dark: true), NvDatePickerModel.defaultDarkBgColor)
        XCTAssertNotEqual(NvDatePickerModel.defaultBgColor(dark: false), NvDatePickerModel.defaultBgColor(dark: true))
        XCTAssertEqual(NvDatePickerModel.defaultBorderColor(dark: true), NvDatePickerModel.defaultDarkBorderColor)
        XCTAssertNotEqual(NvDatePickerModel.defaultBorderColor(dark: false), NvDatePickerModel.defaultBorderColor(dark: true))
        XCTAssertEqual(NvDatePickerModel.defaultTextColor(dark: true), NvDatePickerModel.defaultDarkTextColor)
        XCTAssertNotEqual(NvDatePickerModel.defaultTextColor(dark: false), NvDatePickerModel.defaultTextColor(dark: true))
        XCTAssertEqual(NvDatePickerModel.defaultPlaceholderColor(dark: true), NvDatePickerModel.defaultDarkPlaceholderColor)
        XCTAssertNotEqual(NvDatePickerModel.defaultPlaceholderColor(dark: false), NvDatePickerModel.defaultPlaceholderColor(dark: true))
    }

    #if canImport(SwiftUI)
    @MainActor
    func testDisplayViewClampsAndHandles1582GapWithoutCrashing() throws {
        final class Box: @unchecked Sendable { var values: [Int32] = [] }
        let emitted = Box()
        let model = NvDatePickerModel(value: 20260615, min: 20260601, max: 20260630)
        let view = NvDatePickerDisplayView(model: model, onChange: { emitted.values.append($0) })
        XCTAssertEqual(NvDatePickerModel.packed(from: model.displayDate()), 20260615)

        let outOfRange = try XCTUnwrap(NvDatePickerModel.date(fromPacked: 20260801))
        view.dispatchDateChange(outOfRange)
        XCTAssertEqual(emitted.values, [20260630])

        // 1582 Julian–Gregorian cutover gap: `minDate` can compare > `maxDate` in Foundation Gregorian;
        // `NvDatePickerDisplayView` must guard `lo <= hi` instead of trapping `ClosedRange`.
        let gapModel = NvDatePickerModel(value: 15821015, min: 15821010, max: 15821015)
        let gapView = NvDatePickerDisplayView(model: gapModel)
        let renderer = ImageRenderer(content: gapView.frame(width: 160, height: 36))
        renderer.scale = 1
        XCTAssertNotNil(renderer.cgImage)
    }
    #endif
}
