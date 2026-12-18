import Foundation
import NativeViewHost
import NativeViewHostTestSupport
import XCTest
@testable import NativeViewCheckboxApple
#if canImport(SwiftUI)
import SwiftUI
#endif

final class NativeViewCheckboxAppleTests: XCTestCase {
    func testDecodeCheckboxTriStateAndPolicyConstants() throws {
        let schema = Key64(0xC4EC_B001)
        let textBytes = Array("Accept termsSelect all".utf8)
        let tint = Rgba(r: 16, g: 185, b: 129, a: 255)
        let slot: UInt32 = 7

        var nodeRows = [StubNodeRow](repeating: StubNodeRow(), count: 5)
        for i in 1...4 {
            nodeRows[i].flags = nodeRowFlagLive
            if i <= 3 { nodeRows[i].table_set.0 = UInt32(1) << slot }
        }
        let rects = [StubLayoutRect](repeating: StubLayoutRect(), count: nodeRows.count)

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
