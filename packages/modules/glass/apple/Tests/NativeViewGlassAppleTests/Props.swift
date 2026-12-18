import XCTest
@testable import NativeViewGlassApple
#if !os(watchOS)
import NativeViewGlassAppleCore
#endif

final class GlassPropsTests: XCTestCase {
    func testGlassVariantAndSpacingSanitizing() {
        XCTAssertEqual(NvGlassVariant.resolved(raw: 0), .regular)
        XCTAssertEqual(NvGlassVariant.resolved(raw: 1), .clear)
        XCTAssertEqual(NvGlassVariant.resolved(raw: 2), .tinted)
        XCTAssertEqual(NvGlassVariant.resolved(raw: 3), .container)
        XCTAssertEqual(NvGlassVariant.resolved(raw: 99), .regular)
        XCTAssertEqual(NvGlassVariant.sanitizeSpacing(-5), CGFloat(NvGlassPolicy.glassDefaultMergeSpacingPx))
        XCTAssertEqual(NvGlassVariant.sanitizeSpacing(500), CGFloat(NvGlassPolicy.glassMaxMergeSpacingPx))
    }

    #if !os(watchOS)
    @MainActor
    func testNativeLiquidGlassViewAppliesProps() {
        let view = NvAppleGlassSurfaceView(frame: CGRect(x: 0, y: 0, width: 160, height: 64), isContainer: false)
        view.applyGlassVariantRaw(
            NvGlassVariant.clear.rawValue,
            flags: UInt32(NvGlassPolicy.glassFlagInteractive),
            hasTint: true,
            tintRgba: 0x40FF8844,
            refraction: 0.85,
            specular: 0.9,
            mergeSpacing: 28,
            baseOpacity: 1.0,
            visible: true,
            cornerRadius: 20,
            continuousCorners: true
        )
        XCTAssertEqual(view.nvGlassVariantRaw, NvGlassVariant.clear.rawValue)
        XCTAssertEqual(view.nvGlassCornerRadius, 20, accuracy: 0.01)
        if #available(macOS 26.0, iOS 26.0, *) {
            XCTAssertTrue(view.nvUsingNativeLiquidGlass)
        }
    }
    #endif
}
