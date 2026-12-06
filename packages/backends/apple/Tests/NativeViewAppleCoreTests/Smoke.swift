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
}
