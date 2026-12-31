import XCTest
@testable import NativeViewHost

/// The press that moves the focus, over the generated vectors of the Rust reference ([INV:press-focus-conformance]).
final class FocusPressTests: XCTestCase {
    func testItGoesWhereTheReferenceSays() throws {
        XCTAssertFalse(pressFocusTargetVectors.isEmpty)
        for vector in pressFocusTargetVectors {
            let scene = VectorScene(
                parents: vector.nodes.map(\.parent),
                tables: [(NvTables.Interaction.key, Int(NvTables.Interaction.words), NvTables.Interaction.defaults)]
            )
            for (at, node) in vector.nodes.enumerated() {
                scene.facts.focusable[at + 1] = node.isFocusable ? 1 : 0
                if node.keepsFocus { scene.set(0, at + 1, NvTables.Interaction.keepFocusOnPress, 1) }
            }
            let reader = try scene.open()
            for press in vector.presses {
                XCTAssertEqual(
                    reader.pressFocusTarget(hit: NodeId(raw: press.hit), current: NodeId(raw: press.focused)).raw, press.target,
                    "\(vector.name): a press on \(press.hit) while \(press.focused) has the focus"
                )
            }
        }
    }

    func testItIsThePressOfTheReference() throws {
        XCTAssertFalse(pressFocusGestureVectors.isEmpty)
        for vector in pressFocusGestureVectors {
            var press = FocusPress(slop: vector.slop, longPressMs: vector.longPressMs)
            for (at, sample) in vector.samples.enumerated() {
                let event = try XCTUnwrap(InteractionEventId(rawValue: UInt32(sample.event)))
                let s = FocusPress.Sample(
                    event, id: sample.id, pointerType: UInt32(sample.pointerType), button: Int(sample.button),
                    x: sample.x, y: sample.y, timestampUs: sample.timestampUs
                )
                XCTAssertEqual(press.before(s), sample.before, "\(vector.name): before the app hears of sample \(at)")
                XCTAssertEqual(press.after(s, outcome: sample.outcome), sample.after, "\(vector.name): after the app heard of sample \(at)")
            }
        }
    }

    func testDefaultsAndClear() {
        func finger(_ event: InteractionEventId, _ x: Float, _ ms: UInt64) -> FocusPress.Sample {
            FocusPress.Sample(event, id: 7, pointerType: nvPointerTypeTouch, x: x, y: 0, timestampUs: ms * 1_000)
        }
        var press = FocusPress()
        XCTAssertFalse(press.before(finger(.pointerDown, 0, 0)))
        XCTAssertTrue(press.before(finger(.pointerUp, Float(NvGesturePolicy.touchSlopDp), UInt64(NvGesturePolicy.longPressMs) - 1)))
        XCTAssertFalse(press.before(finger(.pointerDown, 0, 0)))
        press.clear()
        XCTAssertFalse(press.before(finger(.pointerUp, 0, 10)))
        XCTAssertFalse(press.before(finger(.pointerDown, 0, 20)))
        XCTAssertTrue(press.before(finger(.pointerUp, 0, 30)))
    }
}
