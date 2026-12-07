import CoreGraphics
import NativeViewBlurApple
import NativeViewBlurAppleCore
import NativeViewHost
import XCTest

#if os(macOS)
import AppKit
#endif

final class BlurPropsTests: XCTestCase {
    func testGeneratedTableKeyAndMaterialDiscriminants() {
        XCTAssertEqual(NvBlurTables.BlurSurface.key, Key64.of("nv.blur_surface"))
        XCTAssertEqual(NvBlurMaterial.ultraThin.rawValue, NV_APPLE_BLUR_MATERIAL_ULTRA_THIN.rawValue)
        XCTAssertEqual(NvBlurMaterial.thin.rawValue, NV_APPLE_BLUR_MATERIAL_THIN.rawValue)
        XCTAssertEqual(NvBlurMaterial.regular.rawValue, NV_APPLE_BLUR_MATERIAL_REGULAR.rawValue)
        XCTAssertEqual(NvBlurMaterial.thick.rawValue, NV_APPLE_BLUR_MATERIAL_THICK.rawValue)
        XCTAssertEqual(NvBlurMaterial.chrome.rawValue, NV_APPLE_BLUR_MATERIAL_CHROME.rawValue)
        XCTAssertEqual(NvBlurMaterial.systemMaterial.rawValue, NV_APPLE_BLUR_MATERIAL_SYSTEM_MATERIAL.rawValue)
        XCTAssertEqual(NvBlurMaterial.resolved(raw: 99), .regular)
    }

    func testIntensityAndCornerRadiusClamping() {
        XCTAssertEqual(NvBlurMaterial.clampIntensity(.nan), 1.0)
        XCTAssertEqual(NvBlurMaterial.clampIntensity(.infinity), 1.0)
        XCTAssertEqual(NvBlurMaterial.clampIntensity(-0.5), 0.0)
        XCTAssertEqual(NvBlurMaterial.clampIntensity(2.5), 1.0)
        XCTAssertEqual(NvBlurMaterial.clampIntensity(0.45), 0.45, accuracy: 1e-6)

        XCTAssertEqual(NvBlurMaterial.clampCornerRadius(.nan, in: CGSize(width: 100, height: 60)), 0)
        XCTAssertEqual(NvBlurMaterial.clampCornerRadius(-4, in: CGSize(width: 100, height: 60)), 0)
        XCTAssertEqual(NvBlurMaterial.clampCornerRadius(9999, in: .zero), 0)
        XCTAssertEqual(NvBlurMaterial.clampCornerRadius(9999, in: CGSize(width: 0, height: 40)), 0)
        XCTAssertEqual(NvBlurMaterial.clampCornerRadius(999, in: CGSize(width: 100, height: 60)), 30)
        XCTAssertEqual(NvBlurMaterial.clampCornerRadius(0.5, in: CGSize(width: 2, height: 2)), 0.5, accuracy: 1e-6)
        XCTAssertEqual(NvBlurMaterial.clampCornerRadius(12, in: CGSize(width: 100, height: 60)), 12)
    }

    #if os(macOS)
    @MainActor
    func testMacOSVisualEffectViewStateAndCornerRadiusSync() {
        // Zero-bounds with huge corner radius must clamp to 0 and never allocate a huge maskImage.
        let zeroView = NvAppleBlurSurfaceView(frame: .zero)
        zeroView.applyBlurCornerRadius(9999)
        XCTAssertEqual(zeroView.nvBlurCornerRadius, 0, accuracy: 1e-6)
        XCTAssertNil(zeroView.maskImage)

        // Fractional radius 0 < r < 1 must stay exact (not inflated to 1.0) with valid stretchable capInsets.
        let tinyView = NvAppleBlurSurfaceView(frame: CGRect(x: 0, y: 0, width: 2, height: 2))
        tinyView.applyBlurCornerRadius(0.5)
        XCTAssertEqual(tinyView.nvBlurCornerRadius, 0.5, accuracy: 1e-6)
        XCTAssertNotNil(tinyView.maskImage)
        XCTAssertEqual(tinyView.maskImage?.size.width ?? 0, 3.0, accuracy: 1e-4)
        XCTAssertEqual(tinyView.maskImage?.capInsets.top ?? 0, 0.5, accuracy: 1e-4)

        let view = NvAppleBlurSurfaceView(frame: CGRect(x: 0, y: 0, width: 160, height: 80))
        // Simulate Support.mm setting masksToBounds = false (`overflow: visible`); blur must never flip it back to true.
        view.layer?.masksToBounds = false
        view.applyBlurMaterialRaw(
            NvBlurMaterial.thick.rawValue,
            intensity: 0.5,
            hasTint: true,
            tintRgba: Rgba.pack(20, 80, 220, 128),
            baseOpacity: 0.8,
            visible: true,
            cornerRadius: 18
        )
        XCTAssertEqual(view.material, .headerView)
        XCTAssertEqual(view.nvEffectiveAlpha, 0.4, accuracy: 1e-4)
        XCTAssertEqual(Double(view.alphaValue), 0.4, accuracy: 1e-4)
        XCTAssertEqual(view.nvBlurCornerRadius, 18, accuracy: 1e-4)
        XCTAssertNotNil(view.maskImage)
        XCTAssertEqual(view.layer?.masksToBounds, false)
        XCTAssertEqual(view.nvTintOverlayView?.layer?.cornerRadius ?? -1, 18, accuracy: 1e-4)
        XCTAssertEqual(view.nvTintOverlayView?.layer?.masksToBounds, true)
        XCTAssertNil(view.nvTintOverlayView?.hitTest(NSPoint(x: 10, y: 10)))

        // Shrinking bounds via frame assignment updates corner radius synchronously via setFrameSize: (without manual layout()).
        view.frame = CGRect(x: 0, y: 0, width: 20, height: 20)
        XCTAssertEqual(view.nvBlurCornerRadius, 10, accuracy: 1e-4)
        XCTAssertEqual(view.nvTintOverlayView?.frame.size ?? .zero, CGSize(width: 20, height: 20))

        // Clearing corner radius back to 0 clears maskImage and tintOverlay clipping.
        view.applyBlurCornerRadius(0)
        XCTAssertEqual(view.nvBlurCornerRadius, 0, accuracy: 1e-6)
        XCTAssertNil(view.maskImage)
        XCTAssertEqual(view.nvTintOverlayView?.layer?.masksToBounds, false)
    }
    #endif
}
