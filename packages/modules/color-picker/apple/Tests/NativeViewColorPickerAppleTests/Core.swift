import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostTestSupport
import XCTest
@testable import NativeViewColorPickerApple
#if canImport(SwiftUI)
import SwiftUI
#endif

final class NativeViewColorPickerAppleTests: XCTestCase {
    func testSrgbRoundtripDisplayP3ConversionAndHexCodec() throws {
        let sample = Rgba(r: 0x25, g: 0x63, b: 0xEB, a: 0x80)
        XCTAssertEqual(NvColorPickerModel.formatHex(sample, includeAlpha: false), "#2563eb")
        XCTAssertEqual(NvColorPickerModel.formatHex(sample, includeAlpha: true), "#2563eb80")
        XCTAssertEqual(NvColorPickerModel.parseHexColor("#2563eb"), Rgba(r: 0x25, g: 0x63, b: 0xEB, a: 0xFF))
        XCTAssertEqual(NvColorPickerModel.parseHexColor(" #2563EB80 "), sample)
        XCTAssertEqual(NvColorPickerModel.parseHexColor("#f0a"), Rgba(r: 0xFF, g: 0x00, b: 0xAA, a: 0xFF))
        XCTAssertEqual(NvColorPickerModel.parseHexColor("#f0a8"), Rgba(r: 0xFF, g: 0x00, b: 0xAA, a: 0x88))
        XCTAssertNil(NvColorPickerModel.parseHexColor("2563eb"))
        XCTAssertNil(NvColorPickerModel.parseHexColor("#12345"))
        XCTAssertNil(NvColorPickerModel.parseHexColor("#zzzzzz"))

        // Exact sRGB CGColor roundtrip with and without alpha.
        let cg = NvColorPickerModel.makeSrgbCGColor(sample)
        XCTAssertEqual(NvColorPickerModel.srgbRgba(from: cg, supportsAlpha: true), sample)
        XCTAssertEqual(NvColorPickerModel.srgbRgba(from: cg, supportsAlpha: false), Rgba(r: 0x25, g: 0x63, b: 0xEB, a: 0xFF))

        // Display-P3 -> sRGB conversion clamps/converts cleanly instead of reading raw P3 channels.
        let p3Space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.displayP3))
        let p3CG = try XCTUnwrap(CGColor(colorSpace: p3Space, components: [0.8, 0.2, 0.4, 0.5]))
        let converted = try XCTUnwrap(NvColorPickerModel.srgbRgba(from: p3CG, supportsAlpha: true))
        XCTAssertEqual(converted.a, 128)
        XCTAssertGreaterThan(converted.r, 200)
        let opaqueConverted = try XCTUnwrap(NvColorPickerModel.srgbRgba(from: p3CG, supportsAlpha: false))
        XCTAssertEqual(opaqueConverted.a, 255)
        // Out-of-gamut Display-P3 primary red [1.0, 0.0, 0.0, 1.0] clamps cleanly into sRGB [0, 255].
        let p3RedCG = try XCTUnwrap(CGColor(colorSpace: p3Space, components: [1.0, 0.0, 0.0, 1.0]))
        let clampedP3Red = try XCTUnwrap(NvColorPickerModel.srgbRgba(from: p3RedCG, supportsAlpha: true))
        XCTAssertEqual(clampedP3Red.r, 255)
        XCTAssertEqual(clampedP3Red.g, 0)
        XCTAssertEqual(clampedP3Red.b, 0)
        XCTAssertEqual(clampedP3Red.a, 255)

        // Grayscale CGColor converts cleanly with R == G == B and respects supportsAlpha.
        let graySpace = CGColorSpaceCreateDeviceGray()
        let grayCG = try XCTUnwrap(CGColor(colorSpace: graySpace, components: [0.5, 0.5]))
        let grayAlpha = try XCTUnwrap(NvColorPickerModel.srgbRgba(from: grayCG, supportsAlpha: true))
        XCTAssertEqual(grayAlpha.r, grayAlpha.g)
        XCTAssertEqual(grayAlpha.g, grayAlpha.b)
        XCTAssertGreaterThan(grayAlpha.r, 90)
        XCTAssertLessThan(grayAlpha.r, 170)
        XCTAssertEqual(grayAlpha.a, 128)
        let grayOpaque = try XCTUnwrap(NvColorPickerModel.srgbRgba(from: grayCG, supportsAlpha: false))
        XCTAssertEqual(grayOpaque.r, grayAlpha.r)
        XCTAssertEqual(grayOpaque.a, 255)
    }

    func testDecodeColorPickerTableWordsAndPolicy() throws {
        let schema = Key64(0xC010_0001)
        let textBytes = Array("Fill color".utf8)
        let value = Rgba(r: 0x25, g: 0x63, b: 0xEB, a: 0x80)
        let tint = Rgba(r: 0x10, g: 0xB9, b: 0x81, a: 0xFF)
        let slot: UInt32 = 12

        var nodeRows = [StubNodeRow](repeating: StubNodeRow(), count: 4)
        for i in 1...3 {
            nodeRows[i].flags = nodeRowFlagLive
            if i <= 2 { nodeRows[i].table_set.0 = UInt32(1) << slot }
        }
        let rects = [StubLayoutRect](repeating: StubLayoutRect(), count: nodeRows.count)

        var customRow = NvColorPickerTables.ColorPicker.defaults
        customRow[Int(NvColorPickerTables.ColorPicker.value.word)] = value.packed
        // supportsAlpha (bit 0) = 1, disabled (bit 1) = 1 -> 0b11
        customRow[Int(NvColorPickerTables.ColorPicker.supportsAlpha.word)] = 0b11
        customRow[Int(NvColorPickerTables.ColorPicker.label.word)] = 0
        customRow[Int(NvColorPickerTables.ColorPicker.label.word) + 1] = UInt32(textBytes.count)
        customRow[Int(NvColorPickerTables.ColorPicker.tint.word)] = 1
        customRow[Int(NvColorPickerTables.ColorPicker.tint.valWord)] = tint.packed

        var tableWords: [UInt32] = []
        tableWords.append(contentsOf: NvColorPickerTables.ColorPicker.defaults)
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
                                        key_lo: NvColorPickerTables.ColorPicker.key.lo,
                                        key_hi: NvColorPickerTables.ColorPicker.key.hi,
                                        slot: slot,
                                        words: UInt32(NvColorPickerTables.ColorPicker.words),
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
                                        let defModel = try XCTUnwrap(NvColorPickerModel.decode(reader: reader, node: 1))
                                        XCTAssertEqual(defModel.value, Rgba(r: 0, g: 0, b: 0, a: 255))
                                        XCTAssertFalse(defModel.supportsAlpha)
                                        XCTAssertFalse(defModel.disabled)
                                        XCTAssertEqual(defModel.hexString, "#000000")

                                        let model = try XCTUnwrap(NvColorPickerModel.decode(reader: reader, node: 2))
                                        XCTAssertEqual(model.value, value)
                                        XCTAssertTrue(model.supportsAlpha)
                                        XCTAssertTrue(model.disabled)
                                        XCTAssertEqual(model.label, "Fill color")
                                        XCTAssertEqual(model.hexString, "#2563eb80")
                                        XCTAssertEqual(model.tint, tint)
                                        XCTAssertNil(NvColorPickerModel.decode(reader: reader, node: 3))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        XCTAssertEqual(NvColorPickerPolicy.colorPickerDefaultWidthPx, 44)
        XCTAssertEqual(NvColorPickerPolicy.colorPickerDefaultHeightPx, 32)
        XCTAssertEqual(NvColorPickerModel.disabledAlpha, 0.5, accuracy: 1e-6)
        XCTAssertNotEqual(NvColorPickerModel.defaultSurfaceColor(dark: false), NvColorPickerModel.defaultSurfaceColor(dark: true))
    }

    #if canImport(SwiftUI)
    @MainActor
    func testDisplayViewClampsAlphaAndRendersCleanly() {
        final class Box: @unchecked Sendable { var changes: [Rgba] = []; var commits: [Rgba] = [] }
        let box = Box()
        let model = NvColorPickerModel(value: Rgba(r: 0x25, g: 0x63, b: 0xEB, a: 0xFF), supportsAlpha: false)
        let view = NvColorPickerDisplayView(
            model: model,
            onChange: { box.changes.append($0) },
            onCommit: { box.commits.append($0) }
        )
        let semi = NvColorPickerModel.makeSrgbCGColor(Rgba(r: 0x10, g: 0xB9, b: 0x81, a: 0x40))
        view.dispatchColorChange(semi)
        XCTAssertEqual(box.changes, [Rgba(r: 0x10, g: 0xB9, b: 0x81, a: 0xFF)])
        XCTAssertEqual(box.commits, [Rgba(r: 0x10, g: 0xB9, b: 0x81, a: 0xFF)])
        let renderer = ImageRenderer(content: view.frame(width: 44, height: 32))
        renderer.scale = 1
        XCTAssertNotNil(renderer.cgImage)
    }
    #endif
}
