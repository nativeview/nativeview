import CNvAbi
import CoreGraphics
import NativeViewHost
import SwiftUI
import XCTest
@testable import NativeViewSwiftUI

final class SwiftUIFontVariationsWideColorTests: XCTestCase {
    func testTypographyEngineFontVariationsAndWideColors() {
        let wghtLight = NativeViewHost.NvFontVariationAxis(tag: "wght", value: 300)!
        let wghtBold = NativeViewHost.NvFontVariationAxis(tag: "wght", value: 750)!
        let f1 = NvTypographyEngine.shared.font(size: 16, weight: 400, italic: false, variations: [wghtLight])
        let f2 = NvTypographyEngine.shared.font(size: 16, weight: 400, italic: false, variations: [wghtBold])
        XCTAssertNotNil(f1)
        XCTAssertNotNil(f2)
        XCTAssertFalse(f1 === f2)

        let p3 = NvWideColor(r: 1.0, g: 0.1, b: 0.0, a: 0.9, space: .displayP3)
        XCTAssertNotNil(NvSceneRenderer.wideColor(p3))
        let cgP3 = NvTypographyEngine.cgColor(from: p3)
        XCTAssertEqual(cgP3?.colorSpace?.name, CGColorSpace.displayP3)

        let rec = NvWideColor(r: 0.0, g: 1.0, b: 0.0, a: 1.0, space: .rec2020)
        XCTAssertNotNil(NvSceneRenderer.wideColor(rec))
        XCTAssertEqual(NvTypographyEngine.cgColor(from: rec)?.colorSpace?.name, CGColorSpace.itur_2020)

        let transparent = NvWideColor(r: 1.0, g: 0.0, b: 0.0, a: 0.0, space: .displayP3)
        XCTAssertNil(NvSceneRenderer.wideColor(transparent))
    }

    func testParagraphRunTypographySpecExtractsPerRunVariations() {
        let wghtTag: UInt32 = 0x7767_6874
        let axes = [
            NativeViewHost.NvFontVariationAxis(tag: "wght", value: 250)!,
            NativeViewHost.NvFontVariationAxis(tag: "wght", value: 850)!,
        ]
        var cAxes = axes.map { CNvAbi.NvFontVariationAxis(tag: $0.tagBeU32, value: $0.value) }
        var r0 = NvTextRun()
        r0.font_size = 18; r0.font_weight = 400; r0.font_var_off = 0; r0.font_var_len = 1
        var r1 = NvTextRun()
        r1.font_size = 18; r1.font_weight = 400; r1.font_var_off = 1; r1.font_var_len = 1
        var r2 = NvTextRun()
        r2.font_size = 18; r2.font_weight = 400; r2.font_var_off = 0; r2.font_var_len = 0
        cAxes.withUnsafeMutableBufferPointer { abuf in
            var p = NvTextParagraphView()
            p.variations = UnsafePointer(abuf.baseAddress)
            p.variation_count = UInt32(abuf.count)
            let s0 = NvTypographySpec(paragraph: p, run: r0)
            let s1 = NvTypographySpec(paragraph: p, run: r1)
            let s2 = NvTypographySpec(paragraph: p, run: r2)
            XCTAssertEqual(s0.fontVariations, [NativeViewHost.NvFontVariationAxis(tagBeU32: wghtTag, value: 250)])
            XCTAssertEqual(s1.fontVariations, [NativeViewHost.NvFontVariationAxis(tagBeU32: wghtTag, value: 850)])
            XCTAssertTrue(s2.fontVariations.isEmpty)
        }
    }
}
