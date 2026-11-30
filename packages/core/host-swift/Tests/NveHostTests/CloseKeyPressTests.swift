import XCTest
@testable import NveHost

/// `CloseKeyPress`: consumption is decided on the first DOWN and kept for repeats and the UP (the
/// same cases as the Java `CloseKeyPressTest` and the Dart suite).
final class CloseKeyPressTests: XCTestCase {
    func testConsumptionIsDecidedOnTheFirstDownAndKeptThroughTheUp() {
        let esc = CloseRequestKey.escape, back = CloseRequestKey.goBack
        var p = CloseKeyPress()
        XCTAssertFalse(p.down(esc, repeat: false, closeTarget: 0), "no close target")
        XCTAssertFalse(p.up(esc))
        XCTAssertTrue(p.down(esc, repeat: false, closeTarget: 7), "owned DOWN")
        XCTAssertTrue(p.down(esc, repeat: true, closeTarget: 0), "repeat follows the first DOWN, not the current fact")
        XCTAssertTrue(p.up(esc), "UP follows the DOWN although the overlay closed")
        XCTAssertFalse(p.up(esc), "a lone UP is never consumed")
        var orphan = CloseKeyPress()
        XCTAssertFalse(orphan.down(back, repeat: true, closeTarget: 7), "orphan repeat")
        XCTAssertFalse(p.down("Enter", repeat: false, closeTarget: 7), "Enter is no close key")
        XCTAssertFalse(p.up("Enter"))
        XCTAssertTrue(p.down(back, repeat: false, closeTarget: 7))
        XCTAssertFalse(p.up(esc), "UP matches its own key")
        XCTAssertTrue(p.up(back))
        XCTAssertTrue(p.down(esc, repeat: false, closeTarget: 7))
        XCTAssertFalse(p.down(esc, repeat: false, closeTarget: 0), "re-decided per press")
        XCTAssertFalse(p.up(esc))
    }
}
