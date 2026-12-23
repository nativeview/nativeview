import NativeViewGlassApple
import NativeViewGlassSwiftUI
import NativeViewHost
import SwiftUI
import XCTest

final class NvGlassSwiftUITests: XCTestCase {
    @MainActor
    func testStandaloneNvGlassInitializersAndSanitization() {
        let regular = NvGlass(
            variant: .regular,
            tint: Rgba(packed: 0x54F8BD38),
            cornerRadius: 20,
            continuousCorners: true,
            refraction: 0.75,
            specular: 0.9,
            interactive: true,
            mergeGroup: 3,
            mergeSpacing: 999,
            baseOpacity: 1.5
        ) {
            Text("Card")
        }
        XCTAssertEqual(regular.props.variant, .regular)
        XCTAssertTrue(regular.props.isInteractive)
        XCTAssertTrue(regular.props.forcesContinuousCorners)
        XCTAssertEqual(regular.cornerRadius, 20, accuracy: 0.01)
        XCTAssertEqual(regular.props.mergeGroup, 3)
        XCTAssertEqual(regular.props.mergeSpacing, CGFloat(NvGlassPolicy.glassMaxMergeSpacingPx), accuracy: 0.01)
        XCTAssertEqual(regular.baseOpacity, 1.0, accuracy: 0.001)

        let emptyPlate = NvGlass(variant: .clear, cornerRadius: 12, baseOpacity: -0.5)
        XCTAssertEqual(emptyPlate.props.variant, .clear)
        XCTAssertEqual(emptyPlate.baseOpacity, 0.0, accuracy: 0.001)
    }

    @MainActor
    func testNvGlassModifierWrapsView() {
        let modified = Text("Hello").nvGlass(variant: .tinted, cornerRadius: 18, interactive: true)
        XCTAssertNotNil(modified)
    }
}
