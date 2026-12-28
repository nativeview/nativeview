import CoreGraphics
import Foundation
import NativeViewAppleCore
import NativeViewAppleSurface
import QuartzCore
import XCTest

#if canImport(AppKit)
import AppKit
private typealias TestColor = NSColor
private typealias TestFont = NSFont
#elseif canImport(UIKit)
import UIKit
private typealias TestColor = UIColor
private typealias TestFont = UIFont
#endif

final class Batch7fFastPathsTests: XCTestCase {
    func testMonotonicUptimeNsIsPositiveAndNonDecreasing() {
        let t0 = nv_apple_monotonic_uptime_ns()
        let t1 = nv_apple_monotonic_uptime_ns()
        XCTAssertGreaterThan(t0, 0)
        XCTAssertGreaterThanOrEqual(t1, t0)
    }

    func testPrivateSpiGatesRespectCompileAndRuntimeOptOut() {
        #if NV_PRIVATE_APIS_STRIPPED
        XCTAssertFalse(nv_apple_ca_filter_spi_available())
        XCTAssertFalse(nv_apple_backdrop_layer_spi_available())
        XCTAssertFalse(nv_apple_portal_view_spi_available())
        XCTAssertFalse(nv_apple_ca_filter_supports_type("colorSaturate"))
        XCTAssertNil(nv_apple_make_ca_filter("gaussianBlur"))
        XCTAssertNil(nv_apple_make_ca_filter_color_saturate(1.5))
        XCTAssertNil(nv_apple_make_backdrop_layer("test"))
        #else
        let prev = getenv("NV_ALLOW_PRIVATE_APIS").map { String(cString: $0) }
        defer {
            if let prev {
                setenv("NV_ALLOW_PRIVATE_APIS", prev, 1)
            } else {
                unsetenv("NV_ALLOW_PRIVATE_APIS")
            }
        }

        setenv("NV_ALLOW_PRIVATE_APIS", "0", 1)
        XCTAssertFalse(nv_apple_ca_filter_spi_available())
        XCTAssertFalse(nv_apple_backdrop_layer_spi_available())
        XCTAssertFalse(nv_apple_portal_view_spi_available())
        XCTAssertNil(nv_apple_make_ca_filter("gaussianBlur"))
        XCTAssertNil(nv_apple_make_ca_filter_color_saturate(1.2))
        XCTAssertNil(nv_apple_make_backdrop_layer("test"))

        unsetenv("NV_ALLOW_PRIVATE_APIS")
        if nv_apple_ca_filter_spi_available() {
            XCTAssertNotNil(nv_apple_make_ca_filter("gaussianBlur"))
            if nv_apple_ca_filter_supports_type("colorSaturate") {
                XCTAssertNotNil(nv_apple_make_ca_filter_color_saturate(1.8))
                XCTAssertNil(nv_apple_make_ca_filter_color_saturate(.nan))
                XCTAssertNil(nv_apple_make_ca_filter_color_saturate(.infinity))
            }
            if nv_apple_ca_filter_supports_type("luminanceCurveMap") {
                let vals: [Float] = [0.0, 0.25, 0.75, 1.0]
                let f = vals.withUnsafeBufferPointer {
                    nv_apple_make_ca_filter_luminance_curve_map($0.baseAddress!, 1.0)
                }
                XCTAssertNotNil(f)
                let badVals: [Float] = [0.0, .nan, 0.75, 1.0]
                let badF = badVals.withUnsafeBufferPointer {
                    nv_apple_make_ca_filter_luminance_curve_map($0.baseAddress!, 1.0)
                }
                XCTAssertNil(badF)
                let badAmt = vals.withUnsafeBufferPointer {
                    nv_apple_make_ca_filter_luminance_curve_map($0.baseAddress!, .infinity)
                }
                XCTAssertNil(badAmt)
            }
        }
        if nv_apple_backdrop_layer_spi_available() {
            let bd = nv_apple_make_backdrop_layer("nv.test.backdrop")
            XCTAssertNotNil(bd)
            XCTAssertEqual(bd?.name, "nv.test.backdrop")
        }
        #endif
    }

    func testSingleLineCoreTextCacheIsColorIndependentAndMonochromeRastersUse16BitGrayAlpha() {
        NvAppleSingleLineLineCache.clearSharedCache()
        NvAppleSingleLineLineCache.resetCacheStats()

        let font = TestFont.systemFont(ofSize: 15.0)
        let dark = NSAttributedString(
            string: "Fast label 123",
            attributes: [.font: font, .foregroundColor: TestColor(white: 0.1, alpha: 1.0)]
        )
        let light = NSAttributedString(
            string: "Fast label 123",
            attributes: [.font: font, .foregroundColor: TestColor(white: 0.9, alpha: 1.0)]
        )

        var rgba1: UInt32 = 0
        var rgba2: UInt32 = 0
        let e1 = NvAppleSingleLineLineCache.cachedEntry(forText: dark, width: 300.0, maxLines: 1, outColorRgba: &rgba1)
        let e2 = NvAppleSingleLineLineCache.cachedEntry(forText: light, width: 300.0, maxLines: 1, outColorRgba: &rgba2)
        XCTAssertNotNil(e1)
        XCTAssertNotNil(e2)
        XCTAssertTrue(e1 === e2, "color change must reuse the cached color-independent CTLine entry")
        XCTAssertNotEqual(rgba1, rgba2)

        var hits: UInt64 = 0
        var misses: UInt64 = 0
        var entries: UInt = 0
        NvAppleSingleLineLineCache.getStatsHits(&hits, misses: &misses, entries: &entries)
        XCTAssertEqual(hits, 1)
        XCTAssertEqual(misses, 1)
        XCTAssertEqual(entries, 1)

        // Multi-line text falls back (returns nil).
        let multi = NSAttributedString(string: "Line 1\nLine 2", attributes: [.font: font])
        XCTAssertNil(NvAppleSingleLineLineCache.cachedEntry(forText: multi, width: 300.0, maxLines: 0, outColorRgba: nil))

        // Mixed-BiDi and BiDi override/isolate text declines single-line fast path.
        let mixedBidi = NSAttributedString(string: "Hello שלום", attributes: [.font: font])
        XCTAssertNil(NvAppleSingleLineLineCache.cachedEntry(forText: mixedBidi, width: 300.0, maxLines: 1, outColorRgba: nil))
        let bidiOverride = NSAttributedString(string: "abc\u{202E}def", attributes: [.font: font])
        XCTAssertNil(NvAppleSingleLineLineCache.cachedEntry(forText: bidiOverride, width: 300.0, maxLines: 1, outColorRgba: nil))

        // Shadow, stroke, non-default paragraph indent, and wide-gamut Display P3 decline fast path.
        let shadow = NSShadow()
        shadow.shadowBlurRadius = 2.0
        let shadowed = NSAttributedString(string: "Shadow", attributes: [.font: font, .shadow: shadow])
        XCTAssertNil(NvAppleSingleLineLineCache.cachedEntry(forText: shadowed, width: 300.0, maxLines: 1, outColorRgba: nil))
        let stroked = NSAttributedString(string: "Stroke", attributes: [.font: font, .strokeWidth: NSNumber(value: -2.0)])
        XCTAssertNil(NvAppleSingleLineLineCache.cachedEntry(forText: stroked, width: 300.0, maxLines: 1, outColorRgba: nil))
        let indentedPara = NSMutableParagraphStyle()
        indentedPara.firstLineHeadIndent = 12.0
        let indented = NSAttributedString(string: "Indented", attributes: [.font: font, .paragraphStyle: indentedPara])
        XCTAssertNil(NvAppleSingleLineLineCache.cachedEntry(forText: indented, width: 300.0, maxLines: 1, outColorRgba: nil))
        #if canImport(AppKit)
        let p3Red = NSColor(displayP3Red: 1.0, green: 0.0, blue: 0.0, alpha: 1.0)
        #else
        let p3Red = UIColor(displayP3Red: 1.0, green: 0.0, blue: 0.0, alpha: 1.0)
        #endif
        let wideGamut = NSAttributedString(string: "P3", attributes: [.font: font, .foregroundColor: p3Red])
        XCTAssertNil(NvAppleSingleLineLineCache.cachedEntry(forText: wideGamut, width: 300.0, maxLines: 1, outColorRgba: nil))

        // Narrow width forcing wrap falls back (returns nil).
        XCTAssertNil(NvAppleSingleLineLineCache.cachedEntry(forText: dark, width: 10.0, maxLines: 0, outColorRgba: nil))

        // NV little-endian RGBA byte order: R=low byte, A=high byte (`0xAABBGGRR`).
        // Opaque dark gray (`R=G=B=0x20, A=0xFF`) and opaque black (`0xFF000000`) are monochrome.
        XCTAssertEqual(rgba1 & 0xFF000000, 0xFF000000, "opaque foreground color must have alpha 0xFF in high byte")
        XCTAssertTrue(nv_apple_text_is_monochrome_eligible(0xFF202020, false))
        XCTAssertTrue(nv_apple_text_is_monochrome_eligible(0xFF000000, false))
        XCTAssertFalse(nv_apple_text_is_monochrome_eligible(0xFF2020FF, false))
        XCTAssertFalse(nv_apple_text_is_monochrome_eligible(0xFF202020, true))

        if let entry = e1 {
            // `CF_RETURNS_RETAINED` imports directly as managed `CGImage?` in Swift.
            let img = nv_apple_rasterize_monochrome_text(entry, CGSize(width: 140, height: 24), 2.0, 0xFF000000, 0, entry.baselineOffset)
            XCTAssertNotNil(img)
            if let cg = img {
                XCTAssertEqual(cg.bitsPerComponent, 8)
                XCTAssertEqual(cg.bitsPerPixel, 16)
                XCTAssertEqual(cg.colorSpace?.model, .monochrome)
                XCTAssertEqual(cg.colorSpace?.name, CGColorSpace.genericGrayGamma2_2)
                if let data = cg.dataProvider?.data as Data? {
                    // Alpha is the second byte of each 2-byte gray+alpha pixel; opaque black must draw visible alpha.
                    let hasInk = stride(from: 1, to: data.count, by: 2).contains { data[$0] > 0 }
                    XCTAssertTrue(hasInk, "opaque black (0xFF000000) must rasterize visible alpha pixels")
                }
            }
            // Chromatic red (`0xFF0000FF`) must decline monochrome rasterization.
            XCTAssertNil(nv_apple_rasterize_monochrome_text(entry, CGSize(width: 140, height: 24), 2.0, 0xFF0000FF, 0, entry.baselineOffset))
        }

        // FastTextLayer uses monochrome 16-bit backing for monochrome single-line labels,
        // uses top-left pixel-aligned contentsGravity/contentsRect, and honors `nvSuppressPassiveDraw`.
        let layer = NvAppleFastTextLayer()
        layer.contentsScale = 2.0
        layer.bounds = CGRect(x: 4.0, y: 2.0, width: 200.25, height: 28.25)
        layer.nvContentBox = CGRect(x: 4.0, y: 2.0, width: 200.25, height: 28.25)
        layer.nvAttributedText = dark
        layer.display()
        XCTAssertTrue(layer.nvUsedSingleLineFastPath)
        XCTAssertTrue(layer.nvUsedMonochromeBacking)
        XCTAssertEqual(layer.contentsGravity, .topLeft)
        XCTAssertLessThanOrEqual(layer.contentsRect.size.width, 1.0)
        XCTAssertNotNil(layer.contents)

        layer.nvSuppressPassiveDraw = true
        XCTAssertNil(layer.contents)
        layer.display()
        XCTAssertNil(layer.contents)
        XCTAssertFalse(layer.nvUsedSingleLineFastPath)

        layer.nvReset()
        XCTAssertFalse(layer.nvSuppressPassiveDraw)
        layer.nvAttributedText = dark
        layer.display()
        XCTAssertTrue(layer.nvUsedSingleLineFastPath)
        XCTAssertNotNil(layer.contents)

        NvAppleSingleLineLineCache.clearSharedCache()
        NvAppleSingleLineLineCache.getStatsHits(nil, misses: nil, entries: &entries)
        XCTAssertEqual(entries, 0)
    }

    func testKeyboardRecycleSyncPublishesCanonicalHiddenAfterDetachedHide() {
        // State transition: visible (300) -> detached -> hidden while detached -> resetForRecycle
        // (clears currentHeight=0, interactiveGuideActive=false, sets needsInitialSync=true) ->
        // reattached while keyboard is hidden (guideHeight=0). Must push canonical hidden (0)!
        var nextActive = true
        var effHeight: Float = -1.0
        let pushAfterRecycleHidden = nv_apple_keyboard_guide_sync_eval(
            0.0, 34.0, 0.0, false, true, &nextActive, &effHeight
        )
        XCTAssertTrue(pushAfterRecycleHidden, "first post-recycle sample must publish canonical hidden state")
        XCTAssertFalse(nextActive)
        XCTAssertEqual(effHeight, 0.0, accuracy: 0.001)

        // Subsequent steady-state hidden sample (needsInitialSync=false) deduplicates cleanly.
        let pushSteadyHidden = nv_apple_keyboard_guide_sync_eval(
            0.0, 34.0, 0.0, false, false, &nextActive, &effHeight
        )
        XCTAssertFalse(pushSteadyHidden)

        // Reattaching after recycle while keyboard is STILL visible (300) publishes visible height.
        let pushAfterRecycleVisible = nv_apple_keyboard_guide_sync_eval(
            300.0, 34.0, 0.0, false, true, &nextActive, &effHeight
        )
        XCTAssertTrue(pushAfterRecycleVisible)
        XCTAssertTrue(nextActive)
        XCTAssertEqual(effHeight, 300.0, accuracy: 0.001)

        #if canImport(UIKit) && !os(tvOS)
        // End-to-end UIKit lifecycle: visible -> detached -> hidden -> recycled -> reattached.
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
        let surface = NvUiKitSurfaceView(frame: window.bounds)
        window.addSubview(surface)
        window.layoutIfNeeded()

        // 1. Visible keyboard notification while attached.
        let kbFrame = CGRect(x: 0, y: 544, width: 390, height: 300)
        NotificationCenter.default.post(
            name: UIResponder.keyboardDidShowNotification,
            object: nil,
            userInfo: [
                UIResponder.keyboardFrameEndUserInfoKey: NSValue(cgRect: kbFrame),
                UIResponder.keyboardAnimationDurationUserInfoKey: NSNumber(value: 0.0),
                UIResponder.keyboardIsLocalUserInfoKey: NSNumber(value: true),
            ]
        )

        // 2. Detach view, then keyboard hides while detached (ignored by notification handler).
        surface.removeFromSuperview()
        NotificationCenter.default.post(
            name: UIResponder.keyboardDidHideNotification,
            object: nil,
            userInfo: [
                UIResponder.keyboardFrameEndUserInfoKey: NSValue(cgRect: CGRect.zero),
                UIResponder.keyboardAnimationDurationUserInfoKey: NSNumber(value: 0.0),
                UIResponder.keyboardIsLocalUserInfoKey: NSNumber(value: true),
            ]
        )

        // 3. Fabric recycle while detached clears cached keyboard state and arms canonical sync.
        surface.nvResetForRecycle()
        XCTAssertEqual(surface.nvKeyboardResizeInset, 0.0, accuracy: 0.001)

        // 4. Reattach to window: `didMoveToWindow` triggers canonical sync with hidden keyboard.
        window.addSubview(surface)
        window.layoutIfNeeded()
        XCTAssertEqual(surface.nvKeyboardResizeInset, 0.0, accuracy: 0.001)
        #endif
    }
}
