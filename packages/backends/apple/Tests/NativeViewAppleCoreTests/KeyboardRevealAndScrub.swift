import Foundation
import XCTest
#if canImport(AppKit)
import AppKit
#elseif canImport(UIKit)
import UIKit
#endif

@_silgen_name("nv_apple_keyboard_reveal_limit")
private func nvAppleKeyboardRevealLimit(
    _ layoutHeight: Float,
    _ keyboardHeight: Float,
    _ visible: Bool,
    _ osAdjustsResize: Bool
) -> Float

@_silgen_name("nv_apple_reveal_delta")
private func nvAppleRevealDelta(
    _ targetStart: Float,
    _ targetEnd: Float,
    _ viewStart: Float,
    _ viewEnd: Float
) -> Float

@_silgen_name("nv_apple_scrub_slider_fraction")
private func nvAppleScrubSliderFraction(
    _ localX: Float,
    _ width: Float,
    _ isRtl: Bool
) -> Float

@_silgen_name("nv_apple_is_scrub_control")
private func nvAppleIsScrubControl(_ viewPtr: UnsafeRawPointer?) -> Bool

@_silgen_name("nv_apple_scrub_exceeds_slop")
private func nvAppleScrubExceedsSlop(_ dx: Float, _ dy: Float) -> Bool

final class KeyboardRevealAndScrubTests: XCTestCase {
    func testKeyboardRevealLimitMatchesCoreAbi() {
        XCTAssertEqual(nvAppleKeyboardRevealLimit(800, 300, true, false), 492, accuracy: 0.001)
        XCTAssertEqual(nvAppleKeyboardRevealLimit(500, 300, true, true), 492, accuracy: 0.001)
        XCTAssertTrue(nvAppleKeyboardRevealLimit(800, 300, false, false).isNaN)
        XCTAssertEqual(nvAppleKeyboardRevealLimit(200, 300, true, false), 0, accuracy: 0.001)
        XCTAssertTrue(nvAppleKeyboardRevealLimit(.nan, 300, true, false).isNaN)
        XCTAssertTrue(nvAppleKeyboardRevealLimit(-10, 300, true, false).isNaN)
    }

    func testRevealDeltaMinimalMovementAndEdgeCases() {
        XCTAssertEqual(nvAppleRevealDelta(10, 50, 0, 100), 0, accuracy: 0.001)
        XCTAssertEqual(nvAppleRevealDelta(90, 130, 0, 100), 30, accuracy: 0.001)
        XCTAssertEqual(nvAppleRevealDelta(-40, -10, 0, 100), -40, accuracy: 0.001)
        // Target taller than viewport keeps its start edge visible.
        XCTAssertEqual(nvAppleRevealDelta(60, 300, 0, 100), 60, accuracy: 0.001)
        XCTAssertEqual(nvAppleRevealDelta(.nan, 50, 0, 100), 0, accuracy: 0.001)
        XCTAssertEqual(nvAppleRevealDelta(10, 50, 100, 100), 0, accuracy: 0.001)
    }

    func testScrubSliderFractionLtrRtlAndClamping() {
        XCTAssertEqual(nvAppleScrubSliderFraction(25, 100, false), 0.25, accuracy: 0.001)
        XCTAssertEqual(nvAppleScrubSliderFraction(25, 100, true), 0.75, accuracy: 0.001)
        XCTAssertEqual(nvAppleScrubSliderFraction(-20, 100, false), 0.0, accuracy: 0.001)
        XCTAssertEqual(nvAppleScrubSliderFraction(140, 100, false), 1.0, accuracy: 0.001)
        XCTAssertEqual(nvAppleScrubSliderFraction(-20, 100, true), 1.0, accuracy: 0.001)
        XCTAssertEqual(nvAppleScrubSliderFraction(50, 0, false), 0.0, accuracy: 0.001)
        XCTAssertEqual(nvAppleScrubSliderFraction(.nan, 100, false), 0.0, accuracy: 0.001)
    }

    func testScrubExceedsSlopMatchesCoreTenPxThreshold() {
        XCTAssertFalse(nvAppleScrubExceedsSlop(0, 0))
        XCTAssertFalse(nvAppleScrubExceedsSlop(9.5, 0))
        XCTAssertFalse(nvAppleScrubExceedsSlop(6.0, 7.0))  // hypot = ~9.22 < 10
        XCTAssertTrue(nvAppleScrubExceedsSlop(10.0, 0))
        XCTAssertTrue(nvAppleScrubExceedsSlop(-6.0, 8.0))  // hypot = 10
        XCTAssertFalse(nvAppleScrubExceedsSlop(.nan, 12.0))
    }

    @MainActor
    func testIsScrubControlRecognizesButtonsSwitchesSlidersAndRejectsDisabledOrText() {
        #if canImport(AppKit)
        let btn = NSButton(frame: NSRect(x: 0, y: 0, width: 80, height: 28))
        let sw = NSSwitch(frame: NSRect(x: 0, y: 0, width: 40, height: 24))
        let slider = NSSlider(frame: NSRect(x: 0, y: 0, width: 120, height: 24))
        let seg = NSSegmentedControl(frame: NSRect(x: 0, y: 0, width: 100, height: 24))
        let stepper = NSStepper(frame: NSRect(x: 0, y: 0, width: 20, height: 24))
        let disabledSw = NSSwitch(frame: NSRect(x: 0, y: 0, width: 40, height: 24))
        disabledSw.isEnabled = false
        let hiddenSlider = NSSlider(frame: NSRect(x: 0, y: 0, width: 120, height: 24))
        hiddenSlider.isHidden = true
        let textField = NSTextField(frame: NSRect(x: 0, y: 0, width: 100, height: 24))
        let plain = NSView(frame: NSRect(x: 0, y: 0, width: 50, height: 50))

        XCTAssertTrue(nvAppleIsScrubControl(Unmanaged.passUnretained(btn).toOpaque()))
        XCTAssertTrue(nvAppleIsScrubControl(Unmanaged.passUnretained(sw).toOpaque()))
        XCTAssertTrue(nvAppleIsScrubControl(Unmanaged.passUnretained(slider).toOpaque()))
        XCTAssertTrue(nvAppleIsScrubControl(Unmanaged.passUnretained(seg).toOpaque()))
        XCTAssertTrue(nvAppleIsScrubControl(Unmanaged.passUnretained(stepper).toOpaque()))
        XCTAssertFalse(nvAppleIsScrubControl(Unmanaged.passUnretained(disabledSw).toOpaque()))
        XCTAssertFalse(nvAppleIsScrubControl(Unmanaged.passUnretained(hiddenSlider).toOpaque()))
        XCTAssertFalse(nvAppleIsScrubControl(Unmanaged.passUnretained(textField).toOpaque()))
        XCTAssertFalse(nvAppleIsScrubControl(Unmanaged.passUnretained(plain).toOpaque()))
        XCTAssertFalse(nvAppleIsScrubControl(nil))
        #elseif canImport(UIKit) && !os(tvOS) && !os(watchOS)
        let btn = UIButton(frame: CGRect(x: 0, y: 0, width: 80, height: 32))
        let sw = UISwitch(frame: CGRect(x: 0, y: 0, width: 51, height: 31))
        let slider = UISlider(frame: CGRect(x: 0, y: 0, width: 120, height: 30))
        let seg = UISegmentedControl(items: ["A", "B"])
        let stepper = UIStepper(frame: CGRect(x: 0, y: 0, width: 94, height: 32))
        let disabledSw = UISwitch(frame: CGRect(x: 0, y: 0, width: 51, height: 31))
        disabledSw.isEnabled = false
        let textField = UITextField(frame: CGRect(x: 0, y: 0, width: 100, height: 32))

        XCTAssertTrue(nvAppleIsScrubControl(Unmanaged.passUnretained(btn).toOpaque()))
        XCTAssertTrue(nvAppleIsScrubControl(Unmanaged.passUnretained(sw).toOpaque()))
        XCTAssertTrue(nvAppleIsScrubControl(Unmanaged.passUnretained(slider).toOpaque()))
        XCTAssertTrue(nvAppleIsScrubControl(Unmanaged.passUnretained(seg).toOpaque()))
        XCTAssertTrue(nvAppleIsScrubControl(Unmanaged.passUnretained(stepper).toOpaque()))
        XCTAssertFalse(nvAppleIsScrubControl(Unmanaged.passUnretained(disabledSw).toOpaque()))
        XCTAssertFalse(nvAppleIsScrubControl(Unmanaged.passUnretained(textField).toOpaque()))
        XCTAssertFalse(nvAppleIsScrubControl(nil))
        #endif
    }
}
