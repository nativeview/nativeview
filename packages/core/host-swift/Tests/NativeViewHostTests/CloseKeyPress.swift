import XCTest
@testable import NativeViewHost

/// `CloseKeyPress`: consumption is decided on the first DOWN and kept for repeats and the UP; an UP
/// without a recorded DOWN is dropped (the same cases as the C++, Java and Dart suites).
final class CloseKeyPressTests: XCTestCase {
    private let fwd = CloseKeyPress.Up(forward: true, consumed: false)
    private let eaten = CloseKeyPress.Up(forward: true, consumed: true)
    private let dropped = CloseKeyPress.Up(forward: false, consumed: false)

    func testConsumptionIsDecidedOnTheFirstDownAndLoneUpsAreDropped() {
        let esc = CloseRequestKey.escape, back = CloseRequestKey.goBack
        var p = CloseKeyPress()
        XCTAssertFalse(p.down(esc, repeat: false, closeTarget: 0), "no close target")
        XCTAssertEqual(p.up(esc), fwd, "an unconsumed press's UP is still forwarded")
        XCTAssertTrue(p.down(esc, repeat: false, closeTarget: 7), "owned DOWN")
        XCTAssertTrue(p.down(esc, repeat: true, closeTarget: 0), "repeat follows the first DOWN, not the current fact")
        XCTAssertEqual(p.up(esc), eaten, "UP follows the DOWN although the overlay closed")
        XCTAssertEqual(p.up(esc), dropped, "a lone UP (AppKit's keyUp: after cancelOperation:) is dropped")
        var orphan = CloseKeyPress()
        XCTAssertTrue(orphan.down(back, repeat: true, closeTarget: 7), "an orphan repeat starts the press")
        XCTAssertTrue(orphan.down(back, repeat: true, closeTarget: 0), "later repeats follow it")
        XCTAssertEqual(orphan.up(back), eaten, "its UP is paired with it")
        XCTAssertFalse(orphan.down(esc, repeat: true, closeTarget: 0), "an unowned orphan repeat")
        XCTAssertEqual(orphan.up(esc), fwd, "its UP is forwarded")
        XCTAssertFalse(p.down("Enter", repeat: false, closeTarget: 7), "Enter is no close key")
        XCTAssertEqual(p.up("Enter"), fwd, "other keys pass through")
        XCTAssertTrue(p.down(back, repeat: false, closeTarget: 7))
        XCTAssertEqual(p.up(esc), dropped, "UP matches its own key")
        XCTAssertEqual(p.up(back), eaten)
        XCTAssertFalse(p.down(esc, repeat: false, closeTarget: 0))
        XCTAssertTrue(p.down(back, repeat: false, closeTarget: 7), "two keys in flight at once")
        XCTAssertEqual(p.up(esc), fwd)
        XCTAssertEqual(p.up(back), eaten)
        XCTAssertTrue(p.down(esc, repeat: false, closeTarget: 7))
        XCTAssertFalse(p.down(esc, repeat: false, closeTarget: 0), "re-decided per press")
        XCTAssertEqual(p.up(esc), fwd)
    }
}
