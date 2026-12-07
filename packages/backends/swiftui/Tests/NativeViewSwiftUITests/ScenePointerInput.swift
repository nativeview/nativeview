import CNvAbi
import NativeViewHost
import XCTest
@testable import NativeViewSwiftUI

private func noApp(_ id: UInt32) -> UnsafeRawPointer? { nil }

/// The SwiftUI canvas's raw pointer path (Rank 5 P5b): every contact reaches the runtime as an
/// untargeted raw sample (`node = 0`), contacts get stable W3C ids (mouse 1, touches from 2), the
/// first sample of a contact is its down, a hover never interleaves a pressed mouse, and the
/// `dispatch_events_ex` pointer outcome comes back to the caller.
final class NvScenePointerInputTests: XCTestCase {
    override func setUp() {
        super.setUp()
        MockRuntime.shared.reset()
    }

    /// `(kind, node, x)` of every dispatched event, flattened.
    private func dispatched() -> [(NvEventKind, UInt32, Float)] {
        MockRuntime.shared.dispatched.flatMap { $0 }.map { e in
            if case let .pointer(x, _, _, _) = e.payload { return (e.kind, e.nodeId, x) }
            return (e.kind, e.nodeId, -1)
        }
    }

    @MainActor
    func testContactsBecomeRawSamplesWithStableIds() throws {
        let controller = try NvSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api)
        let p = controller.scenePointers
        p.sample("a", kind: .touch, at: CGPoint(x: 10, y: 20))
        p.sample("b", kind: .touch, at: CGPoint(x: 30, y: 20))
        p.sample("a", kind: .touch, at: CGPoint(x: 12, y: 20))
        p.sample("a", kind: .touch, at: CGPoint(x: 12, y: 20), ended: true)
        p.sample("b", kind: .touch, at: CGPoint(x: 30, y: 20), cancelled: true)
        // A contact that ends before it began is dropped (never a lone up).
        p.sample("c", kind: .touch, at: .zero, ended: true)
        let events = dispatched()
        XCTAssertEqual(events.map(\.0), [.pointerDown, .pointerDown, .pointerMove, .pointerUp, .pointerCancel])
        XCTAssertTrue(events.allSatisfy { $0.1 == 0 }, "untargeted raw samples: the core hit-tests")
        XCTAssertEqual(events.map(\.2), [10, 30, 12, 12, 30])
    }

    @MainActor
    func testMouseIsPointerOneAndHoverWaitsForTheRelease() throws {
        let controller = try NvSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api)
        let p = controller.scenePointers
        p.hover(CGPoint(x: 1, y: 1))
        p.sample(0, kind: .mouse, at: CGPoint(x: 2, y: 2))
        p.hover(CGPoint(x: 3, y: 3))  // the drag already moves the pressed mouse
        p.sample(0, kind: .mouse, at: CGPoint(x: 4, y: 4), ended: true)
        p.hover(nil)
        XCTAssertEqual(dispatched().map(\.0), [.pointerMove, .pointerDown, .pointerUp, .pointerLeave])
    }

    @MainActor
    func testCancelAllEndsEveryContactAndTheOutcomeComesBack() throws {
        let controller = try NvSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api)
        MockRuntime.shared.dispatchExDisposition = UInt32(NV_POINTER_OUTCOME_CONSUMED) | UInt32(NV_INPUT_DISPOSITION_CONSUMED)
        let outcome = controller.dispatchPointerRaw(
            .pointerDown, x: 5, y: 5, pointerId: 2, pointerType: UInt8(nvPointerTypeTouch))
        XCTAssertEqual(outcome, UInt32(NV_POINTER_OUTCOME_CONSUMED), "the disposition bits are masked off")
        MockRuntime.shared.dispatched = []
        let p = controller.scenePointers
        p.sample("x", kind: .touch, at: .zero)
        p.sample("y", kind: .pen, at: .zero)
        p.cancelAll()
        p.cancelAll()
        XCTAssertEqual(dispatched().map(\.0), [.pointerDown, .pointerDown, .pointerCancel, .pointerCancel])
    }

    @MainActor
    func testW3CButtonsBitmaskAndClaimedStreamLifecycle() throws {
        XCTAssertEqual(NvScenePointerForwarder.w3cButtons(for: 0), 1)
        XCTAssertEqual(NvScenePointerForwarder.w3cButtons(for: 2), 2)
        XCTAssertEqual(NvScenePointerForwarder.w3cButtons(for: 1), 4)

        let controller = try NvSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api)
        let p = controller.scenePointers
        MockRuntime.shared.dispatchExDisposition = UInt32(NV_POINTER_OUTCOME_TARGETED)
        _ = p.sample("s", kind: .touch, at: CGPoint(x: 1, y: 1))
        XCTAssertFalse(p.isClaimingStream)
        MockRuntime.shared.dispatchExDisposition = UInt32(NV_POINTER_OUTCOME_CLAIMED)
        let outcome = p.sample("s", kind: .touch, at: CGPoint(x: 2, y: 1))
        XCTAssertEqual(outcome, UInt32(NV_POINTER_OUTCOME_CLAIMED))
        XCTAssertTrue(p.isClaimingStream)
        p.cancelAll()
        XCTAssertFalse(p.isClaimingStream)
    }
}
