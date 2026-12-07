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

    func testPerRunParagraphVariationsAndMeasurement() {
        nv_apple_text_clear_font_cache()
        let text = "LightHeavyReset"
        let bytes = Array(text.utf8)
        let wghtTag: UInt32 = 0x7767_6874 // 'wght'
        let axes = [
            NvAppleFontVariationAxis(tag_be_u32: wghtTag, value: 200.0),
            NvAppleFontVariationAxis(tag_be_u32: wghtTag, value: 850.0),
        ]
        var runs = [
            NvAppleTextRun(text_off: 0, text_len: 5, node_id: 1, color: 0xFF00_0000, background: 0,
                           font_size: 18, letter_spacing: 0, line_height: 0, font_family_off: 0, font_family_len: 0,
                           font_weight: 400, line_height_unit: 0, font_style: 0, text_decoration: 0, vertical_align: 0,
                           run_flags: 0, _reserved: 0, font_variations: 1, font_var_off: 0, font_var_len: 1),
            NvAppleTextRun(text_off: 5, text_len: 5, node_id: 2, color: 0xFF00_0000, background: 0,
                           font_size: 18, letter_spacing: 0, line_height: 0, font_family_off: 0, font_family_len: 0,
                           font_weight: 400, line_height_unit: 0, font_style: 0, text_decoration: 0, vertical_align: 0,
                           run_flags: 0, _reserved: 0, font_variations: 2, font_var_off: 1, font_var_len: 1),
            NvAppleTextRun(text_off: 10, text_len: 5, node_id: 3, color: 0xFF00_0000, background: 0,
                           font_size: 18, letter_spacing: 0, line_height: 0, font_family_off: 0, font_family_len: 0,
                           font_weight: 400, line_height_unit: 0, font_style: 0, text_decoration: 0, vertical_align: 0,
                           run_flags: 0, _reserved: 0, font_variations: 0, font_var_off: 0, font_var_len: 0),
        ]
        bytes.withUnsafeBufferPointer { tbuf in
            axes.withUnsafeBufferPointer { abuf in
                runs.withUnsafeMutableBufferPointer { rbuf in
                    var para = NvAppleTextParagraph(
                        max_lines: 0, run_count: 3, text_align: 0, white_space: 0, word_break: 0, overflow_wrap: 0,
                        base_direction: 0, flags: 0, _reserved: 0,
                        text: NvAppleStrSlice(ptr: tbuf.baseAddress, len: tbuf.count),
                        font_families_slab: NvAppleStrSlice(ptr: nil, len: 0),
                        runs: rbuf.baseAddress,
                        variations: abuf.baseAddress,
                        variation_count: UInt32(abuf.count),
                        _var_pad: 0
                    )
                    let attr = nv_apple_text_ns_paragraph(&para, false, true, nil, nil)
                    XCTAssertEqual(attr.length, 15)
                    let f0 = attr.attribute(.font, at: 0, effectiveRange: nil) as AnyObject?
                    let f1 = attr.attribute(.font, at: 5, effectiveRange: nil) as AnyObject?
                    let f2 = attr.attribute(.font, at: 10, effectiveRange: nil) as AnyObject?
                    XCTAssertNotNil(f0)
                    XCTAssertNotNil(f1)
                    XCTAssertNotNil(f2)
                    XCTAssertFalse(f0 === f1, "run 0 and run 1 must resolve distinct varied fonts")
                    XCTAssertFalse(f1 === f2, "run 2 reset must not inherit run 1 variation")
                    var w: Float = 0, h: Float = 0
                    nv_apple_text_ct_measure_paragraph(&para, Float.infinity, &w, &h)
                    XCTAssertGreaterThan(w, 0)
                    XCTAssertGreaterThan(h, 0)
                }
            }
        }
    }
}
