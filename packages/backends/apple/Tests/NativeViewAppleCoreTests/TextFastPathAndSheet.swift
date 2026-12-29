import CoreGraphics
import Foundation
import NativeViewAppleCore
import NativeViewAppleSurface
import QuartzCore
import XCTest

#if canImport(AppKit)
import AppKit
private typealias TextTestColor = NSColor
private typealias TextTestFont = NSFont
#elseif canImport(UIKit)
import UIKit
private typealias TextTestColor = UIColor
private typealias TextTestFont = UIFont
#endif

private func renderLayerRgba(_ layer: CALayer, width: Int, height: Int) -> [UInt8] {
    var pixels = [UInt8](repeating: 0, count: width * height * 4)
    let cs = CGColorSpaceCreateDeviceRGB()
    let info = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
    guard let ctx = CGContext(
        data: &pixels,
        width: width,
        height: height,
        bitsPerComponent: 8,
        bytesPerRow: width * 4,
        space: cs,
        bitmapInfo: info
    ) else {
        return pixels
    }
    ctx.translateBy(x: 0, y: CGFloat(height))
    ctx.scaleBy(x: 1, y: -1)
    layer.render(in: ctx)
    return pixels
}

final class TextFastPathAndSheetTests: XCTestCase {
    func testSingleLineFastPathRendersPixelsAndUpdatesColorWithoutRebuildingCTLine() {
        NvAppleSingleLineLineCache.clearSharedCache()
        NvAppleSingleLineLineCache.resetCacheStats()

        let font = TextTestFont.systemFont(ofSize: 16.0)
        let dark = NSAttributedString(
            string: "Fast CoreText",
            attributes: [.font: font, .foregroundColor: TextTestColor(white: 0.1, alpha: 1.0)]
        )
        let light = NSAttributedString(
            string: "Fast CoreText",
            attributes: [.font: font, .foregroundColor: TextTestColor(white: 0.85, alpha: 1.0)]
        )
        #if canImport(AppKit)
        let blueColor = NSColor(srgbRed: 0.15, green: 0.39, blue: 0.92, alpha: 1.0)
        #else
        let blueColor = UIColor(red: 0.15, green: 0.39, blue: 0.92, alpha: 1.0)
        #endif
        let blue = NSAttributedString(
            string: "Fast CoreText",
            attributes: [.font: font, .foregroundColor: blueColor]
        )

        let layer = NvAppleFastTextLayer()
        layer.contentsScale = 2.0
        layer.bounds = CGRect(x: 0, y: 0, width: 160, height: 28)

        // 1. Dark monochrome render: 16-bit gray+alpha (16-byte aligned row stride), 1 cache miss.
        layer.nvAttributedText = dark
        layer.display()
        XCTAssertTrue(layer.nvUsedSingleLineFastPath)
        XCTAssertTrue(layer.nvUsedMonochromeBacking)
        let cgDark = layer.contents as! CGImage?
        XCTAssertNotNil(cgDark)
        if let cg = cgDark {
            XCTAssertEqual(cg.bitsPerPixel, 16)
            XCTAssertEqual(cg.bytesPerRow % 16, 0, "monochrome backing bytesPerRow must be 16-byte aligned")
            XCTAssertLessThan(cg.bytesPerRow, cg.width * 4, "2-channel gray+alpha must beat 32-bit RGBA stride")
        }

        // 2. Light monochrome update: reuses exact cached CTLineRef (0 new misses!), stays 16-bit monochrome.
        layer.nvAttributedText = light
        layer.display()
        XCTAssertTrue(layer.nvUsedSingleLineFastPath)
        XCTAssertTrue(layer.nvUsedMonochromeBacking)

        // 3. Chromatic blue update: STILL reuses cached CTLineRef (0 new misses!), falls back cleanly to RGBA.
        layer.nvAttributedText = blue
        layer.display()
        XCTAssertTrue(layer.nvUsedSingleLineFastPath)
        XCTAssertFalse(layer.nvUsedMonochromeBacking)

        var hits: UInt64 = 0
        var misses: UInt64 = 0
        var entries: UInt = 0
        NvAppleSingleLineLineCache.getStatsHits(&hits, misses: &misses, entries: &entries)
        XCTAssertEqual(misses, 1, "color/theme changes must NOT recreate the cached CTLine")
        XCTAssertGreaterThanOrEqual(hits, 2)
        XCTAssertEqual(entries, 1)

        // Verify chromatic blue pixels actually painted into the layer context.
        let rgba = renderLayerRgba(layer, width: 160, height: 28)
        let hasBlueInk = stride(from: 0, to: rgba.count, by: 4).contains { i in
            rgba[i + 3] > 80 && rgba[i + 2] > rgba[i] + 40
        }
        XCTAssertTrue(hasBlueInk, "chromatic single-line fast path must paint visible blue glyphs")

        // Verify unflipped standalone layer crops fractional height from top (`origin.y = 1 - hFrac`).
        let frac = NvAppleFastTextLayer()
        frac.contentsScale = 2.0
        frac.bounds = CGRect(x: 0, y: 0, width: 100.25, height: 20.25)
        frac.nvAttributedText = dark
        frac.display()
        if !frac.contentsAreFlipped() {
            XCTAssertGreaterThan(frac.contentsRect.origin.y, 0.0)
            XCTAssertEqual(frac.contentsRect.origin.y + frac.contentsRect.size.height, 1.0, accuracy: 1e-4)
        }
    }

    func testColorEmojiAutomaticallyFallsBackToRgba() {
        NvAppleSingleLineLineCache.clearSharedCache()
        let font = TextTestFont.systemFont(ofSize: 18.0)
        let emoji = NSAttributedString(
            string: "Hi 😀",
            attributes: [.font: font, .foregroundColor: TextTestColor(white: 0.0, alpha: 1.0)]
        )

        var rgba: UInt32 = 0
        let entry = NvAppleSingleLineLineCache.cachedEntry(forText: emoji, width: 200.0, maxLines: 1, outColorRgba: &rgba)
        XCTAssertNotNil(entry)
        XCTAssertTrue(entry?.hasColorGlyphs ?? false, "AppleColorEmoji run must flag hasColorGlyphs")
        XCTAssertFalse(nv_apple_text_is_monochrome_eligible(rgba, entry?.hasColorGlyphs ?? false))
        if let e = entry {
            XCTAssertNil(nv_apple_rasterize_monochrome_text(e, CGSize(width: 120, height: 28), 2.0, rgba, 0, e.baselineOffset))
        }

        let layer = NvAppleFastTextLayer()
        layer.contentsScale = 2.0
        layer.bounds = CGRect(x: 0, y: 0, width: 120, height: 28)
        layer.nvAttributedText = emoji
        layer.display()
        XCTAssertTrue(layer.nvUsedSingleLineFastPath)
        XCTAssertFalse(layer.nvUsedMonochromeBacking, "color emoji must bypass 2-channel monochrome and render RGBA")

        let pixels = renderLayerRgba(layer, width: 120, height: 28)
        let hasChromaticEmojiPixel = stride(from: 0, to: pixels.count, by: 4).contains { i in
            pixels[i + 3] > 100 && abs(Int(pixels[i]) - Int(pixels[i + 2])) > 40
        }
        XCTAssertTrue(hasChromaticEmojiPixel, "color emoji RGBA fallback must render full-color pixels")
    }

    func testRetinaScaleChangeContentBoxClearAndLightDarkAppearanceSwitch() {
        let font = TextTestFont.systemFont(ofSize: 15.0)
        let layer = NvAppleFastTextLayer()
        layer.contentsScale = 1.0
        layer.bounds = CGRect(x: 0, y: 0, width: 160, height: 24)
        layer.nvContentBox = CGRect(x: 16, y: 0, width: 140, height: 24)
        layer.nvAttributedText = NSAttributedString(
            string: "Scale & Theme",
            attributes: [.font: font, .foregroundColor: TextTestColor(white: 0.1, alpha: 1.0)]
        )
        layer.display()
        XCTAssertTrue(layer.nvUsedMonochromeBacking)
        let cg1x = layer.contents as! CGImage?
        XCTAssertEqual(cg1x?.width, 160)
        let insetPx = renderLayerRgba(layer, width: 160, height: 24)
        let insetMinX: Int = (0..<160).first(where: { x in
            (0..<24).contains { y in insetPx[(y * 160 + x) * 4 + 3] > 60 }
        }) ?? 999

        // Clearing `nvHasContentBox` invalidates layer so bounds box (x = 0) is used cleanly.
        layer.nvHasContentBox = false
        layer.displayIfNeeded()
        XCTAssertFalse(layer.nvHasContentBox)
        let fullPx = renderLayerRgba(layer, width: 160, height: 24)
        let fullMinX: Int = (0..<160).first(where: { x in
            (0..<24).contains { y in fullPx[(y * 160 + x) * 4 + 3] > 60 }
        }) ?? 999
        XCTAssertLessThan(fullMinX, insetMinX, "clearing nvHasContentBox must shift ink back to bounds origin")

        // 1x -> 2x scale transition re-rasterizes at 2x pixel width.
        layer.contentsScale = 2.0
        layer.setNeedsDisplay()
        layer.displayIfNeeded()
        XCTAssertTrue(layer.nvUsedMonochromeBacking)
        let cg2x = layer.contents as! CGImage?
        XCTAssertEqual(cg2x?.width, 320)

        #if canImport(AppKit)
        // Dynamic `NSColor.labelColor` must resolve to dark ink in Aqua and bright ink in DarkAqua,
        // including through `NvAppleStaticTextView.updateLayer` on live appearance transitions.
        let dynText = NSAttributedString(
            string: "Adaptive",
            attributes: [.font: font, .foregroundColor: NSColor.labelColor]
        )
        let lightLayer = NvAppleFastTextLayer()
        lightLayer.contentsScale = 2.0
        lightLayer.bounds = CGRect(x: 0, y: 0, width: 120, height: 24)
        lightLayer.nvAttributedText = dynText
        NSAppearance(named: .aqua)?.performAsCurrentDrawingAppearance {
            lightLayer.display()
        }
        let lightPx = renderLayerRgba(lightLayer, width: 120, height: 24)
        let darkInkPx = stride(from: 0, to: lightPx.count, by: 4).filter { lightPx[$0 + 3] > 120 }
        let avgLightModeLum = darkInkPx.map { Int(lightPx[$0]) }.reduce(0, +) / max(1, darkInkPx.count)

        NSAppearance(named: .darkAqua)?.performAsCurrentDrawingAppearance {
            lightLayer.setNeedsDisplay()
            lightLayer.displayIfNeeded()
        }
        let darkPx = renderLayerRgba(lightLayer, width: 120, height: 24)
        let brightInkPx = stride(from: 0, to: darkPx.count, by: 4).filter { darkPx[$0 + 3] > 120 }
        let avgDarkModeLum = brightInkPx.map { Int(darkPx[$0]) }.reduce(0, +) / max(1, brightInkPx.count)
        XCTAssertLessThan(avgLightModeLum, 80, "Aqua labelColor must rasterize dark ink")
        XCTAssertGreaterThan(avgDarkModeLum, 170, "DarkAqua labelColor must rasterize light ink")

        if let viewCls = NSClassFromString("NvAppleStaticTextView") as? NSView.Type {
            let tv = viewCls.init(frame: NSRect(x: 0, y: 0, width: 120, height: 24))
            tv.wantsLayer = true
            tv.setValue(dynText, forKey: "attributedStringValue")
            tv.appearance = NSAppearance(named: .aqua)
            tv.viewDidChangeEffectiveAppearance()
            tv.updateLayer()
            let vLightPx = renderLayerRgba(tv.layer!, width: 120, height: 24)
            let vDarkInk = stride(from: 0, to: vLightPx.count, by: 4).filter { vLightPx[$0 + 3] > 120 }
            let vLightLum = vDarkInk.map { Int(vLightPx[$0]) }.reduce(0, +) / max(1, vDarkInk.count)

            tv.appearance = NSAppearance(named: .darkAqua)
            tv.viewDidChangeEffectiveAppearance()
            tv.updateLayer()
            let vDarkPx = renderLayerRgba(tv.layer!, width: 120, height: 24)
            let vBrightInk = stride(from: 0, to: vDarkPx.count, by: 4).filter { vDarkPx[$0 + 3] > 120 }
            let vDarkLum = vBrightInk.map { Int(vDarkPx[$0]) }.reduce(0, +) / max(1, vBrightInk.count)
            XCTAssertLessThan(vLightLum, 80, "NvAppleStaticTextView Aqua updateLayer must render dark ink")
            XCTAssertGreaterThan(vDarkLum, 170, "NvAppleStaticTextView DarkAqua updateLayer must render light ink")
        }
        #endif
    }

    func testMultiLineFallbackAndLazyTextKitTeardown() {
        let font = TextTestFont.systemFont(ofSize: 15.0)
        let multi = NSAttributedString(
            string: "Line one\nLine two",
            attributes: [.font: font, .foregroundColor: TextTestColor(white: 0.1, alpha: 1.0)]
        )
        let layer = NvAppleFastTextLayer()
        layer.contentsScale = 2.0
        layer.bounds = CGRect(x: 0, y: 0, width: 180, height: 50)
        layer.nvAttributedText = multi
        layer.display()
        XCTAssertFalse(layer.nvUsedSingleLineFastPath, "multi-line text must fall back to full paragraph layout")
        XCTAssertFalse(layer.nvUsedMonochromeBacking)
        let px = renderLayerRgba(layer, width: 180, height: 50)
        let hasInk = stride(from: 3, to: px.count, by: 4).contains { px[$0] > 80 }
        XCTAssertTrue(hasInk, "multi-line fallback must render visible ink")

        #if canImport(UIKit) && !os(tvOS)
        let selectable = NvIosSelectableTextView(frame: CGRect(x: 0, y: 0, width: 200, height: 48))
        selectable.attributedText = multi
        XCTAssertNil(selectable.nvMaterializedTextView, "passive selectable paragraph must not instantiate TextKit stack")
        XCTAssertTrue(selectable.isAccessibilityElement)

        let tv = selectable.nvEnsureTextView()
        XCTAssertNotNil(selectable.nvMaterializedTextView)
        XCTAssertTrue(tv === selectable.nvMaterializedTextView)
        XCTAssertFalse(selectable.isAccessibilityElement)

        // Updating accessibility metadata on wrapper forwards to materialized UITextView.
        selectable.accessibilityLabel = "Updated Copy"
        XCTAssertEqual(tv.accessibilityLabel, "Updated Copy")
        selectable.accessibilityElementsHidden = true
        XCTAssertTrue(tv.accessibilityElementsHidden)
        XCTAssertFalse(tv.isAccessibilityElement)
        selectable.accessibilityElementsHidden = false
        XCTAssertFalse(tv.accessibilityElementsHidden)
        XCTAssertTrue(tv.isAccessibilityElement)

        // Passive teardown releases UITextView / TextKit stack cleanly when no selection is active.
        selectable.nvTeardownTextViewIfPassive()
        XCTAssertNil(selectable.nvMaterializedTextView, "passive teardown must release TextKit stack")
        XCTAssertTrue(selectable.isAccessibilityElement)

        // Re-materializing then hiding tears down immediately.
        _ = selectable.nvEnsureTextView()
        XCTAssertNotNil(selectable.nvMaterializedTextView)
        selectable.isHidden = true
        XCTAssertNil(selectable.nvMaterializedTextView)
        #endif
    }

    func testSynchronousFirstFrameSheetMeasurementClampsAndSelectsCustomDetent() {
        // Compact sheet fits below full height: uses exact measured custom detent with zero jump.
        let compact = nv_apple_compute_sheet_first_frame_metrics(
            CGSize(width: 340, height: 260),
            CGSize(width: 390, height: 844),
            59, 34, 44, 0
        )
        XCTAssertEqual(compact.content_size.width, 340, accuracy: 0.01)
        XCTAssertEqual(compact.content_size.height, 260, accuracy: 0.01)
        XCTAssertEqual(compact.detent_height, 260, accuracy: 0.01)
        XCTAssertTrue(compact.uses_custom_detent)

        // Oversized sheet clamps cleanly inside safe-area usable height (844 - 59 - 34 = 751) and uses full detent.
        let tall = nv_apple_compute_sheet_first_frame_metrics(
            CGSize(width: 450, height: 1200),
            CGSize(width: 390, height: 844),
            59, 34, 44, 0
        )
        XCTAssertEqual(tall.content_size.width, 390, accuracy: 0.01)
        XCTAssertEqual(tall.content_size.height, 751, accuracy: 0.01)
        XCTAssertEqual(tall.detent_height, 751, accuracy: 0.01)
        XCTAssertFalse(tall.uses_custom_detent)

        // Compact landscape where safe_top + safe_bottom leaves < min_height: detent NEVER exceeds available height.
        let cramped = nv_apple_compute_sheet_first_frame_metrics(
            CGSize(width: 300, height: 200),
            CGSize(width: 600, height: 80),
            30, 30, 44, 0
        )
        XCTAssertLessThanOrEqual(cramped.detent_height, 20.01, "detent height must never exceed usable safe area")
        XCTAssertEqual(cramped.detent_height, 20, accuracy: 0.01)
        XCTAssertFalse(cramped.uses_custom_detent)

        // Cramped container where safe_top + safe_bottom >= availH AND max_height > 0 must stay at 0, NOT expand to max_height.
        let zeroUsableWithMax = nv_apple_compute_sheet_first_frame_metrics(
            CGSize(width: 300, height: 200),
            CGSize(width: 600, height: 80),
            50, 40, 44, 500
        )
        XCTAssertEqual(zeroUsableWithMax.detent_height, 0, accuracy: 0.01)
        XCTAssertLessThanOrEqual(zeroUsableWithMax.detent_height, 80.0)
        XCTAssertFalse(zeroUsableWithMax.uses_custom_detent)

        // Unknown container height (availH == 0) with explicit max_height > 0 must still honor max_height cap.
        let noAvailWithMax = nv_apple_compute_sheet_first_frame_metrics(
            CGSize(width: 300, height: 500),
            CGSize(width: 390, height: 0),
            0, 0, 44, 300
        )
        XCTAssertEqual(noAvailWithMax.detent_height, 300, accuracy: 0.01)
        XCTAssertFalse(noAvailWithMax.uses_custom_detent)

        // Explicit max_height cap and non-finite / tiny inputs clamp safely to [min_height, max_height].
        let capped = nv_apple_compute_sheet_first_frame_metrics(
            CGSize(width: 300, height: 600),
            CGSize(width: 390, height: 844),
            59, 34, 44, 420
        )
        XCTAssertEqual(capped.detent_height, 420, accuracy: 0.01)
        XCTAssertFalse(capped.uses_custom_detent)

        let bad = nv_apple_compute_sheet_first_frame_metrics(
            CGSize(width: CGFloat.nan, height: 10),
            CGSize(width: 390, height: 844),
            59, 34, 44, 0
        )
        XCTAssertEqual(bad.content_size.width, 390, accuracy: 0.01)
        XCTAssertEqual(bad.detent_height, 44, accuracy: 0.01)
        XCTAssertTrue(bad.uses_custom_detent)
    }

    func testSelectableTextPassiveTeardownDebounceAndTouchGuards() {
        // Finger down (numberOfTouches > 0 while recognizer is still in Possible state) MUST block teardown.
        XCTAssertFalse(nv_apple_selectable_text_should_teardown(false, 0, 1, false, 1, 1))
        // Active Began/Changed gesture recognizer MUST block teardown.
        XCTAssertFalse(nv_apple_selectable_text_should_teardown(false, 0, 0, true, 1, 1))
        // Active non-empty selection or first responder MUST block teardown.
        XCTAssertFalse(nv_apple_selectable_text_should_teardown(true, 0, 0, false, 1, 1))
        XCTAssertFalse(nv_apple_selectable_text_should_teardown(false, 4, 0, false, 1, 1))
        // Superseded debounce generation (e.g. second tap of double-tap or re-entry) MUST cancel earlier timer.
        XCTAssertFalse(nv_apple_selectable_text_should_teardown(false, 0, 0, false, 1, 2))
        // Idle, blurred, zero touches, zero selection, matching debounce generation tears down cleanly.
        XCTAssertTrue(nv_apple_selectable_text_should_teardown(false, 0, 0, false, 2, 2))
    }
}
