#if os(iOS)
import CNvAbi
import NativeViewAppleSurface
import UIKit
import XCTest

/// Stands in for `NvAppleComponentHost` and records the raw samples the recognizer forwards.
private final class SampleRecorder: NSObject {
    struct Sample: Equatable {
        let kind: NvInteractionEvent.RawValue
        let id: UInt32
        let point: CGPoint
    }

    var samples: [Sample] = []
    var outcome: UInt32 = 0

    @objc var hasOpenTopLayerOverlay: Bool { false }

    @objc(_dispatchPointerRawKind:point:inView:pointerId:pointerType:button:buttons:pressure:timestampUs:)
    func dispatch(
        kind: NvInteractionEvent.RawValue, point: CGPoint, view: UIView?, pointerId: UInt32, pointerType: UInt8,
        button: UInt8, buttons: UInt16, pressure: Float, timestampUs: UInt64
    ) -> UInt32 {
        samples.append(Sample(kind: kind, id: pointerId, point: point))
        return outcome
    }
}

private final class FakeTouch: UITouch {
    var at = CGPoint.zero
    override func location(in view: UIView?) -> CGPoint { at }
    override var view: UIView? { nil }
}

/// Every pointer DOWN the touch recognizer forwards must end in exactly one UP or CANCEL.
@MainActor
final class NvTouchContactTests: XCTestCase {
    private let root = UIView(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
    private let host = SampleRecorder()
    private let down = NV_INTERACTION_EVENT_POINTER_DOWN.rawValue
    private let move = NV_INTERACTION_EVENT_POINTER_MOVE.rawValue
    private let up = NV_INTERACTION_EVENT_POINTER_UP.rawValue
    private let cancel = NV_INTERACTION_EVENT_POINTER_CANCEL.rawValue

    private func makeRecognizer() throws -> UIGestureRecognizer {
        let type = try XCTUnwrap(NSClassFromString("NvAppleTopLayerPressRecognizer") as? UIGestureRecognizer.Type)
        let recognizer = type.init(target: nil, action: nil)
        recognizer.setValue(host, forKey: "nvHost")
        root.addGestureRecognizer(recognizer)
        return recognizer
    }

    private func touch(_ x: CGFloat, _ y: CGFloat) -> FakeTouch {
        let t = FakeTouch()
        t.at = CGPoint(x: x, y: y)
        return t
    }

    func testResetCancelsAContactAnotherRecognizerTookOver() throws {
        let r = try makeRecognizer()
        let t = touch(200, 700)
        r.touchesBegan([t], with: UIEvent())
        t.at = CGPoint(x: 200, y: 640)
        r.touchesMoved([t], with: UIEvent())
        r.reset()

        XCTAssertEqual(host.samples.map(\.kind), [down, move, cancel])
        XCTAssertEqual(Set(host.samples.map(\.id)).count, 1)
        XCTAssertEqual(host.samples.last?.point, CGPoint(x: 200, y: 640), "the cancel reports the last known point")
        r.reset()
        XCTAssertEqual(host.samples.count, 3, "a second reset has nothing left to cancel")
    }

    func testResetCancelsEveryRemainingFinger() throws {
        let r = try makeRecognizer()
        let (a, b, c) = (touch(10, 10), touch(20, 20), touch(30, 30))
        r.touchesBegan([a], with: UIEvent())
        r.touchesBegan([b], with: UIEvent())
        r.touchesBegan([c], with: UIEvent())
        r.touchesEnded([b], with: UIEvent())
        let ids = host.samples.prefix(3).map(\.id)
        r.reset()

        let ended = host.samples.dropFirst(3)
        XCTAssertEqual(ended.first?.kind, up)
        XCTAssertEqual(ended.first?.id, ids[1])
        XCTAssertEqual(ended.dropFirst().map(\.kind), [cancel, cancel])
        XCTAssertEqual(Set(ended.dropFirst().map(\.id)), [ids[0], ids[2]])
    }

    func testEndedAndCancelledContactsAreNotCancelledAgain() throws {
        let r = try makeRecognizer()
        let a = touch(10, 10)
        r.touchesBegan([a], with: UIEvent())
        r.touchesEnded([a], with: UIEvent())
        r.reset()
        let b = touch(20, 20)
        r.touchesBegan([b], with: UIEvent())
        r.touchesCancelled([b], with: UIEvent())
        r.reset()
        XCTAssertEqual(host.samples.map(\.kind), [down, up, down, cancel])
    }

    /// UIKit does not reset a `Possible` recognizer it detaches: closing the sheet, popover or zoom
    /// destination under a resting finger must end that contact itself.
    func testRemovingTheRecognizerCancelsItsContacts() throws {
        typealias Remove = @convention(c) (UIGestureRecognizer) -> Void
        let symbol = try XCTUnwrap(dlsym(UnsafeMutableRawPointer(bitPattern: -2), "nv_apple_remove_top_layer_press"))
        let remove = unsafeBitCast(symbol, to: Remove.self)
        let r = try makeRecognizer()
        r.touchesBegan([touch(10, 10)], with: UIEvent())
        remove(r)
        XCTAssertNil(r.view)
        XCTAssertEqual(host.samples.map(\.kind), [down, cancel])
        r.reset()
        XCTAssertEqual(host.samples.count, 2)
    }

    func testResetCancelsAClaimedContact() throws {
        host.outcome = UInt32(NV_POINTER_OUTCOME_CLAIMED)
        let r = try makeRecognizer()
        r.touchesBegan([touch(10, 10)], with: UIEvent())
        r.reset()
        XCTAssertEqual(host.samples.map(\.kind), [down, cancel])
        XCTAssertFalse(r.cancelsTouchesInView)
    }

    func testEndedClaimsWhenCoreClaimsOnRelease() throws {
        let r = try makeRecognizer()
        let t = touch(121, 743)
        host.outcome = 0
        r.touchesBegan([t], with: UIEvent())
        XCTAssertEqual(r.state, .possible)
        host.outcome = UInt32(NV_POINTER_OUTCOME_CLAIMED | NV_POINTER_OUTCOME_PRESSED)
        r.touchesEnded([t], with: UIEvent())
        XCTAssertEqual(r.state, .ended)
        XCTAssertTrue(r.cancelsTouchesInView, "must stay true until UIKit reads it and calls reset()")
        r.reset()
        XCTAssertFalse(r.cancelsTouchesInView)
    }

    func testMultiTouchClaimOnFirstReleaseTransitionsToBeganThenChanged() throws {
        let r = try makeRecognizer()
        let (a, b) = (touch(121, 743), touch(281, 743))
        host.outcome = 0
        r.touchesBegan([a], with: UIEvent())
        r.touchesBegan([b], with: UIEvent())
        XCTAssertEqual(r.state, .possible)
        host.outcome = UInt32(NV_POINTER_OUTCOME_CLAIMED | NV_POINTER_OUTCOME_PRESSED)
        r.touchesEnded([a], with: UIEvent())
        XCTAssertEqual(r.state, .began, "second contact still live: must enter .began, not stay .possible")
        XCTAssertTrue(r.cancelsTouchesInView)
        host.outcome = 0
        b.at = CGPoint(x: 285, y: 743)
        r.touchesMoved([b], with: UIEvent())
        XCTAssertEqual(r.state, .changed)
        r.touchesEnded([b], with: UIEvent())
        XCTAssertEqual(r.state, .ended)
        r.reset()
        XCTAssertFalse(r.cancelsTouchesInView)
    }

    func testConcurrentRecognizersNeverShareAContactId() throws {
        let page = try makeRecognizer()
        let sheet = try makeRecognizer()
        page.touchesBegan([touch(10, 10)], with: UIEvent())
        sheet.touchesBegan([touch(20, 20)], with: UIEvent())
        XCTAssertNotEqual(host.samples[0].id, host.samples[1].id)
        page.reset()
        XCTAssertEqual(host.samples.last?.id, host.samples[0].id)
    }
}
#endif
