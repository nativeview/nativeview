import CNvAbi
import NativeViewHost
import SwiftUI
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

    @MainActor
    func testOwnsNativePointerYieldsAndPreservesLightDismissAndModalBarrier() throws {
        let key = Key64.of("nv.test.native_ptr")
        final class TestNativePtrComponent: NvSwiftUIOverlayComponent, @unchecked Sendable {
            let tableKey: Key64
            init(_ key: Key64) { self.tableKey = key }
            var ownsNativePointer: Bool { true }
            func makeDescriptor(
                tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int,
                nodeId: NodeId, borderBox: CGRect, visibleClip: CGRect?, opacity: Double
            ) -> NvAnyOverlayDescriptor? { nil }
            @MainActor
            func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
                AnyView(EmptyView())
            }
        }

        // 1. Standalone ownsNativePointer control: raw pointerDown/Move/Up yields cleanly (zero raw events).
        var b = SceneBuilder()
        let root = b.node(rect: CGRect(x: 0, y: 0, width: 400, height: 300))
        let ctrl = b.node(parent: root, rect: CGRect(x: 20, y: 20, width: 120, height: 40))
        b.sparse(key, words: 1, defaults: [0], ctrl, primary: true)
        b.setChildren(root, [ctrl])
        MockRuntime.shared.scene = b
        MockRuntime.shared.hitResult = ctrl.raw
        let registry = NvSwiftUIComponentRegistry(overlays: [TestNativePtrComponent(key)])
        let controller = try NvSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api, components: registry)
        controller.store.sync()

        MockRuntime.shared.dispatched = []
        let p = controller.scenePointers
        _ = p.sample(0, kind: .mouse, at: CGPoint(x: 60, y: 40), ended: false, button: 0)
        _ = p.sample(0, kind: .mouse, at: CGPoint(x: 70, y: 40), ended: false, button: 0)
        _ = p.sample(0, kind: .mouse, at: CGPoint(x: 70, y: 40), ended: true, button: 0)
        XCTAssertTrue(dispatched().isEmpty, "ownsNativePointer control must yield raw pointer stream")

        // 2. Non-modal light-dismiss popover open: pressing outside over ownsNativePointer control
        //    yields raw pointerDown AND dispatches non-bubbling "close" to the popover.
        let pop = b.node(parent: root, rect: CGRect(x: 220, y: 20, width: 140, height: 100))
        b.sparse(NvTables.Overlay.key, words: NvTables.Overlay.words, defaults: NvTables.Overlay.defaults, pop) {
            SceneBuilder.put(&$0, NvTables.Overlay.options, NvOverlayFlags.open)
        }
        b.setChildren(root, [ctrl, pop])
        b.addOverlay(
            pop, rect: CGRect(x: 220, y: 20, width: 140, height: 100),
            flags: UInt16(NV_OVERLAY_FLAG_LIGHT_DISMISS), layer: 1, backdropColor: 0
        )
        MockRuntime.shared.scene = b
        MockRuntime.shared.hitResult = ctrl.raw
        controller.store.sync()
        MockRuntime.shared.dispatched = []
        _ = p.sample(0, kind: .mouse, at: CGPoint(x: 60, y: 40), ended: false, button: 0)
        _ = p.sample(0, kind: .mouse, at: CGPoint(x: 60, y: 40), ended: true, button: 0)
        let popEvents = MockRuntime.shared.dispatched.flatMap { $0 }
        XCTAssertFalse(popEvents.contains { $0.kind == .pointerDown }, "raw pointerDown must still yield")
        XCTAssertTrue(popEvents.contains {
            $0.kind == .custom && $0.nodeId == pop.raw && $0.name == "close"
        }, "primary press on ownsNativePointer control outside popover must light-dismiss popover")

        // 3. Modal overlay open: pressing background ownsNativePointer control must NOT yield so
        //    the core modal barrier processes the press.
        b.overlays = []
        b.addOverlay(
            pop, rect: CGRect(x: 220, y: 20, width: 140, height: 100),
            flags: UInt16(NV_OVERLAY_FLAG_MODAL | NV_OVERLAY_FLAG_BACKDROP_SCRIM | NV_OVERLAY_FLAG_LIGHT_DISMISS),
            layer: 2, backdropColor: 0x8000_0000
        )
        MockRuntime.shared.scene = b
        MockRuntime.shared.hitResult = ctrl.raw
        controller.store.sync()
        MockRuntime.shared.dispatched = []
        _ = p.sample(0, kind: .mouse, at: CGPoint(x: 60, y: 40), ended: false, button: 0)
        _ = p.sample(0, kind: .mouse, at: CGPoint(x: 60, y: 40), ended: true, button: 0)
        XCTAssertTrue(dispatched().contains { $0.0 == .pointerDown },
                      "modal barrier must stop ownsNativePointer yield so modal handles the press")

        // 4. Right-click (button 2) over ownsNativePointer control does NOT yield (preserves context menus),
        //    and mouse hover never interleaves a yielded primary mouse drag.
        b.overlays = []
        MockRuntime.shared.scene = b
        MockRuntime.shared.hitResult = ctrl.raw
        controller.store.sync()
        MockRuntime.shared.dispatched = []
        _ = p.sample(0, kind: .mouse, at: CGPoint(x: 60, y: 40), ended: false, button: 2)
        _ = p.sample(0, kind: .mouse, at: CGPoint(x: 60, y: 40), ended: true, button: 2)
        XCTAssertTrue(dispatched().contains { $0.0 == .pointerDown },
                      "secondary button over ownsNativePointer must not yield")

        // Yielded primary mouse drag suppresses intervening hover moves and blurs prior focus.
        let other = b.node(parent: root, rect: CGRect(x: 220, y: 140, width: 100, height: 30))
        b.setChildren(root, [ctrl, other])
        b.focusable = [other.raw]
        MockRuntime.shared.scene = b
        MockRuntime.shared.hitResult = ctrl.raw
        controller.store.sync()
        controller.setFocusedNode(other.raw)
        XCTAssertEqual(controller.focusedNodeId, other.raw)
        MockRuntime.shared.dispatched = []
        _ = p.sample(0, kind: .mouse, at: CGPoint(x: 60, y: 40), ended: false, button: 0)
        p.hover(CGPoint(x: 65, y: 40))
        _ = p.sample(0, kind: .mouse, at: CGPoint(x: 65, y: 40), ended: true, button: 0)
        XCTAssertFalse(dispatched().contains { $0.0 == .pointerMove || $0.0 == .pointerDown },
                       "hover must not interleave a yielded mouse drag")
        XCTAssertEqual(controller.focusedNodeId, 0, "yielded primary press must run focusOnPress to blur prior focus")

        // 5. Escaped NvLeafTextMeasurer returns .zero after LeafMeasureScope deactivates.
        let scope = LeafMeasureScope()
        scope.active = true
        var input = NvLeafMeasureInput()
        input.measure_text = { _, _, _, _, _, outW, outH in
            outW?.pointee = 42
            outH?.pointee = 18
        }
        let scopedMeasurer = NvLeafTextMeasurer(input: input, scope: scope)
        XCTAssertEqual(scopedMeasurer.measure("Hi", fontSize: 14), CGSize(width: 42, height: 18))
        scope.active = false
        XCTAssertEqual(scopedMeasurer.measure("Hi", fontSize: 14), .zero,
                       "escaped NvLeafTextMeasurer must safely return .zero once scope ends")
    }

    /// AppKit trackpad pinch / rotation reach the runtime as untargeted raw `magnify` / `rotate`
    /// samples (`node = 0`): `1 + magnification` (clamped above zero), clockwise radians from
    /// AppKit's counter-clockwise degrees, the gesture phase and modifiers kept; invalid samples and
    /// non-gesture phases are never sent.
    @MainActor
    func testTrackpadSamplesBecomeRawMagnifyAndRotate() throws {
        #if os(macOS)
        XCTAssertEqual(NvAppKitTrackpad.phase(.began), nvTrackpadPhaseBegan)
        XCTAssertEqual(NvAppKitTrackpad.phase(.changed), nvTrackpadPhaseChanged)
        XCTAssertEqual(NvAppKitTrackpad.phase(.ended), nvTrackpadPhaseEnded)
        XCTAssertEqual(NvAppKitTrackpad.phase(.cancelled), nvTrackpadPhaseCancelled)
        XCTAssertNil(NvAppKitTrackpad.phase(.mayBegin))
        XCTAssertNil(NvAppKitTrackpad.phase(.stationary))
        XCTAssertNil(NvAppKitTrackpad.phase([]))
        XCTAssertEqual(NvAppKitTrackpad.scale(magnification: 0), 1)
        XCTAssertEqual(NvAppKitTrackpad.scale(magnification: 0.25), 1.25)
        XCTAssertEqual(NvAppKitTrackpad.scale(magnification: -0.5), 0.5)
        XCTAssertEqual(NvAppKitTrackpad.scale(magnification: -1), 1e-4)
        XCTAssertEqual(NvAppKitTrackpad.scale(magnification: -3), 1e-4)
        XCTAssertTrue(NvAppKitTrackpad.scale(magnification: .nan).isNaN)
        XCTAssertTrue(NvAppKitTrackpad.scale(magnification: -.infinity).isNaN, "never clamped to 1e-4")
        XCTAssertTrue(NvAppKitTrackpad.scale(magnification: 1e300).isNaN, "no out-of-range Float conversion")
        XCTAssertEqual(NvAppKitTrackpad.radians(rotation: 90), -.pi / 2, accuracy: 1e-6, "AppKit CCW degrees -> CW radians")
        XCTAssertEqual(NvAppKitTrackpad.radians(rotation: -45), .pi / 4, accuracy: 1e-6)
        XCTAssertEqual(NvAppKitTrackpad.flags([.command, .option]), [.modMeta, .modAlt])
        XCTAssertEqual(NvAppKitTrackpad.flags([.control, .shift, .capsLock]), [.modCtrl, .modShift])
        #endif

        let controller = try NvSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api)
        let p = controller.scenePointers
        MockRuntime.shared.dispatchExDisposition = UInt32(NV_POINTER_OUTCOME_TARGETED)
        XCTAssertEqual(p.trackpad(.magnify, at: CGPoint(x: 4, y: 6), delta: 1.5, phase: nvTrackpadPhaseBegan,
                                  flags: [.modCtrl, .capture], timestampUs: 9), UInt32(NV_POINTER_OUTCOME_TARGETED))
        p.trackpad(.rotate, at: CGPoint(x: 5, y: 7), delta: -0.25, phase: nvTrackpadPhaseChanged, flags: [], timestampUs: 10)
        p.trackpad(.magnify, at: CGPoint(x: 5, y: 7), delta: 1, phase: nvTrackpadPhaseEnded, flags: [], timestampUs: 11)
        MockRuntime.shared.dispatchExDisposition = UInt32(NV_POINTER_OUTCOME_CONSUMED)
        // Refused before dispatch: a non-positive scale, a non-finite delta, an out-of-range phase.
        XCTAssertEqual(p.trackpad(.magnify, at: .zero, delta: 0, phase: nvTrackpadPhaseChanged, flags: [], timestampUs: nil), 0)
        XCTAssertEqual(p.trackpad(.rotate, at: .zero, delta: .infinity, phase: nvTrackpadPhaseChanged, flags: [], timestampUs: nil), 0)
        XCTAssertEqual(p.trackpad(.rotate, at: .zero, delta: 0, phase: nvTrackpadPhaseCancelled + 1, flags: [], timestampUs: nil), 0)
        let events = MockRuntime.shared.dispatched.flatMap { $0 }
        XCTAssertEqual(events.map(\.kind), [.magnify, .rotate, .magnify])
        XCTAssertTrue(events.allSatisfy { $0.nodeId == 0 }, "untargeted raw samples: the core hit-tests the focal point")
        XCTAssertEqual(events.map(\.timestampUs), [9, 10, 11])
        XCTAssertEqual(events.map(\.payload), [
            .trackpad(x: 4, y: 6, delta: 1.5, phase: nvTrackpadPhaseBegan, modifiers: UInt8(nvEventFlagModCtrl)),
            .trackpad(x: 5, y: 7, delta: -0.25, phase: nvTrackpadPhaseChanged),
            .trackpad(x: 5, y: 7, delta: 1, phase: nvTrackpadPhaseEnded),
        ])
    }

    /// `cancelAll` (dismantle, window detach) cancels every begun trackpad gesture at its last focal
    /// point; an ended gesture is not cancelled again; the SwiftUI codec validates targeted trackpad
    /// events like raw ones and never carries `MOD_REPEAT`.
    @MainActor
    func testTrackpadStreamsCancelAndCodecValidation() throws {
        let controller = try NvSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api)
        let p = controller.scenePointers
        p.trackpad(.magnify, at: CGPoint(x: 1, y: 2), delta: 1.2, phase: nvTrackpadPhaseBegan, flags: [], timestampUs: 1)
        p.trackpad(.rotate, at: CGPoint(x: 3, y: 4), delta: 0.1, phase: nvTrackpadPhaseBegan, flags: [], timestampUs: 2)
        p.trackpad(.rotate, at: CGPoint(x: 3, y: 4), delta: 0, phase: nvTrackpadPhaseEnded, flags: [], timestampUs: 3)
        // A refused sample (non-finite delta) starts nothing.
        p.trackpad(.rotate, at: CGPoint(x: 5, y: 5), delta: .nan, phase: nvTrackpadPhaseBegan, flags: [], timestampUs: 4)
        XCTAssertTrue(p.hasActiveStreams)
        MockRuntime.shared.dispatched = []
        p.cancelAll()
        p.cancelAll()
        XCTAssertFalse(p.hasActiveStreams)
        let cancels = MockRuntime.shared.dispatched.flatMap { $0 }
        XCTAssertEqual(cancels.map(\.kind), [.magnify], "only the still-active pinch is cancelled, once")
        XCTAssertEqual(cancels.first?.payload, .trackpad(x: 3, y: 4, delta: 1, phase: nvTrackpadPhaseCancelled))

        var batch = EventBatchBuilder()
        let repeatCtrl = UInt8(nvEventFlagModCtrl | nvEventFlagModRepeat)
        batch.push(NvEvent(surfaceId: 1, nodeId: 7, timestampUs: 1, kind: .magnify,
                           payload: .trackpad(x: 1, y: 1, delta: 2, phase: nvTrackpadPhaseBegan, modifiers: repeatCtrl)))
        batch.push(NvEvent(surfaceId: 1, nodeId: 7, timestampUs: 1, kind: .magnify,
                           payload: .trackpad(x: 1, y: 1, delta: -2, phase: nvTrackpadPhaseBegan)))
        batch.push(NvEvent(surfaceId: 1, nodeId: 7, timestampUs: 1, kind: .rotate,
                           payload: .trackpad(x: .nan, y: 1, delta: 0.5, phase: nvTrackpadPhaseBegan)))
        batch.push(NvEvent(surfaceId: 1, nodeId: 7, timestampUs: 1, kind: .rotate,
                           payload: .trackpad(x: 1, y: 1, delta: 0.5, phase: nvTrackpadPhaseCancelled + 1)))
        XCTAssertEqual(batch.count, 1, "invalid targeted trackpad events are refused like raw ones")
        let decoded = try batch.withRawBatch { raw in try EventBatchReader.validate(batch: raw).decodeEvent(at: 0) }
        XCTAssertEqual(decoded?.nodeId, 7)
        XCTAssertEqual(decoded?.payload, .trackpad(x: 1, y: 1, delta: 2, phase: nvTrackpadPhaseBegan,
                                                   modifiers: UInt8(nvEventFlagModCtrl)))
    }
}
