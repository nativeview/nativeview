import CNvAbi
import CoreGraphics
import NativeViewHost
import SwiftUI
import XCTest
@testable import NativeViewWatchOS

final class SwiftUIFontVariationsWideColorTests: XCTestCase {
    func testTypographyEngineFontVariationsAndWideColors() {
        let wghtLight = NvOpenTypeSetting(tag: "wght", value: 300)!
        let wghtBold = NvOpenTypeSetting(tag: "wght", value: 750)!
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
            NvOpenTypeSetting(tag: "wght", value: 250)!,
            NvOpenTypeSetting(tag: "wght", value: 850)!,
            NvOpenTypeSetting(tag: "tnum", value: 1)!,
        ]
        var cAxes = axes.map { CNvAbi.NvFontSetting(tag: $0.tagBeU32, value: $0.value) }
        var r0 = NvTextRun()
        r0.font_size = 18; r0.font_weight = 400; r0.font_var_off = 0; r0.font_var_len = 1
        var r1 = NvTextRun()
        r1.font_size = 18; r1.font_weight = 400; r1.font_var_off = 1; r1.font_var_len = 1
        var r2 = NvTextRun()
        r2.font_size = 18; r2.font_weight = 400; r2.font_var_off = 0; r2.font_var_len = 0
        r2.font_feat_off = 2; r2.font_feat_len = 1; r2.baseline_shift = 4.8
        cAxes.withUnsafeMutableBufferPointer { abuf in
            var p = NvTextParagraphView()
            p.font_settings = UnsafePointer(abuf.baseAddress)
            p.font_setting_count = UInt32(abuf.count)
            let s0 = NvTypographySpec(paragraph: p, run: r0)
            let s1 = NvTypographySpec(paragraph: p, run: r1)
            let s2 = NvTypographySpec(paragraph: p, run: r2)
            XCTAssertEqual(s0.fontVariations, [NvOpenTypeSetting(tagBeU32: wghtTag, value: 250)])
            XCTAssertEqual(s1.fontVariations, [NvOpenTypeSetting(tagBeU32: wghtTag, value: 850)])
            XCTAssertTrue(s2.fontVariations.isEmpty)
            XCTAssertTrue(s0.fontFeatures.isEmpty)
            XCTAssertEqual(s2.fontFeatures, [NvOpenTypeSetting(tag: "tnum", value: 1)!])
            XCTAssertEqual(s2.baselineShift, 4.8, accuracy: 1e-5)
            // The spec reaches CoreText: tabular digits all advance alike, shifted runs carry the offset.
            let digits = ["1111", "0000"].map {
                NvTypographyEngine.shared.measure(text: $0, spec: s2, maxWidth: .infinity).width
            }
            XCTAssertEqual(digits[0], digits[1], accuracy: 0.01)
        }
    }

    func testFontFeaturesKeyTheFontCache() {
        let plain = NvTypographyEngine.shared.font(size: 30, weight: 400, italic: false)
        let tabular = NvTypographyEngine.shared.font(
            size: 30, weight: 400, italic: false, features: [NvOpenTypeSetting(tag: "tnum", value: 1)!]
        )
        XCTAssertNotNil(plain)
        XCTAssertNotNil(tabular)
        XCTAssertFalse(plain === tabular)
        func width(_ font: CTFont?, _ text: String) -> Double {
            guard let font else { return -1 }
            return CTLineGetTypographicBounds(CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: [.font: font])), nil, nil, nil)
        }
        XCTAssertNotEqual(width(plain, "1111"), width(plain, "0000"), accuracy: 1.0)
        XCTAssertEqual(width(tabular, "1111"), width(tabular, "0000"), accuracy: 0.01)
    }
}
