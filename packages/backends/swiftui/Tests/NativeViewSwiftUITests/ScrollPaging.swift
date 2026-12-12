import CNvAbi
import Foundation
import NativeViewHost
import XCTest
@testable import NativeViewSwiftUI

private func noApp(_ id: UInt32) -> UnsafeRawPointer? { nil }

final class NvScrollPagingTests: XCTestCase {
    override func setUp() {
        super.setUp()
        MockRuntime.shared.reset()
    }

    private func buildScene(
        paging: Bool,
        listenSnap: Bool,
        disabled: Bool = false,
        ancestorDisabled: Bool = false,
        axes: NvScrollAxes = .vertical,
        requestedSeq: UInt32 = 0
    ) -> (root: NodeId, scroller: NodeId) {
        var b = SceneBuilder()
        let root = b.node(rect: CGRect(x: 0, y: 0, width: 300, height: 300))
        let parent = b.node(parent: root, rect: CGRect(x: 0, y: 0, width: 300, height: 300))
        let scroller = b.node(parent: parent, rect: CGRect(x: 0, y: 0, width: 200, height: 200))
        let content = b.node(parent: scroller, rect: CGRect(x: 0, y: 0, width: 600, height: 600))
        b.setChildren(root, [parent])
        b.setChildren(parent, [scroller])
        b.setChildren(scroller, [content])
        b.sparse(NvTables.Scroll.key, words: NvTables.Scroll.words, defaults: NvTables.Scroll.defaults, scroller) { row in
            SceneBuilder.put(&row, NvTables.Scroll.axes, axes.rawValue)
            SceneBuilder.put(&row, NvTables.Scroll.paging, UInt32(paging ? 1 : 0))
            SceneBuilder.put(&row, NvTables.Scroll.requestedScrollSeq, requestedSeq)
            let bits: UInt32 = NvTables.Scroll.Listeners.scroll | (listenSnap ? NvTables.Scroll.Listeners.snap : 0)
            SceneBuilder.setEvents(&row, eventsWord: NvTables.Scroll.eventsWord, bits)
        }
        if ancestorDisabled {
            b.sparse(NvTables.Interaction.key, words: NvTables.Interaction.words, defaults: NvTables.Interaction.defaults, parent) { row in
                SceneBuilder.put(&row, NvTables.Interaction.disabled, UInt32(1))
            }
        }
        if disabled {
            b.sparse(NvTables.Interaction.key, words: NvTables.Interaction.words, defaults: NvTables.Interaction.defaults, scroller) { row in
                SceneBuilder.put(&row, NvTables.Interaction.disabled, UInt32(1))
            }
        }
        MockRuntime.shared.scene = b
        return (root, scroller)
    }

    private func snapEvents() -> [NativeViewSwiftUI.NvEvent] {
        MockRuntime.shared.dispatched.flatMap { $0 }.filter { $0.kind == .scrollSnap }
    }

    @MainActor
    func testDragSettleSnapsPagingContainerAndEmitsScrollSnap() throws {
        let (_, scroller) = buildScene(paging: true, listenSnap: true)
        let controller = try NvSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api)
        MockRuntime.shared.onDispatchEvents = { events in
            for ev in events where ev.kind == .pointerMove {
                MockRuntime.shared.scroll[scroller.raw] = (0, 140)
            }
        }

        let p = controller.scenePointers
        p.sample("t", kind: .touch, at: CGPoint(x: 50, y: 180))
        p.sample("t", kind: .touch, at: CGPoint(x: 50, y: 40))
        XCTAssertTrue(snapEvents().isEmpty, "must not snap before pointer release")

        p.sample("t", kind: .touch, at: CGPoint(x: 50, y: 40), ended: true)
        XCTAssertEqual(MockRuntime.shared.scroll[scroller.raw]?.1 ?? -1, 200, accuracy: 0.5)
        let snaps = snapEvents()
        XCTAssertEqual(snaps.count, 1)
        XCTAssertEqual(snaps[0].nodeId, scroller.raw)
        if case let .scroll(x, y, cw, ch) = snaps[0].payload {
            XCTAssertEqual(x, 0, accuracy: 0.5)
            XCTAssertEqual(y, 200, accuracy: 0.5)
            XCTAssertEqual(cw, 600, accuracy: 0.5)
            XCTAssertEqual(ch, 600, accuracy: 0.5)
        } else {
            XCTFail("expected .scroll payload on .scrollSnap")
        }
    }

    @MainActor
    func testWheelAndCrownScrollDebounceSettleAndHorizontalSnap() throws {
        let (_, scroller) = buildScene(paging: true, listenSnap: true, axes: .horizontal)
        let controller = try NvSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api)
        MockRuntime.shared.dispatchExDisposition = UInt32(NV_POINTER_OUTCOME_CONSUMED)
        MockRuntime.shared.onDispatchEvents = { events in
            for ev in events where ev.kind == .wheel {
                if case let .wheel(dx, dy, _) = ev.payload {
                    let cur = MockRuntime.shared.scroll[scroller.raw] ?? (0, 0)
                    MockRuntime.shared.scroll[scroller.raw] = (max(0, cur.0 + dx), max(0, cur.1 + dy))
                }
            }
        }

        let consumed = controller.dispatchWheel(scroller, delta: CGVector(dx: 130, dy: 0))
        XCTAssertTrue(consumed)
        XCTAssertEqual(controller.pendingScrollSnapNode, scroller)
        XCTAssertTrue(snapEvents().isEmpty, "debounced wheel must wait for settle")

        let exp = expectation(description: "wheel settle debounce fires")
        DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(100)) { exp.fulfill() }
        wait(for: [exp], timeout: 1.0)

        XCTAssertNil(controller.pendingScrollSnapNode)
        XCTAssertEqual(MockRuntime.shared.scroll[scroller.raw]?.0 ?? -1, 200, accuracy: 0.5)
        XCTAssertEqual(snapEvents().count, 1)

        // WatchOS Digital Crown / direct user scroll path also schedules settle.
        MockRuntime.shared.dispatched.removeAll()
        controller.dispatchUserScroll(scroller, by: CGVector(dx: 120, dy: 0))
        XCTAssertEqual(controller.pendingScrollSnapNode, scroller)
        XCTAssertTrue(controller.settlePendingScrollSnap())
        XCTAssertEqual(MockRuntime.shared.scroll[scroller.raw]?.0 ?? -1, 400, accuracy: 0.5)
        XCTAssertEqual(snapEvents().count, 1)
    }

    @MainActor
    func testProgrammaticScrollDoesNotSnapOrEmitAndCancelsPendingTimer() throws {
        let (_, scroller) = buildScene(paging: true, listenSnap: true, requestedSeq: 1)
        let controller = try NvSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api)

        // Programmatic frame sync updates offset & requested_scroll_seq: zero snap.
        MockRuntime.shared.scroll[scroller.raw] = (0, 140)
        _ = buildScene(paging: true, listenSnap: true, requestedSeq: 2)
        MockRuntime.shared.frameId += 1
        controller.pump()
        XCTAssertEqual(controller.store.scrollOffset(for: scroller).y, 140, accuracy: 0.5)
        XCTAssertTrue(snapEvents().isEmpty)

        // Programmatic seek arriving while a wheel settle timer is armed cancels the timer.
        controller.scheduleScrollSnap(scroller, delayMs: 80)
        XCTAssertEqual(controller.pendingScrollSnapNode, scroller)
        _ = buildScene(paging: true, listenSnap: true, requestedSeq: 3)
        MockRuntime.shared.scroll[scroller.raw] = (0, 150)
        MockRuntime.shared.frameId += 1
        controller.pump()
        XCTAssertNil(controller.pendingScrollSnapNode)

        let exp = expectation(description: "cancelled timer must not fire")
        DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(120)) { exp.fulfill() }
        wait(for: [exp], timeout: 1.0)
        XCTAssertEqual(MockRuntime.shared.scroll[scroller.raw]?.1 ?? -1, 150, accuracy: 0.5)
        XCTAssertTrue(snapEvents().isEmpty)
    }

    @MainActor
    func testUnsubscribedNonPagingAndDisabledSuppression() throws {
        // 1. Paging ON + unsubscribed: snaps offset to page, emits zero ScrollSnap.
        do {
            MockRuntime.shared.reset()
            let (_, scroller) = buildScene(paging: true, listenSnap: false)
            let controller = try NvSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api)
            MockRuntime.shared.scroll[scroller.raw] = (0, 140)
            controller.pump()
            XCTAssertTrue(controller.settleScrollSnap(scroller))
            XCTAssertEqual(MockRuntime.shared.scroll[scroller.raw]?.1 ?? -1, 200, accuracy: 0.5)
            XCTAssertTrue(snapEvents().isEmpty)
        }

        // 2. Paging OFF + subscribed: does not snap, emits zero ScrollSnap.
        do {
            MockRuntime.shared.reset()
            let (_, scroller) = buildScene(paging: false, listenSnap: true)
            let controller = try NvSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api)
            MockRuntime.shared.scroll[scroller.raw] = (0, 140)
            controller.pump()
            XCTAssertFalse(controller.settleScrollSnap(scroller))
            XCTAssertEqual(MockRuntime.shared.scroll[scroller.raw]?.1 ?? -1, 140, accuracy: 0.5)
            XCTAssertTrue(snapEvents().isEmpty)
        }

        // 3. Disabled node and disabled ancestor: does not snap, emits zero ScrollSnap.
        for (selfDis, ancDis) in [(true, false), (false, true)] {
            MockRuntime.shared.reset()
            let (_, scroller) = buildScene(paging: true, listenSnap: true, disabled: selfDis, ancestorDisabled: ancDis)
            let controller = try NvSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api)
            MockRuntime.shared.scroll[scroller.raw] = (0, 140)
            controller.pump()
            XCTAssertFalse(controller.settleScrollSnap(scroller))
            XCTAssertEqual(MockRuntime.shared.scroll[scroller.raw]?.1 ?? -1, 140, accuracy: 0.5)
            XCTAssertTrue(snapEvents().isEmpty)
        }
    }

    @MainActor
    func testDetachCancelsPendingSettleTimer() throws {
        let (_, scroller) = buildScene(paging: true, listenSnap: true)
        let controller = try NvSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api)
        MockRuntime.shared.scroll[scroller.raw] = (0, 140)
        controller.pump()
        controller.scheduleScrollSnap(scroller, delayMs: 40)
        XCTAssertEqual(controller.pendingScrollSnapNode, scroller)
        try controller.detach()
        XCTAssertNil(controller.pendingScrollSnapNode)

        let exp = expectation(description: "detached timer stays silent")
        DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(80)) { exp.fulfill() }
        wait(for: [exp], timeout: 1.0)
        XCTAssertTrue(snapEvents().isEmpty)
    }

    @MainActor
    func testUnpairCancelsPendingSettleTimer() throws {
        let (_, scroller) = buildScene(paging: true, listenSnap: true)
        let controller = try NvSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api)
        MockRuntime.shared.scroll[scroller.raw] = (0, 140)
        controller.pump()
        controller.scheduleScrollSnap(scroller, delayMs: 40)
        XCTAssertEqual(controller.pendingScrollSnapNode, scroller)
        try controller.unpair()
        XCTAssertNil(controller.pendingScrollSnapNode)

        let exp = expectation(description: "unpaired timer stays silent")
        DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(80)) { exp.fulfill() }
        wait(for: [exp], timeout: 1.0)
        XCTAssertTrue(snapEvents().isEmpty)
    }

    @MainActor
    func testProgrammaticSeekDuringWheelOrPointerAndMouseHoverDoNotArmSnap() throws {
        let (_, scroller) = buildScene(paging: true, listenSnap: true, requestedSeq: 1)
        let controller = try NvSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api)
        MockRuntime.shared.dispatchExDisposition = UInt32(NV_POINTER_OUTCOME_CONSUMED)

        // 1. Wheel handler that bumps `requested_scroll_seq` must NOT schedule snap.
        MockRuntime.shared.onDispatchEvents = { [self] events in
            for ev in events where ev.kind == .wheel {
                MockRuntime.shared.scroll[scroller.raw] = (0, 140)
                _ = self.buildScene(paging: true, listenSnap: true, requestedSeq: 2)
                MockRuntime.shared.frameId += 1
            }
        }
        _ = controller.dispatchWheel(scroller, delta: CGVector(dx: 0, dy: 10))
        XCTAssertNil(controller.pendingScrollSnapNode)
        XCTAssertEqual(MockRuntime.shared.scroll[scroller.raw]?.1 ?? -1, 140, accuracy: 0.5)
        XCTAssertTrue(snapEvents().isEmpty)

        // 2. Touch drag handler that bumps `requested_scroll_seq` must NOT arm drag snap.
        MockRuntime.shared.onDispatchEvents = { [self] events in
            for ev in events where ev.kind == .pointerMove {
                MockRuntime.shared.scroll[scroller.raw] = (0, 150)
                _ = self.buildScene(paging: true, listenSnap: true, requestedSeq: 3)
                MockRuntime.shared.frameId += 1
            }
        }
        let p = controller.scenePointers
        p.sample("t", kind: .touch, at: CGPoint(x: 50, y: 180))
        p.sample("t", kind: .touch, at: CGPoint(x: 50, y: 40))
        p.sample("t", kind: .touch, at: CGPoint(x: 50, y: 40), ended: true)
        XCTAssertEqual(MockRuntime.shared.scroll[scroller.raw]?.1 ?? -1, 150, accuracy: 0.5)
        XCTAssertTrue(snapEvents().isEmpty)

        // 3. Mouse hover (`buttons: 0`) must NOT arm drag snap even if runtime offset shifts.
        MockRuntime.shared.onDispatchEvents = { events in
            for ev in events where ev.kind == .pointerMove {
                MockRuntime.shared.scroll[scroller.raw] = (0, 130)
            }
        }
        controller.dispatchPointerRaw(
            .pointerMove,
            x: 50,
            y: 60,
            pointerId: 1,
            button: 0,
            buttons: 0,
            pointerType: UInt8(nvPointerTypeMouse)
        )
        controller.dispatchPointerRaw(
            .pointerUp,
            x: 50,
            y: 60,
            pointerId: 1,
            button: 0,
            buttons: 0,
            pointerType: UInt8(nvPointerTypeMouse)
        )
        XCTAssertEqual(MockRuntime.shared.scroll[scroller.raw]?.1 ?? -1, 130, accuracy: 0.5)
        XCTAssertTrue(snapEvents().isEmpty)
    }

    @MainActor
    func testScrollPrepareEventRoundTripAndListenerBit() throws {
        let ev = NativeViewSwiftUI.NvEvent(
            surfaceId: 3,
            nodeId: 42,
            timestampUs: 99,
            kind: .scrollPrepare,
            payload: .scroll(x: 10, y: 600, contentWidth: 320, contentHeight: 900)
        )
        let builder = EventBatchBuilder(events: [ev])
        let decoded = builder.withValidated { $0.decodeEvents() }
        XCTAssertEqual(decoded, [ev])

        var b = SceneBuilder()
        let root = b.node(rect: CGRect(x: 0, y: 0, width: 300, height: 300))
        let scSub = b.node(parent: root, rect: CGRect(x: 0, y: 0, width: 300, height: 150))
        let scUnsub = b.node(parent: root, rect: CGRect(x: 0, y: 150, width: 300, height: 150))
        b.setChildren(root, [scSub, scUnsub])
        b.sparse(NvTables.Scroll.key, words: NvTables.Scroll.words, defaults: NvTables.Scroll.defaults, scSub) { row in
            SceneBuilder.setEvents(&row, eventsWord: NvTables.Scroll.eventsWord, NvTables.Scroll.Listeners.scroll | NvTables.Scroll.Listeners.prepare)
        }
        b.sparse(NvTables.Scroll.key, words: NvTables.Scroll.words, defaults: NvTables.Scroll.defaults, scUnsub) { row in
            SceneBuilder.setEvents(&row, eventsWord: NvTables.Scroll.eventsWord, NvTables.Scroll.Listeners.scroll)
        }
        MockRuntime.shared.scene = b
        let controller = try NvSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api)
        let flags = controller.store.withTables { t -> (Bool, Bool) in
            (t.wantsScrollPrepare(t.scene.index(of: scSub)!), t.wantsScrollPrepare(t.scene.index(of: scUnsub)!))
        }
        XCTAssertEqual(flags?.0, true)
        XCTAssertEqual(flags?.1, false)
    }
}
