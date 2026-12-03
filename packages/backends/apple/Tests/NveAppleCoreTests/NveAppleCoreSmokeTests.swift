import NveAppleCore
import XCTest

final class NveAppleCoreSmokeTests: XCTestCase {
    func testTextInputHintsResolverAndMaxLengthGuard() {
        let input = NveAppleTextInputHintsInput(
            input_kind: 0,
            input_mode: 0,
            autofill_hint: 0,
            has_autofill: true,
            secure_text_entry: true,
            multiline: false
        )
        let resolved = nve_apple_resolve_text_input_hints(input)
        XCTAssertEqual(resolved.autocap, NVE_APPLE_AUTOCAP_NONE)
        XCTAssertEqual(resolved.autocorrect, NVE_APPLE_AUTOCORRECT_NO)
        XCTAssertTrue(resolved.suppress_inline_prediction)

        XCTAssertTrue(nve_apple_should_allow_text_input_replacement("ab", NSRange(location: 2, length: 0), "c", 3, false))
        XCTAssertFalse(nve_apple_should_allow_text_input_replacement("abc", NSRange(location: 3, length: 0), "d", 3, false))
        XCTAssertTrue(nve_apple_should_allow_text_input_replacement("abc", NSRange(location: 3, length: 0), "d", 3, true))
    }
}
