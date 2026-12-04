import NveAppleCore
import XCTest

final class NveAppleCoreSmokeTests: XCTestCase {
    func testCoreTextWrapAndFontResolution() {
        XCTAssertEqual(nve_apple_text_wrap_resolve(0, 0, 0), NVE_APPLE_TEXT_WRAP_WORD)
        XCTAssertEqual(nve_apple_text_wrap_resolve(1, 0, 0), NVE_APPLE_TEXT_WRAP_NONE)
        XCTAssertEqual(nve_apple_text_wrap_min_content(NVE_APPLE_TEXT_WRAP_WORD), NVE_APPLE_TEXT_WRAP_WORD)
        let font = nve_apple_text_copy_font(16.0, 600, false, nil, 0)
        XCTAssertNotNil(font)
    }
}
