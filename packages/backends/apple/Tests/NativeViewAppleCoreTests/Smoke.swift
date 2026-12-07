import NativeViewAppleCore
import XCTest

final class NvAppleCoreSmokeTests: XCTestCase {
    func testCoreTextWrapAndFontResolution() {
        XCTAssertEqual(nv_apple_text_wrap_resolve(0, 0, 0), NV_APPLE_TEXT_WRAP_WORD)
        XCTAssertEqual(nv_apple_text_wrap_resolve(1, 0, 0), NV_APPLE_TEXT_WRAP_NONE)
        XCTAssertEqual(nv_apple_text_wrap_min_content(NV_APPLE_TEXT_WRAP_WORD), NV_APPLE_TEXT_WRAP_WORD)
        let font = nv_apple_text_copy_font(16.0, 600, false, nil, 0)
        XCTAssertNotNil(font)
    }

    func testFontVariationsAndWideCGColor() {
        nv_apple_text_clear_font_cache()
        let wghtTag: UInt32 = 0x7767_6874 // 'wght'
        var lightAxis = NvAppleFontVariationAxis(tag_be_u32: wghtTag, value: 250.0)
        var heavyAxis = NvAppleFontVariationAxis(tag_be_u32: wghtTag, value: 850.0)
        let fLight = withUnsafePointer(to: &lightAxis) {
            nv_apple_text_copy_font_with_variations(18.0, 400, false, nil, 0, $0, 1)
        }
        let fHeavy = withUnsafePointer(to: &heavyAxis) {
            nv_apple_text_copy_font_with_variations(18.0, 400, false, nil, 0, $0, 1)
        }
        XCTAssertNotNil(fLight)
        XCTAssertNotNil(fHeavy)
        // Different axis values must not collide in the font cache.
        XCTAssertFalse(fLight === fHeavy)

        // SDR spaces preserve [0, 1] components; extended linear spaces preserve HDR > 1.0.
        for space: UInt8 in 0...4 {
            let r: Float = space >= 3 ? 1.5 : 0.9
            let cg = nv_apple_cgcolor_from_wide(space, r, 0.25, 0.0, 0.8)
            XCTAssertNotNil(cg)
            if let comps = cg?.components, comps.count >= 4 {
                XCTAssertEqual(comps[0], CGFloat(r), accuracy: 1e-4)
                XCTAssertEqual(comps[3], 0.8, accuracy: 1e-4)
            }
        }
        let p3 = nv_apple_cgcolor_from_wide(1, 1.0, 0.0, 0.0, 1.0)
        XCTAssertEqual(p3?.colorSpace?.name, CGColorSpace.displayP3)
        let linSrgb = nv_apple_cgcolor_from_wide(3, 2.0, 1.0, 0.5, 1.0)
        XCTAssertEqual(linSrgb?.colorSpace?.name, CGColorSpace.extendedLinearSRGB)
        let linP3 = nv_apple_cgcolor_from_wide(4, 2.0, 1.0, 0.5, 1.0)
        XCTAssertEqual(linP3?.colorSpace?.name, CGColorSpace.extendedLinearDisplayP3)
    }
}
