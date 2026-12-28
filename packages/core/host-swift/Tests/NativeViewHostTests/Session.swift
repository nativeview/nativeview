import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import XCTest

private final class RecordingMeasurer: NvTextMeasuring {
    var calls: [(text: String, size: Float, weight: UInt16, maxWidth: CGFloat, family: String)] = []

    func measure(paragraph: NvTextParagraphView, maxWidth: CGFloat) -> CGSize {
        let run = paragraph.runs?.pointee
        let family = run.map { r in
            String(decoding: UnsafeBufferPointer(start: paragraph.font_families_slab.ptr, count: paragraph.font_families_slab.len)
                .dropFirst(Int(r.font_family_off)).prefix(Int(r.font_family_len)), as: UTF8.self)
        }
        calls.append((RecordingRuntime.text(paragraph.text), run?.font_size ?? 0, run?.font_weight ?? 0, maxWidth, family ?? ""))
        return CGSize(width: 12.5, height: 30)
    }

    func hitTest(paragraph: NvTextParagraphView, boxWidth: CGFloat, point: CGPoint) -> UInt32 { boxWidth == .infinity ? 7 : 8 }
}

/// `NvRuntimeSession` against a recording vtable: every wrapper's arguments, results, errors, and
/// callback lifetimes.
final class RuntimeSessionTests: XCTestCase {
    private var log: RecordingRuntime.Log {
        get { RecordingRuntime.shared.log }
        set { RecordingRuntime.shared.log = newValue }
    }

    override func setUp() {
        super.setUp()
        RecordingRuntime.shared.reset()
    }

    private func makeSession() throws -> NvRuntimeSession {
        try NvRuntimeSession(api: RecordingRuntime.api, size: CGSize(width: 200, height: 300))
    }

    private func status(_ code: some RawRepresentable<UInt32>) -> Int32 { Int32(code.rawValue) }

    func testValidatesTheVtableAndOwnsTheHandle() throws {
        XCTAssertThrowsError(try NvRuntimeSession(api: nil)) { XCTAssertEqual($0 as? NvRuntimeError, .runtimeUnavailable) }
        for corrupt: (inout NvRuntimeApi) -> Void in [
            { $0.abi_version += 1 }, { $0.schema_hash ^= 1 }, { $0.struct_size -= 8 },
            { $0.resource_payload = nil }, { $0.set_paragraph_measurer = nil }, { $0.last_error = nil },
        ] {
            try RecordingRuntime.withApi(corrupt) { api in
                XCTAssertFalse(NvRuntimeSession.isCompatible(api))
                XCTAssertThrowsError(try NvRuntimeSession(api: api)) { XCTAssertEqual($0 as? NvRuntimeError, .abiMismatch) }
            }
        }
        try RecordingRuntime.withApi({ $0.create = { _ in nil } }) { api in
            XCTAssertThrowsError(try NvRuntimeSession(api: api)) { XCTAssertEqual($0 as? NvRuntimeError, .createFailed) }
        }
        XCTAssertEqual(log.creates, 0)
        do {
            let session = try makeSession()
            XCTAssertTrue(try session.tick(dt: 0.016))
            log.tickChanged = false
            XCTAssertFalse(try session.tick())
        }
        XCTAssertEqual([log.creates, log.destroys], [1, 1])
    }

    /// A runtime that reports a length without bytes must not trap the host.
    func testAResourceWithoutBytesIsEmpty() throws {
        try RecordingRuntime.withApi({
            $0.resource_payload = { _, _, kind, out in
                kind?.pointee = 7
                out?.pointee = NvBufferSlice(ptr: nil, len: 64)
                return Int32(NV_RUNTIME_OK.rawValue)
            }
        }) { api in
            let session = try NvRuntimeSession(api: api)
            try session.withScene { scene in
                XCTAssertEqual(try session.resource(1, in: scene).bytes, [])
            }
        }
    }

    func testIsTheDefaultServiceTransportWhileItLives() throws {
        defer { NvServiceRegistry.shared.setDefaultTransport(nil) }
        NvServiceRegistry.shared.setDefaultTransport(nil)
        var session: NvRuntimeSession? = try makeSession()
        XCTAssertNotNil(session)
        XCTAssertNotNil(NvServiceRegistry.shared.defaultTransport())
        session = nil
        XCTAssertNil(NvServiceRegistry.shared.defaultTransport())

        // Interleaved: closing earlier session A keeps later session B active, closing B clears.
        var first: NvRuntimeSession? = try makeSession()
        XCTAssertNotNil(first)
        let txFirst = NvServiceRegistry.shared.defaultTransport() as AnyObject?
        var second: NvRuntimeSession? = try makeSession()
        XCTAssertNotNil(second)
        let txSecond = NvServiceRegistry.shared.defaultTransport() as AnyObject?
        XCTAssertTrue(txFirst !== txSecond)
        first = nil
        XCTAssertTrue((NvServiceRegistry.shared.defaultTransport() as AnyObject?) === txSecond)
        second = nil
        XCTAssertNil(NvServiceRegistry.shared.defaultTransport())

        // Nested: closing later session B restores earlier live session A, closing A clears.
        var outer: NvRuntimeSession? = try makeSession()
        XCTAssertNotNil(outer)
        let txOuter = NvServiceRegistry.shared.defaultTransport() as AnyObject?
        var inner: NvRuntimeSession? = try makeSession()
        XCTAssertNotNil(inner)
        let txInner = NvServiceRegistry.shared.defaultTransport() as AnyObject?
        XCTAssertTrue(txOuter !== txInner)
        inner = nil
        XCTAssertTrue((NvServiceRegistry.shared.defaultTransport() as AnyObject?) === txOuter)
        outer = nil
        XCTAssertNil(NvServiceRegistry.shared.defaultTransport())
    }

    func testDispatchExSplitsTheDispositionFromThePointerOutcome() throws {
        let session = try makeSession()
        let empty = NvEventBatch(events: nil, bytes: nil, event_count: 0, bytes_len: 0)
        log.disposition = UInt32(NV_INPUT_DISPOSITION_PASS_THROUGH)
        let passed = try session.dispatchEx(empty)
        XCTAssertFalse(passed.changed)
        XCTAssertEqual(passed.disposition, UInt32(NV_INPUT_DISPOSITION_PASS_THROUGH))

        log.dispatchChanged = 1
        log.disposition = UInt32(NV_INPUT_DISPOSITION_CONSUMED)
        let consumed = try session.dispatchEx(empty)
        XCTAssertTrue(consumed.changed)
        XCTAssertEqual(consumed.disposition, UInt32(NV_INPUT_DISPOSITION_CONSUMED))

        log.disposition = UInt32(NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT)
            | UInt32(NV_POINTER_OUTCOME_TARGETED) | UInt32(NV_POINTER_OUTCOME_MODAL_BARRIER)
        let prevented = try session.dispatchEx(empty)
        XCTAssertTrue(prevented.changed)
        XCTAssertEqual(prevented.disposition, UInt32(NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT))
        XCTAssertEqual(prevented.pointerOutcome, UInt32(NV_POINTER_OUTCOME_TARGETED) | UInt32(NV_POINTER_OUTCOME_MODAL_BARRIER))

        log.failNext = status(NV_RUNTIME_INVALID_ARG)
        log.lastError = "bad batch"
        XCTAssertThrowsError(try session.dispatchEx(empty)) {
            XCTAssertEqual($0 as? NvRuntimeError, .status(code: status(NV_RUNTIME_INVALID_ARG), message: "bad batch"))
        }
    }

    func testGestureSettingsAndTickEx() throws {
        let session = try makeSession()
        try session.setGestureSettings(NvGestureSettings(
            touch_slop_dp: 9, mouse_drag_slop_px: 0, long_press_ms: 0, double_tap_ms: 0, min_fling_dp_s: 0, max_pointers: 2))
        try session.setGestureSettings(nil)
        XCTAssertEqual(log.gestureSettings.map { $0?.max_pointers }, [2, nil])

        log.tickOutcome = NvTickOutcome(changed: 0, demand: UInt32(NV_TICK_DEMAND_IDLE), next_tick_ms: 0, flags: 0)
        let idle = try session.tickEx(dt: 0.016, nowMs: 1000)
        XCTAssertFalse(idle.changed)
        XCTAssertEqual([idle.demand, idle.nextTickMs], [UInt32(NV_TICK_DEMAND_IDLE), 0])
        log.tickOutcome = NvTickOutcome(changed: 1, demand: UInt32(NV_TICK_DEMAND_AFTER_MS), next_tick_ms: 450, flags: 0)
        let later = try session.tickEx(dt: 0.016, nowMs: 1016)
        XCTAssertTrue(later.changed)
        XCTAssertEqual([later.demand, later.nextTickMs], [UInt32(NV_TICK_DEMAND_AFTER_MS), 450])
        XCTAssertEqual(log.ticks.map(\.nowMs), [1000, 1016])
        log.failNext = status(NV_RUNTIME_BUSY)
        log.lastError = "scene busy"
        XCTAssertThrowsError(try session.tickEx(dt: 0.016, nowMs: 1032)) {
            XCTAssertEqual($0 as? NvRuntimeError, .status(code: status(NV_RUNTIME_BUSY), message: "scene busy"))
        }
    }

    func testStatusErrorsCarryLastErrorAndSceneBorrowsAreBalanced() throws {
        let session = try makeSession()
        log.failNext = Int32(NvRuntimeError.busy)
        log.lastError = "scene busy — 🚧"
        XCTAssertThrowsError(try session.tick()) {
            XCTAssertEqual($0 as? NvRuntimeError, .status(code: Int32(NvRuntimeError.busy), message: "scene busy — 🚧"))
        }
        XCTAssertEqual(try session.withScene { $0.nodeCapacity }, 2)
        struct BodyFailed: Error {}
        XCTAssertThrowsError(try session.withScene { _ in throw BodyFailed() }) { XCTAssertTrue($0 is BodyFailed) }
        log.schema ^= 1
        XCTAssertThrowsError(try session.withScene { _ in }) {
            guard case .scene(.schemaMismatch)? = $0 as? NvRuntimeError else { return XCTFail("\($0)") }
        }
        XCTAssertEqual(log.acquires, 3)
        XCTAssertEqual(log.acquires, log.releases, "every acquire is released, also when validation or the body fails")
    }

    func testPropsReachTheRuntimeAsOneMap() throws {
        let session = try makeSession()
        let props = try DynamicValue(any: ["title": "A", "count": 1, "tags": ["x"]] as [String: Any])
        XCTAssertTrue(try session.setProps(props))
        XCTAssertTrue(try session.setProps(try DynamicValue(any: [String: Any]())))
        XCTAssertEqual(log.props, [props, try DynamicValue(any: [String: Any]())])
        XCTAssertThrowsError(try session.setProps(try DynamicValue(any: [1]))) {
            XCTAssertEqual($0 as? BinError, .unexpectedTag(expected: .map, actual: .array))
        }
        XCTAssertEqual(log.props.count, 2, "only maps are props")
    }

    func testStatePatchesPairingAndModules() throws {
        let session = try makeSession()
        XCTAssertEqual(try session.snapshotState(), Data(), "a stateless app")
        log.state = [1, 2, 3]
        XCTAssertEqual(try session.snapshotState(), Data([1, 2, 3]))
        try session.restoreState(Data([9, 8]))
        XCTAssertEqual(log.restored, [9, 8])
        let patch = Data("NV_HOT_PATCH\0\0\0\0".utf8)
        XCTAssertTrue(try session.applyHotPatch(patch))
        XCTAssertEqual(log.patches, [Array(patch)])
        try session.pairConnect(uri: "nv://pair?host=127.0.0.1&ws=8092", token: "t")
        XCTAssertEqual(log.paired?.uri, "nv://pair?host=127.0.0.1&ws=8092")
        XCTAssertEqual(log.paired?.token, "t")
        XCTAssertTrue(session.isPaired)
        try session.pairDisconnect()
        XCTAssertFalse(session.isPaired)
        try session.loadAppModule(path: "/apps/ä.dylib", carryState: false)
        try session.loadAppModule(path: "/apps/ä.dylib", carryState: true)
        XCTAssertEqual(log.loads.map(\.path), ["/apps/ä.dylib", "/apps/ä.dylib"])
        XCTAssertEqual(log.loads.map(\.carry), [0, 1])
    }

    func testResourcesAreBorrowedAndCheckedByKind() throws {
        let session = try makeSession()
        let payload: [UInt8] = [0, 0, 0, 0, 3, 0, 0, 0, 0x61, 0x2E, 0x62, 0]
        try payload.withUnsafeBufferPointer { bytes in
            log.resources = [5: (0x1234, bytes), 6: (0x1234, UnsafeBufferPointer(start: nil, count: 0))]
            try session.withScene { scene in
                let copy = try session.resource(5, in: scene)
                XCTAssertEqual(copy.kind, Key64(0x1234))
                XCTAssertEqual(copy.bytes, payload)
                let borrowed = try session.withResource(5, kind: Key64(0x1234), in: scene) { $0.baseAddress }
                XCTAssertEqual(borrowed, UnsafeRawPointer(bytes.baseAddress), "never copied")
                let wrongKind: Int? = try session.withResource(5, kind: Key64(1), in: scene) { _ in
                    XCTFail("the wrong kind must not reach the body")
                    return 1
                }
                XCTAssertNil(wrongKind)
                XCTAssertEqual(try session.resource(6, in: scene).bytes, [], "an empty payload")
                XCTAssertThrowsError(try session.resource(7, in: scene)) {
                    XCTAssertEqual(($0 as? NvRuntimeError)?.isMissingCapability, true, "stale id: NOT_FOUND")
                }
            }
        }
    }

    func testCallbacksReachSwiftAndARefusedSwapKeepsTheOldOne() throws {
        let session = try makeSession()
        for (install, installed): ((( @Sendable () -> Void)?) throws -> Void, () -> (() -> Void)?) in [
            (session.setWakeHandler, { let w = self.log.wake; return w.fn.map { fn in { fn(w.ctx) } } }),
            (session.setIntrinsicSizeInvalidatedHandler, { let w = self.log.intrinsic; return w.fn.map { fn in { fn(w.ctx) } } }),
        ] {
            let fired = expectation(description: "fired twice")
            fired.expectedFulfillmentCount = 2
            try install { fired.fulfill() }
            installed()?()
            log.failNext = status(NV_RUNTIME_INVALID_ARG)
            XCTAssertThrowsError(try install { XCTFail("never installed") })
            installed()?()
            wait(for: [fired], timeout: 1)
            try install(nil)
            XCTAssertNil(installed())
        }
    }

    func testTextMeasurerReceivesResolvedRunsAndHitTests() throws {
        let session = try makeSession()
        let measurer = RecordingMeasurer()
        try session.setParagraphMeasurer(measurer)
        func measure(_ text: String, maxWidth: Float) -> [Float] {
            var text = text, family = "Menlo"
            var w: Float = -1, h: Float = -1
            text.withUTF8 { t in
                family.withUTF8 { f in
                    var run = NvTextRun.sized(textLen: UInt32(t.count), size: 17, weight: 600, italic: true)
                    XCTAssertTrue(run.isItalic)
                    run.font_family_len = UInt32(f.count)
                    withUnsafePointer(to: &run) { runs in
                        var paragraph = NvTextParagraphView()
                        paragraph.text = NvStrSlice(ptr: t.baseAddress, len: t.count)
                        paragraph.runs = runs
                        paragraph.run_count = 1
                        paragraph.font_families_slab = NvStrSlice(ptr: f.baseAddress, len: f.count)
                        log.measurer.fn?(log.measurer.ctx, &paragraph, maxWidth, &w, &h)
                        XCTAssertEqual(log.measurer.hit?(log.measurer.ctx, &paragraph, .nan, 1, 1), 7, "no width: unconstrained")
                        XCTAssertEqual(log.measurer.hit?(log.measurer.ctx, &paragraph, 50, 1, 1), 8)
                    }
                }
            }
            return [w, h]
        }
        XCTAssertEqual(measure("héllo 🚀", maxWidth: .infinity), [12.5, 30])
        XCTAssertEqual(measurer.calls.first?.text, "héllo 🚀")
        XCTAssertEqual(measurer.calls.first?.size, 17)
        XCTAssertEqual(measurer.calls.first?.weight, 600)
        XCTAssertEqual(measurer.calls.first?.maxWidth, .infinity)
        XCTAssertEqual(measurer.calls.first?.family, "Menlo")

        // A refused swap keeps the installed box alive (the runtime still calls it) and frees the new one.
        weak var refused: RecordingMeasurer?
        do {
            let next = RecordingMeasurer()
            refused = next
            log.failNext = status(NV_RUNTIME_INVALID_ARG)
            XCTAssertThrowsError(try session.setParagraphMeasurer(next))
        }
        XCTAssertNil(refused)
        XCTAssertEqual(measure("again", maxWidth: 50), [12.5, 30])
        XCTAssertEqual(measurer.calls.last?.maxWidth, 50)
        try session.setParagraphMeasurer(nil)
        XCTAssertNil(log.measurer.fn)
    }

    func testLeafMeasurersAreReplacedClearedAndGatedToTheirCall() throws {
        let session = try makeSession()
        let key = Key64(0xAB)
        func measure() -> [Float]? {
            guard let leaf = log.leaves[key.value] else { return nil }
            var input = NvLeafMeasureInput()
            input.measure_text = { _, _, size, _, _, w, h in w?.pointee = size; h?.pointee = 2 }
            var w: Float = -1, h: Float = -1
            return leaf.fn(leaf.ctx, &input, &w, &h) == 1 ? [w, h] : []
        }
        var escaped: NvLeafTextMeasurer?
        try session.setLeafMeasurer(tableKey: key) { _, text in
            escaped = text
            return text.measure("x", fontSize: 11)
        }
        XCTAssertEqual(measure(), [11, 2])
        XCTAssertEqual(escaped?.measure("x", fontSize: 11), .zero, "the borrowed callback ends with the call")
        try session.setLeafMeasurer(tableKey: key) { _, _ in CGSize(width: -4, height: 5) }
        XCTAssertEqual(measure(), [0, 5], "negative sizes clamp to zero")
        try session.setLeafMeasurer(tableKey: key) { _, _ in CGSize(width: CGFloat.nan, height: 5) }
        XCTAssertEqual(measure(), [], "a non-finite size defers to the runtime")
        try session.setLeafMeasurer(tableKey: key) { _, _ in nil }
        XCTAssertEqual(measure(), [], "nil defers to the runtime")
        try session.clearLeafMeasurer(tableKey: key)
        XCTAssertNil(measure())
    }

    /// `deinit` off the owner thread cannot clear callbacks; the runtime may still call them, so
    /// their boxes must outlive the session.
    func testCallbacksStayValidWhenTeardownCannotClearThem() throws {
        final class Counter: @unchecked Sendable { var fired = 0 }
        let counter = Counter()
        let measurer = RecordingMeasurer()
        do {
            let session = try makeSession()
            try session.setWakeHandler { counter.fired += 1 }
            try session.setIntrinsicSizeInvalidatedHandler { counter.fired += 1 }
            try session.setParagraphMeasurer(measurer)
            log.failClears = status(NV_RUNTIME_BUSY)
            withExtendedLifetime(session) {}  // optimized builds would release it before the line above
        }
        XCTAssertEqual(log.destroys, 1)
        log.wake.fn?(log.wake.ctx)
        log.intrinsic.fn?(log.intrinsic.ctx)
        var paragraph = NvTextParagraphView()
        var w: Float = 0, h: Float = 0
        log.measurer.fn?(log.measurer.ctx, &paragraph, 10, &w, &h)
        XCTAssertEqual(counter.fired, 2)
        XCTAssertEqual(measurer.calls.count, 1)
    }

    func testMeasureFrame0AndHostServices() throws {
        let session = try makeSession()
        let constraints = NvSizeConstraints(min_w: 20, min_h: 10, max_w: 320, max_h: 240)
        let measured = try session.measureSurface(constraints: constraints, flags: NV_MEASURE_FLAG_DRY_RUN | NV_MEASURE_FLAG_IDEAL)
        XCTAssertEqual([measured.width, measured.height, measured.first_baseline, measured.last_baseline], [120, 40, 28, 36])
        XCTAssertEqual(log.measured.map(\.flags), [NV_MEASURE_FLAG_DRY_RUN | NV_MEASURE_FLAG_IDEAL])
        XCTAssertEqual(log.measured.first?.constraints.max_w, 320)

        // NOT_FOUND is `false`, OK is `true`, anything else throws.
        XCTAssertTrue(try session.saveFrame0File(path: "/tmp/f0.nv02", appBuildId: 11, envHash: 22))
        log.failNext = status(NV_RUNTIME_NOT_FOUND)
        XCTAssertFalse(try session.saveFrame0File(path: "/tmp/empty.nv02", appBuildId: 11, envHash: 22))
        log.failNext = status(NV_RUNTIME_IO)
        XCTAssertThrowsError(try session.saveFrame0File(path: "/tmp/io.nv02", appBuildId: 11, envHash: 22))
        XCTAssertFalse(try session.bootFrame0File(path: "/tmp/miss.nv02", appBuildId: 11, envHash: 22))
        XCTAssertFalse(try session.bootFrame0Bytes(Data([1, 2, 3]), appBuildId: 11, envHash: 22))
        log.frame0Status = RecordingRuntime.ok
        XCTAssertTrue(try session.bootFrame0File(path: "/tmp/hit.nv02", appBuildId: 11, envHash: 22))
        XCTAssertTrue(try session.bootFrame0Bytes(Data([4, 5, 6, 7]), appBuildId: 11, envHash: 22))
        log.failNext = status(NV_RUNTIME_INVALID_ARG)
        XCTAssertThrowsError(try session.bootFrame0File(path: "/tmp/attached.nv02", appBuildId: 11, envHash: 22))
        log.failNext = status(NV_RUNTIME_INVALID_ARG)
        XCTAssertThrowsError(try session.bootFrame0Bytes(Data([4, 5]), appBuildId: 11, envHash: 22))
        XCTAssertEqual(log.frame0.map(\.path), [
            "/tmp/f0.nv02", "/tmp/empty.nv02", "/tmp/io.nv02", "/tmp/miss.nv02", "3 bytes", "/tmp/hit.nv02", "4 bytes",
            "/tmp/attached.nv02", "2 bytes",
        ])
        XCTAssertEqual(log.frame0.map(\.build), [11, 11, 11, 11, 11, 11, 11, 11, 11])

        try session.setHostCallbacks(NvHostCallbacks())
        try session.setHostCallbacks(nil)
        try session.completeHostRequest(requestId: 77, status: 0, payload: Data([9, 8]))
        try session.pushHostEvent(serviceId: 0x2001, eventId: 4, payload: Data([1, 2]))
        try session.publishHostChannel(channelId: 5, flags: 1, payload: Data([3]))
        XCTAssertEqual(log.hostCallbacks, [true, false])
        XCTAssertEqual(log.completed.map(\.id), [77])
        XCTAssertEqual(log.completed.map(\.bytes), [[9, 8]])
        XCTAssertEqual(log.pushed.map { [$0.service, $0.event] }, [[0x2001, 4]])
        XCTAssertEqual(log.pushed.map(\.bytes), [[1, 2]])
        XCTAssertEqual(log.channels.map { [$0.id, $0.flags] }, [[5, 1]])
        XCTAssertEqual(log.channels.map(\.bytes), [[3]])
    }

    func testSessionDeinitDrainsInFlightRouterTransportCallsBeforeDestroy() throws {
        final class DrainProbe: @unchecked Sendable {
            struct State {
                var inFlight = 0
                var destroyed = false
                var useAfterDestroy = false
                var destroyWhileInFlight = false
                var callsCompleted = 0
                var holdFirstCall = true
                var nestedDone = false
                var transport: (any NvServiceTransport)?
            }
            let state = NvLockedState(State())
            let entered = DispatchSemaphore(value: 0)
            let release = DispatchSemaphore(value: 0)
        }

        let probe = DrainProbe()
        // Shared global pointer for C callback without capturing Swift context.
        enum Holder {
            nonisolated(unsafe) static var current: DrainProbe?
        }
        Holder.current = probe
        defer { Holder.current = nil }

        try RecordingRuntime.withApi({ api in
            api.invoke_host_service = { _, _, svc, method, _, _, _, outLen, _, _, _ in
                outLen?.pointee = 0
                guard let p = Holder.current else { return NV_HOST_OK.rawValue }
                let (isFirst, tx): (Bool, (any NvServiceTransport)?) = p.state.withLock { s in
                    if s.destroyed { s.useAfterDestroy = true }
                    s.inFlight += 1
                    let first = s.holdFirstCall && method == 1
                    if first { s.holdFirstCall = false }
                    return (first, s.transport)
                }
                if isFirst {
                    p.entered.signal()
                    p.release.wait()
                    // Re-entrant nested call while another thread is blocked inside shutdown() must not deadlock.
                    if let tx, (try? tx.invokeSync(serviceId: svc, methodId: 2, request: [])) != nil {
                        p.state.withLock { $0.nestedDone = true }
                    }
                } else {
                    Thread.sleep(forTimeInterval: 0.002)
                }
                p.state.withLock { s in
                    if s.destroyed { s.useAfterDestroy = true }
                    s.inFlight -= 1
                    s.callsCompleted += 1
                }
                return NV_HOST_OK.rawValue
            }
            api.destroy = { _ in
                guard let p = Holder.current else { return }
                p.state.withLock { s in
                    if s.inFlight != 0 { s.destroyWhileInFlight = true }
                    s.destroyed = true
                }
            }
        }) { api in
            // 1. Deterministic drain + re-entrant nested call while Session.deinit waits in shutdown().
            final class SessionBox: @unchecked Sendable {
                var session: NvRuntimeSession?
                init(_ session: NvRuntimeSession) { self.session = session }
            }
            let box = SessionBox(try NvRuntimeSession(api: api))
            let tx = NvServiceRegistry.shared.defaultTransport()!
            probe.state.withLock { $0.transport = tx }

            let workerDone = expectation(description: "in-flight invoke finishes before destroy")
            DispatchQueue.global().async {
                _ = try? tx.invokeSync(serviceId: 0x5001, methodId: 1, request: [])
                workerDone.fulfill()
            }
            XCTAssertEqual(probe.entered.wait(timeout: .now() + 2), .success)

            let deinitDone = expectation(description: "deinit finishes after drain")
            DispatchQueue.global().async {
                box.session = nil
                deinitDone.fulfill()
            }
            // Give deinit thread time to enter shutdown() and block on activeCalls.
            Thread.sleep(forTimeInterval: 0.03)
            XCTAssertFalse(probe.state.withLock { $0.destroyed }, "destroy must wait for in-flight invoke")

            probe.release.signal()
            wait(for: [workerDone, deinitDone], timeout: 3)

            let snap = probe.state.withLock { $0 }
            XCTAssertTrue(snap.destroyed)
            XCTAssertTrue(snap.nestedDone, "re-entrant nested call during shutdown drain must succeed without deadlock")
            XCTAssertFalse(snap.destroyWhileInFlight, "destroy must never run while invoke_host_service is active")
            XCTAssertFalse(snap.useAfterDestroy, "invoke_host_service must never observe a destroyed handle")
            XCTAssertThrowsError(try tx.invokeSync(serviceId: 0x5001, methodId: 2, request: [])) { err in
                XCTAssertEqual(err as? DirectError, DirectError.status(ModStatus.cancelled.rawValue))
            }

            // 2. Concurrent multi-thread teardown stress across 12 rapid session lifecycles.
            for _ in 0..<12 {
                probe.state.withLock { s in
                    s.inFlight = 0
                    s.destroyed = false
                    s.holdFirstCall = false
                    s.transport = nil
                }
                var s: NvRuntimeSession? = try NvRuntimeSession(api: api)
                let stx = NvServiceRegistry.shared.defaultTransport()!
                let group = DispatchGroup()
                for _ in 0..<4 {
                    group.enter()
                    DispatchQueue.global().async {
                        for _ in 0..<8 {
                            _ = try? stx.invokeSync(serviceId: 0x5001, methodId: 2, request: [])
                        }
                        group.leave()
                    }
                }
                Thread.sleep(forTimeInterval: 0.002)
                // Drop session while 4 worker threads hammer stx.invokeSync concurrently.
                s = nil
                XCTAssertNil(s)
                XCTAssertEqual(group.wait(timeout: .now() + 5), .success)
                let stressSnap = probe.state.withLock { $0 }
                XCTAssertTrue(stressSnap.destroyed)
                XCTAssertFalse(stressSnap.destroyWhileInFlight)
                XCTAssertFalse(stressSnap.useAfterDestroy)
            }
        }
    }

    func testRouterTransportShutdownReEntrantDrainAndConcurrentCancelBarrier() {
        final class BarrierProbe: @unchecked Sendable {
            struct State {
                var cancelFinished = false
                var secondShutdownReturnedBeforeCancel = false
                var router: NvRuntimeRouterTransport?
            }
            let state = NvLockedState(State())
            let threadAEntered = DispatchSemaphore(value: 0)
            let threadBEntered = DispatchSemaphore(value: 0)
            let threadBRelease = DispatchSemaphore(value: 0)
            let cancelEntered = DispatchSemaphore(value: 0)
            let cancelRelease = DispatchSemaphore(value: 0)
        }

        let probe = BarrierProbe()
        enum Holder { nonisolated(unsafe) static var current: BarrierProbe? }
        Holder.current = probe
        defer { Holder.current = nil }

        RecordingRuntime.withApi({ api in
            api.invoke_host_service = { _, _, _, method, _, _, _, outLen, _, _, _ in
                outLen?.pointee = 0
                guard let p = Holder.current else { return NV_HOST_OK.rawValue }
                if method == 1 {
                    // Thread A holds an active lease (activeCalls == 2 once Thread B enters) and calls shutdown().
                    p.threadAEntered.signal()
                    _ = p.threadBEntered.wait(timeout: .now() + 2)
                    p.state.withLock { $0.router }?.shutdown()
                } else if method == 2 {
                    // Thread B holds a concurrent lease; finishes while Thread A waits in shutdown() (activeCalls 2 -> 1).
                    p.threadBEntered.signal()
                    _ = p.threadBRelease.wait(timeout: .now() + 2)
                }
                return NV_HOST_OK.rawValue
            }
            api.cancel_host_request = { _, _, _ in
                guard let p = Holder.current else { return 0 }
                p.cancelEntered.signal()
                _ = p.cancelRelease.wait(timeout: .now() + 2)
                p.state.withLock { $0.cancelFinished = true }
                return 0
            }
        }) { api in
            // (a) Thread A holds an active invokeSync lease and invokes shutdown() while Thread B is
            //     also in flight (activeCalls: 2 -> 1). Must wake Thread A and never deadlock.
            let handle = UnsafeMutableRawPointer(bitPattern: 0x3333)!
            let routerA = NvRuntimeRouterTransport(api: api, handle: handle, ownerTag: 11)
            probe.state.withLock { $0.router = routerA }

            let doneA = expectation(description: "thread A finishes re-entrant shutdown without deadlock")
            let doneB = expectation(description: "thread B finishes concurrent invokeSync")
            DispatchQueue.global().async {
                _ = try? routerA.invokeSync(serviceId: 0x5002, methodId: 1, request: [])
                doneA.fulfill()
            }
            XCTAssertEqual(probe.threadAEntered.wait(timeout: .now() + 2), .success)
            DispatchQueue.global().async {
                _ = try? routerA.invokeSync(serviceId: 0x5002, methodId: 2, request: [])
                doneB.fulfill()
            }
            // Wait until Thread A enters cancel_host_request inside shutdown(), let cancel proceed, then release Thread B.
            XCTAssertEqual(probe.cancelEntered.wait(timeout: .now() + 2), .success)
            probe.cancelRelease.signal()
            Thread.sleep(forTimeInterval: 0.02)
            probe.threadBRelease.signal()
            wait(for: [doneA, doneB], timeout: 3)

            // (b) Two threads concurrently call shutdown() while cancel_host_request is paused mid-flight.
            //     The second caller must wait until cancel_host_request finishes before returning.
            probe.state.withLock {
                $0.cancelFinished = false
                $0.secondShutdownReturnedBeforeCancel = false
                $0.router = nil
            }
            let routerB = NvRuntimeRouterTransport(api: api, handle: handle, ownerTag: 22)
            let s1Done = expectation(description: "first shutdown finishes")
            let s2Done = expectation(description: "second shutdown waits for cancel_host_request")
            DispatchQueue.global().async {
                routerB.shutdown()
                s1Done.fulfill()
            }
            XCTAssertEqual(probe.cancelEntered.wait(timeout: .now() + 2), .success)
            DispatchQueue.global().async {
                routerB.shutdown()
                probe.state.withLock { s in
                    if !s.cancelFinished { s.secondShutdownReturnedBeforeCancel = true }
                }
                s2Done.fulfill()
            }
            Thread.sleep(forTimeInterval: 0.03)
            XCTAssertFalse(probe.state.withLock { $0.secondShutdownReturnedBeforeCancel })
            probe.cancelRelease.signal()
            wait(for: [s1Done, s2Done], timeout: 3)
            XCTAssertTrue(probe.state.withLock { $0.cancelFinished })
            XCTAssertFalse(probe.state.withLock { $0.secondShutdownReturnedBeforeCancel })
        }
    }
}
