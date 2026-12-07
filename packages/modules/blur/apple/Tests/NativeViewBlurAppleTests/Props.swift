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
        XCTAssertEqual(NvBlurMaterial.clampCornerRadius(999, in: CGSize(width: 100, height: 60)), 30)
        XCTAssertEqual(NvBlurMaterial.clampCornerRadius(12, in: CGSize(width: 100, height: 60)), 12)
    }

    #if os(macOS)
    @MainActor
    func testMacOSVisualEffectViewStateAndCornerRadiusSync() {
        let view = NvAppleBlurSurfaceView(frame: CGRect(x: 0, y: 0, width: 160, height: 80))
        view.applyBlurCornerRadius(18)
        view.applyBlurMaterialRaw(
            NvBlurMaterial.thick.rawValue,
            intensity: 0.5,
            hasTint: true,
            tintRgba: Rgba.pack(20, 80, 220, 128),
            baseOpacity: 0.8,
            visible: true
        )
        XCTAssertEqual(view.material, .headerView)
        XCTAssertEqual(view.nvEffectiveAlpha, 0.4, accuracy: 1e-4)
        XCTAssertEqual(Double(view.alphaValue), 0.4, accuracy: 1e-4)
        XCTAssertEqual(view.nvBlurCornerRadius, 18, accuracy: 1e-4)
        XCTAssertEqual(view.layer?.masksToBounds, true)
        XCTAssertEqual(view.nvTintOverlayView?.layer?.cornerRadius ?? -1, 18, accuracy: 1e-4)
        XCTAssertNil(view.nvTintOverlayView?.hitTest(NSPoint(x: 10, y: 10)))

        // Shrinking bounds clamps effective corner radius on layout.
        view.frame = CGRect(x: 0, y: 0, width: 20, height: 20)
        view.layout()
        XCTAssertEqual(view.nvBlurCornerRadius, 10, accuracy: 1e-4)
    }
    #endif
}
