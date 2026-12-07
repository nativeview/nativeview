import CoreGraphics
import NativeViewHost
import SwiftUI
import XCTest
@testable import NativeViewSwiftUI

final class SwiftUIFontVariationsWideColorTests: XCTestCase {
    func testTypographyEngineFontVariationsAndWideColors() {
        let wghtLight = NvFontVariationAxis(tag: "wght", value: 300)!
        let wghtBold = NvFontVariationAxis(tag: "wght", value: 750)!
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
}
