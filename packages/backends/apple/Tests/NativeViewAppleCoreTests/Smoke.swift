import CNvAbi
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

    /// `tnum` through `kCTFontFeatureSettingsAttribute` gives every digit of the system font the
    /// same advance (its default digits are proportional), and features key the font cache.
    func testTabularFiguresEqualizeDigitAdvances() {
        nv_apple_text_clear_font_cache()
        var tnum = NvFontSetting(tag: 0x746E_756D, value: 1.0) // 'tnum'
        func width(_ text: String, tabular: Bool) -> CGFloat {
            let font = withUnsafePointer(to: &tnum) { p -> CTFont? in
                let settings = NvAppleFontSettings(axes: nil, axis_count: 0, features: tabular ? p : nil, feature_count: tabular ? 1 : 0)
                return nv_apple_text_copy_font_with_settings(40.0, 400, false, nil, 0, settings)
            }
            guard let font else { return -1 }
            let line = CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: [.font: font]))
            return CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
        }
        XCTAssertGreaterThan(abs(width("1111111111", tabular: false) - width("0000000000", tabular: false)), 4.0)
        XCTAssertEqual(width("1111111111", tabular: true), width("0000000000", tabular: true), accuracy: 0.01)
        XCTAssertEqual(width("8181818181", tabular: true), width("0000000000", tabular: true), accuracy: 0.01)
    }

    func testFontVariationsAndWideCGColor() {
        nv_apple_text_clear_font_cache()
        let wghtTag: UInt32 = 0x7767_6874 // 'wght'
        var lightAxis = NvFontSetting(tag: wghtTag, value: 250.0)
        var heavyAxis = NvFontSetting(tag: wghtTag, value: 850.0)
        let fLight = withUnsafePointer(to: &lightAxis) {
            nv_apple_text_copy_font_with_settings(18.0, 400, false, nil, 0, NvAppleFontSettings(axes: $0, axis_count: 1, features: nil, feature_count: 0))
        }
        let fHeavy = withUnsafePointer(to: &heavyAxis) {
            nv_apple_text_copy_font_with_settings(18.0, 400, false, nil, 0, NvAppleFontSettings(axes: $0, axis_count: 1, features: nil, feature_count: 0))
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
            NvFontSetting(tag: wghtTag, value: 200.0),
            NvFontSetting(tag: wghtTag, value: 850.0),
        ]
        func run(_ off: UInt32, node: UInt32, fv: UInt32, varOff: UInt16, varLen: UInt16, shift: Float = 0) -> NvTextRun {
            var r = NvTextRun()
            r.text_off = off
            r.text_len = 5
            r.node_id = node
            r.color = 0xFF00_0000
            r.font_size = 18
            r.font_weight = 400
            r.font_variations = fv
            r.font_var_off = varOff
            r.font_var_len = varLen
            r.baseline_shift = shift
            return r
        }
        var runs = [
            run(0, node: 1, fv: 1, varOff: 0, varLen: 1),
            run(5, node: 2, fv: 2, varOff: 1, varLen: 1),
            run(10, node: 3, fv: 0, varOff: 0, varLen: 0, shift: 5.4),
        ]
        bytes.withUnsafeBufferPointer { tbuf in
            axes.withUnsafeBufferPointer { abuf in
                runs.withUnsafeMutableBufferPointer { rbuf in
                    var para = NvTextParagraphView(
                        max_lines: 0, run_count: 3, text_align: 0, white_space: 0, word_break: 0, overflow_wrap: 0,
                        base_direction: 0, flags: 0, text_wrap: 0, _reserved: 0,
                        text: NvStrSlice(ptr: tbuf.baseAddress, len: tbuf.count),
                        font_families_slab: NvStrSlice(ptr: nil, len: 0),
                        runs: rbuf.baseAddress,
                        font_settings: abuf.baseAddress,
                        font_setting_count: UInt32(abuf.count),
                        _pad: 0
                    )
                    let attr = nv_apple_text_ns_paragraph(&para, false, true, nil, nil)
                    XCTAssertEqual(attr.length, 15)
                    let f0 = attr.attribute(.font, at: 0, effectiveRange: nil) as AnyObject?
                    let f1 = attr.attribute(.font, at: 5, effectiveRange: nil) as AnyObject?
                    let f2 = attr.attribute(.font, at: 10, effectiveRange: nil) as AnyObject?
                    XCTAssertNotNil(f0)
                    XCTAssertNotNil(f1)
                    XCTAssertNotNil(f2)
                    // Core's baseline shift becomes the run's baseline offset; unshifted runs carry none.
                    XCTAssertEqual(attr.attribute(.baselineOffset, at: 10, effectiveRange: nil) as? Double ?? 0, 5.4, accuracy: 1e-4)
                    XCTAssertNil(attr.attribute(.baselineOffset, at: 0, effectiveRange: nil))
                    XCTAssertFalse(f0 === f1, "run 0 and run 1 must resolve distinct varied fonts")
                    XCTAssertFalse(f1 === f2, "run 2 reset must not inherit run 1 variation")
                    var w: Float = 0, h: Float = 0
                    nv_apple_text_ct_measure_paragraph(&para, Float.infinity, &w, &h)
                    XCTAssertGreaterThan(w, 0)
                    XCTAssertGreaterThan(h, 0)

                    // Paint-only superscript: raised baseline_shift must not inflate measured line height.
                    var unshiftedRuns = Array(rbuf)
                    unshiftedRuns[2].baseline_shift = 0
                    unshiftedRuns.withUnsafeMutableBufferPointer { ubuf in
                        var plainPara = para
                        plainPara.runs = UnsafePointer(ubuf.baseAddress)
                        var pw: Float = 0, ph: Float = 0
                        nv_apple_text_ct_measure_paragraph(&plainPara, Float.infinity, &pw, &ph)
                        XCTAssertEqual(h, ph, accuracy: 0.01, "raised superscript must keep unshifted line height")
                    }
                }
            }
        }
    }

    func testPlaceholderRunReservesExactBoxViaCTRunDelegate() {
        let bytes = Array("Press \u{FFFC} now".utf8)
        let fffcLen = "\u{FFFC}".utf8.count
        var r0 = NvTextRun(); r0.text_off = 0; r0.text_len = 6; r0.node_id = 1; r0.color = 0xFF00_0000; r0.font_size = 16; r0.font_weight = 400
        var r1 = NvTextRun(); r1.text_off = 6; r1.text_len = UInt32(fffcLen); r1.node_id = 2; r1.font_size = 64; r1.line_height = 24; r1.line_height_unit = 0; r1.run_flags = 1
        var r2 = NvTextRun(); r2.text_off = UInt32(6 + fffcLen); r2.text_len = 4; r2.node_id = 3; r2.color = 0xFF00_0000; r2.font_size = 16; r2.font_weight = 400
        var runs = [r0, r1, r2]
        bytes.withUnsafeBufferPointer { tbuf in
            runs.withUnsafeMutableBufferPointer { rbuf in
                var para = NvTextParagraphView(
                    max_lines: 0, run_count: 3, text_align: 0, white_space: 0, word_break: 0, overflow_wrap: 0,
                    base_direction: 0, flags: 8, text_wrap: 0, _reserved: 0,
                    text: NvStrSlice(ptr: tbuf.baseAddress, len: tbuf.count),
                    font_families_slab: NvStrSlice(ptr: nil, len: 0),
                    runs: rbuf.baseAddress, font_settings: nil, font_setting_count: 0, _pad: 0
                )
                let attr = nv_apple_text_ns_paragraph(&para, false, true, nil, nil)
                XCTAssertNotNil(attr.attribute(NSAttributedString.Key("nv.text.placeholder"), at: 6, effectiveRange: nil))
                XCTAssertNotNil(attr.attribute(NSAttributedString.Key(kCTRunDelegateAttributeName as String), at: 6, effectiveRange: nil))
                var w: Float = 0, h: Float = 0
                nv_apple_text_ct_measure_paragraph(&para, Float.infinity, &w, &h)
                XCTAssertGreaterThanOrEqual(w, 64.0, "placeholder must reserve at least its 64pt width")
                XCTAssertGreaterThanOrEqual(h, 24.0, "placeholder must reserve at least its 24pt height")
            }
        }
    }

    func testDockedSheetSpiProbeAndDynamicSubclass() {
        #if os(iOS) && !NV_PRIVATE_APIS_STRIPPED
        XCTAssertTrue(
            nv_apple_docked_sheet_spi_available(),
            "_UISheetAnimationController SPI probe must succeed on iOS Simulator"
        )
        let exp = expectation(description: "animationEnded hook invoked on dynamic subclass")
        let animator = nv_apple_make_docked_sheet_animator(
            CGRect(x: 20, y: 760, width: 350, height: 52),
            true,
            {},
            { _ in },
            { completed in
                XCTAssertTrue(completed)
                exp.fulfill()
            }
        )
        XCTAssertNotNil(animator, "dynamic _UISheetAnimationController subclass must instantiate")
        animator?.animationEnded?(true)
        wait(for: [exp], timeout: 2.0)
        #else
        XCTAssertFalse(
            nv_apple_docked_sheet_spi_available(),
            "macOS / non-iOS / public-only builds must report docked sheet SPI unavailable"
        )
        #endif
    }
}
