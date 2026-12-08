import CNvAbi
import Foundation
import NativeViewCameraApple
import NativeViewCameraAppleCore
import NativeViewHost
import XCTest

private final class BlockingSinkState: @unchecked Sendable {
    let entered = DispatchSemaphore(value: 0)
    let release = DispatchSemaphore(value: 0)
    private let lock = NSLock()
    private var _enteredOnce = false
    private var _finished = false
    private var _callsAfterClear = 0
    private var _cleared = false

    func onEmit() {
        lock.lock()
        let first = !_enteredOnce
        _enteredOnce = true
        let wasCleared = _cleared
        if wasCleared {
            _callsAfterClear += 1
        }
        lock.unlock()

        if first {
            entered.signal()
            release.wait()
            lock.lock()
            _finished = true
            lock.unlock()
        }
    }

    var isFinished: Bool {
        lock.lock()
        let v = _finished
        lock.unlock()
        return v
    }

    func markCleared() {
        lock.lock()
        _cleared = true
        lock.unlock()
    }

    var callsAfterClear: Int {
        lock.lock()
        let v = _callsAfterClear
        lock.unlock()
        return v
    }
}

private func blockingSinkTrampoline(
    ctx: UnsafeMutableRawPointer?,
    target _: NvSurfaceToken,
    serviceId _: UInt32,
    eventId _: UInt32,
    flags _: UInt32,
    ptr _: UnsafePointer<UInt8>?,
    len _: Int
) -> Int32 {
    guard let ctx else { return ModStatus.nullHandle.rawValue }
    let state = Unmanaged<BlockingSinkState>.fromOpaque(ctx).takeUnretainedValue()
    state.onEmit()
    return ModStatus.ok.rawValue
}

private final class AtomicCounterBox: @unchecked Sendable {
    private let lock = NSLock()
    private var _count = 0
    private var _forbidden = false
    private var _violations = 0

    func increment() {
        lock.lock()
        _count += 1
        if _forbidden {
            _violations += 1
        }
        lock.unlock()
    }

    func setForbidden(_ value: Bool) {
        lock.lock()
        _forbidden = value
        lock.unlock()
    }

    var count: Int {
        lock.lock()
        let v = _count
        lock.unlock()
        return v
    }

    var violations: Int {
        lock.lock()
        let v = _violations
        lock.unlock()
        return v
    }
}

private func countingSinkTrampoline(
    ctx: UnsafeMutableRawPointer?,
    target _: NvSurfaceToken,
    serviceId _: UInt32,
    eventId _: UInt32,
    flags _: UInt32,
    ptr _: UnsafePointer<UInt8>?,
    len _: Int
) -> Int32 {
    guard let ctx else { return ModStatus.nullHandle.rawValue }
    let box = Unmanaged<AtomicCounterBox>.fromOpaque(ctx).takeUnretainedValue()
    box.increment()
    return ModStatus.ok.rawValue
}

final class EventSinkDrainBarrierTests: XCTestCase {
    func testSetEventSinkDrainsInFlightSessionStateCallback() {
        let host = AppleCameraHost()
        let state = BlockingSinkState()
        let sink = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(state).toOpaque(),
            emit_fn: blockingSinkTrampoline
        )
        host.setEventSink(sink)

        let surface = NvSurfaceToken(surface_id: 77, reload_gen: 1)
        let emitDone = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            _ = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
            emitDone.signal()
        }

        XCTAssertEqual(state.entered.wait(timeout: .now() + 2.0), .success)

        let clearDone = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
            state.markCleared()
            clearDone.signal()
        }

        // `setEventSink(nil)` MUST block until the in-flight `sessionStateChanged` callback returns.
        XCTAssertEqual(clearDone.wait(timeout: .now() + 0.08), .timedOut)
        XCTAssertFalse(state.isFinished)

        state.release.signal()
        XCTAssertEqual(clearDone.wait(timeout: .now() + 2.0), .success)
        XCTAssertEqual(emitDone.wait(timeout: .now() + 2.0), .success)
        XCTAssertTrue(state.isFinished)
        XCTAssertEqual(state.callsAfterClear, 0)

        host.opsPointer.pointee.on_surface_teardown?(host.opsPointer.pointee.host_ctx, surface)
    }

    func testCoreDestroyDrainsInFlightThermalNotificationCallback() throws {
        struct SendableCorePtr: @unchecked Sendable { let ptr: OpaquePointer }
        let core = SendableCorePtr(ptr: try XCTUnwrap(nv_camera_apple_core_create()))
        let state = BlockingSinkState()
        let sink = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(state).toOpaque(),
            emit_fn: blockingSinkTrampoline
        )
        nv_camera_apple_core_set_event_sink(core.ptr, sink)

        let postDone = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            NotificationCenter.default.post(name: ProcessInfo.thermalStateDidChangeNotification, object: nil)
            postDone.signal()
        }

        XCTAssertEqual(state.entered.wait(timeout: .now() + 2.0), .success)

        let destroyDone = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            nv_camera_apple_core_destroy(core.ptr)
            state.markCleared()
            destroyDone.signal()
        }

        // `core_destroy` MUST block until the in-flight thermal callback returns.
        XCTAssertEqual(destroyDone.wait(timeout: .now() + 0.08), .timedOut)
        XCTAssertFalse(state.isFinished)

        state.release.signal()
        XCTAssertEqual(destroyDone.wait(timeout: .now() + 2.0), .success)
        XCTAssertEqual(postDone.wait(timeout: .now() + 2.0), .success)
        XCTAssertTrue(state.isFinished)
        XCTAssertEqual(state.callsAfterClear, 0)
    }

    func testConcurrentSessionEventsAndSinkTeardownZeroCallbacksAfterClear() {
        let host = AppleCameraHost()
        let counter = AtomicCounterBox()
        let sink = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(counter).toOpaque(),
            emit_fn: countingSinkTrampoline
        )
        let stopFlag = AtomicCounterBox()
        let surface = NvSurfaceToken(surface_id: 91, reload_gen: 1)

        let worker = DispatchGroup()
        for _ in 0..<2 {
            worker.enter()
            DispatchQueue.global(qos: .userInitiated).async {
                while stopFlag.count == 0 {
                    let sid = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
                    if sid != 0 {
                        _ = host.opsPointer.pointee.close_session?(host.opsPointer.pointee.host_ctx, surface, sid)
                    }
                }
                worker.leave()
            }
        }

        for _ in 0..<40 {
            counter.setForbidden(false)
            host.setEventSink(sink)
            Thread.sleep(forTimeInterval: 0.001)
            host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
            counter.setForbidden(true)
            Thread.sleep(forTimeInterval: 0.001)
        }

        stopFlag.increment()
        worker.wait()
        host.opsPointer.pointee.on_surface_teardown?(host.opsPointer.pointee.host_ctx, surface)

        XCTAssertGreaterThan(counter.count, 0)
        XCTAssertEqual(counter.violations, 0)
    }

    func testSetEventSinkDrainsOtherCoreWhenCalledFromDifferentCoreCallback() {
        final class CrossCoreContext: @unchecked Sendable {
            let coreB: AppleCameraHost
            let sinkBState: BlockingSinkState
            let enteredCoreA = DispatchSemaphore(value: 0)
            let clearedCoreB = DispatchSemaphore(value: 0)
            private let lock = NSLock()
            private var _sinkBFinishedWhenClearReturned = false

            init(coreB: AppleCameraHost, sinkBState: BlockingSinkState) {
                self.coreB = coreB
                self.sinkBState = sinkBState
            }

            func onCoreAEmit() {
                enteredCoreA.signal()
                coreB.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
                let finished = sinkBState.isFinished
                sinkBState.markCleared()
                lock.lock()
                _sinkBFinishedWhenClearReturned = finished
                lock.unlock()
                clearedCoreB.signal()
            }

            var sinkBFinishedWhenClearReturned: Bool {
                lock.lock()
                defer { lock.unlock() }
                return _sinkBFinishedWhenClearReturned
            }
        }

        let crossCoreTrampoline: NvDirectEventSinkFn = { ctx, _, _, _, _, _, _ in
            guard let ctx else { return ModStatus.nullHandle.rawValue }
            let box = Unmanaged<CrossCoreContext>.fromOpaque(ctx).takeUnretainedValue()
            box.onCoreAEmit()
            return ModStatus.ok.rawValue
        }

        let coreA = AppleCameraHost()
        let coreB = AppleCameraHost()
        let sinkBState = BlockingSinkState()
        let crossCtx = CrossCoreContext(coreB: coreB, sinkBState: sinkBState)

        coreB.setEventSink(NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(sinkBState).toOpaque(),
            emit_fn: blockingSinkTrampoline
        ))
        coreA.setEventSink(NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(crossCtx).toOpaque(),
            emit_fn: crossCoreTrampoline
        ))

        let surfaceA = NvSurfaceToken(surface_id: 101, reload_gen: 1)
        let surfaceB = NvSurfaceToken(surface_id: 102, reload_gen: 1)

        // Thread U enters a sink callback on `coreB` and blocks.
        let emitBDone = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            _ = nv_camera_apple_core_insert_headless_session(coreB.rawCore, surfaceB)
            emitBDone.signal()
        }
        XCTAssertEqual(sinkBState.entered.wait(timeout: .now() + 2.0), .success)

        // Thread T enters a sink callback on `coreA` and calls `coreB.setEventSink(nil)`.
        // Because Thread T's TLS stack holds `coreA` (not `coreB`), `coreB` MUST still drain Thread U!
        let emitADone = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            _ = nv_camera_apple_core_insert_headless_session(coreA.rawCore, surfaceA)
            emitADone.signal()
        }
        XCTAssertEqual(crossCtx.enteredCoreA.wait(timeout: .now() + 2.0), .success)
        XCTAssertEqual(crossCtx.clearedCoreB.wait(timeout: .now() + 0.08), .timedOut)
        XCTAssertFalse(sinkBState.isFinished)

        sinkBState.release.signal()
        XCTAssertEqual(crossCtx.clearedCoreB.wait(timeout: .now() + 2.0), .success)
        XCTAssertEqual(emitADone.wait(timeout: .now() + 2.0), .success)
        XCTAssertEqual(emitBDone.wait(timeout: .now() + 2.0), .success)
        XCTAssertTrue(crossCtx.sinkBFinishedWhenClearReturned)
        XCTAssertEqual(sinkBState.callsAfterClear, 0)

        coreA.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        coreA.opsPointer.pointee.on_surface_teardown?(coreA.opsPointer.pointee.host_ctx, surfaceA)
        coreB.opsPointer.pointee.on_surface_teardown?(coreB.opsPointer.pointee.host_ctx, surfaceB)
    }

    func testSetEventSinkSwapDrainsOldSinkBeforeNewSinkCanRun() {
        let host = AppleCameraHost()
        let sinkAState = BlockingSinkState()
        let sinkBBox = AtomicCounterBox()
        // Forbid `sinkB` until `sinkA` has finished draining.
        sinkBBox.setForbidden(true)

        let sinkA = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(sinkAState).toOpaque(),
            emit_fn: blockingSinkTrampoline
        )
        host.setEventSink(sinkA)

        let surface = NvSurfaceToken(surface_id: 103, reload_gen: 1)
        let emitADone = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            _ = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
            emitADone.signal()
        }
        XCTAssertEqual(sinkAState.entered.wait(timeout: .now() + 2.0), .success)

        // Start swapping `sinkA -> sinkB` while `sinkA` is still in-flight.
        let swapDone = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            let sinkB = NvDirectEventSink(
                sink_ctx: Unmanaged.passUnretained(sinkBBox).toOpaque(),
                emit_fn: countingSinkTrampoline
            )
            host.setEventSink(sinkB)
            sinkAState.markCleared()
            swapDone.signal()
        }

        // Wait for the swap to enter its drain wait, then fire concurrent events.
        // Neither `sinkA` nor `sinkB` may be entered while draining!
        XCTAssertEqual(swapDone.wait(timeout: .now() + 0.05), .timedOut)
        for _ in 0..<5 {
            _ = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
        }
        XCTAssertEqual(sinkBBox.count, 0)
        XCTAssertEqual(sinkBBox.violations, 0)
        XCTAssertFalse(sinkAState.isFinished)

        // Allow `sinkB` only right before releasing `sinkA` (after confirming zero early calls).
        sinkBBox.setForbidden(false)
        sinkAState.release.signal()

        XCTAssertEqual(swapDone.wait(timeout: .now() + 2.0), .success)
        XCTAssertEqual(emitADone.wait(timeout: .now() + 2.0), .success)
        XCTAssertTrue(sinkAState.isFinished)
        XCTAssertEqual(sinkAState.callsAfterClear, 0)

        // After the swap completes, new events MUST invoke `sinkB`.
        _ = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
        XCTAssertGreaterThan(sinkBBox.count, 0)

        host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        host.opsPointer.pointee.on_surface_teardown?(host.opsPointer.pointee.host_ctx, surface)
    }

    func testReentrantSwapDuringActiveExternalDrain() {
        final class ReentrantSwapCtx: @unchecked Sendable {
            let host: AppleCameraHost
            let replacementSink: NvDirectEventSink
            let entered = DispatchSemaphore(value: 0)
            let allowReentrantSwap = DispatchSemaphore(value: 0)
            let reentrantSwapReturned = DispatchSemaphore(value: 0)
            let allowReturn = DispatchSemaphore(value: 0)
            private let lock = NSLock()
            private var _finished = false

            init(host: AppleCameraHost, replacementSink: NvDirectEventSink) {
                self.host = host
                self.replacementSink = replacementSink
            }

            func onEmit() {
                entered.signal()
                allowReentrantSwap.wait()
                host.setEventSink(replacementSink)
                reentrantSwapReturned.signal()
                allowReturn.wait()
                lock.lock()
                _finished = true
                lock.unlock()
            }

            var isFinished: Bool {
                lock.lock()
                defer { lock.unlock() }
                return _finished
            }
        }

        let trampoline: NvDirectEventSinkFn = { ctx, _, _, _, _, _, _ in
            guard let ctx else { return ModStatus.nullHandle.rawValue }
            Unmanaged<ReentrantSwapCtx>.fromOpaque(ctx).takeUnretainedValue().onEmit()
            return ModStatus.ok.rawValue
        }

        let host = AppleCameraHost()
        let sinkBBox = AtomicCounterBox()
        let sinkCBox = AtomicCounterBox()
        let sinkB = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(sinkBBox).toOpaque(),
            emit_fn: countingSinkTrampoline
        )
        let sinkC = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(sinkCBox).toOpaque(),
            emit_fn: countingSinkTrampoline
        )
        let ctx = ReentrantSwapCtx(host: host, replacementSink: sinkC)
        host.setEventSink(NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(ctx).toOpaque(),
            emit_fn: trampoline
        ))

        let surface = NvSurfaceToken(surface_id: 104, reload_gen: 1)
        let emitDone = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            _ = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
            emitDone.signal()
        }
        XCTAssertEqual(ctx.entered.wait(timeout: .now() + 2.0), .success)

        // External thread begins draining `sinkA -> sinkB`.
        let externalSwapDone = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            host.setEventSink(sinkB)
            externalSwapDone.signal()
        }
        XCTAssertEqual(externalSwapDone.wait(timeout: .now() + 0.05), .timedOut)

        // In-flight callback re-entrantly swaps to `sinkC` while external drain is active.
        ctx.allowReentrantSwap.signal()
        XCTAssertEqual(ctx.reentrantSwapReturned.wait(timeout: .now() + 2.0), .success)

        // External caller (self_depth == 0) MUST still wait until the in-flight callback returns!
        XCTAssertEqual(externalSwapDone.wait(timeout: .now() + 0.05), .timedOut)
        XCTAssertFalse(ctx.isFinished)

        ctx.allowReturn.signal()
        XCTAssertEqual(externalSwapDone.wait(timeout: .now() + 2.0), .success)
        XCTAssertEqual(emitDone.wait(timeout: .now() + 2.0), .success)
        XCTAssertTrue(ctx.isFinished)

        // Latest sink recorded during drain (`sinkC`) must be published, not stale `sinkB`.
        _ = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
        XCTAssertEqual(sinkBBox.count, 0)
        XCTAssertGreaterThan(sinkCBox.count, 0)

        host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        host.opsPointer.pointee.on_surface_teardown?(host.opsPointer.pointee.host_ctx, surface)
    }

    func testMutualConcurrentReentrantSwapsDoNotDeadlock() {
        final class MutualSwapCtx: @unchecked Sendable {
            let host: AppleCameraHost
            let replacementSink: NvDirectEventSink
            let bothEntered = DispatchSemaphore(value: 0)
            let proceed = DispatchSemaphore(value: 0)
            private let lock = NSLock()
            private var _arrived = 0

            init(host: AppleCameraHost, replacementSink: NvDirectEventSink) {
                self.host = host
                self.replacementSink = replacementSink
            }

            func onEmit() {
                lock.lock()
                _arrived += 1
                let count = _arrived
                lock.unlock()
                if count <= 2 {
                    bothEntered.signal()
                    proceed.wait()
                    // Both in-flight callbacks concurrently swap the event sink on the same core.
                    host.setEventSink(replacementSink)
                }
            }
        }

        let trampoline: NvDirectEventSinkFn = { ctx, _, _, _, _, _, _ in
            guard let ctx else { return ModStatus.nullHandle.rawValue }
            Unmanaged<MutualSwapCtx>.fromOpaque(ctx).takeUnretainedValue().onEmit()
            return ModStatus.ok.rawValue
        }

        let host = AppleCameraHost()
        let finalBox = AtomicCounterBox()
        let finalSink = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(finalBox).toOpaque(),
            emit_fn: countingSinkTrampoline
        )
        let ctx = MutualSwapCtx(host: host, replacementSink: finalSink)
        host.setEventSink(NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(ctx).toOpaque(),
            emit_fn: trampoline
        ))

        let surface = NvSurfaceToken(surface_id: 105, reload_gen: 1)
        let group = DispatchGroup()
        for _ in 0..<2 {
            group.enter()
            DispatchQueue.global(qos: .userInitiated).async {
                _ = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
                group.leave()
            }
        }

        // Wait until both threads are simultaneously inside `emit_fn` on the same core.
        XCTAssertEqual(ctx.bothEntered.wait(timeout: .now() + 2.0), .success)
        XCTAssertEqual(ctx.bothEntered.wait(timeout: .now() + 2.0), .success)
        ctx.proceed.signal()
        ctx.proceed.signal()

        XCTAssertEqual(group.wait(timeout: .now() + 3.0), .success)

        // New events after mutual swaps resolve must land on `finalSink`.
        _ = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
        XCTAssertGreaterThan(finalBox.count, 0)

        host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        host.opsPointer.pointee.on_surface_teardown?(host.opsPointer.pointee.host_ctx, surface)
    }

    func testTlsNestingBeyond64AndCompareAndClearEventSink() {
        final class DeepNestCtx: @unchecked Sendable {
            let host: AppleCameraHost
            let surface: NvSurfaceToken
            let targetDepth = 70
            var maxDepthReached = 0
            var currentDepth = 0
            var swappedAtDepth = false

            init(host: AppleCameraHost, surface: NvSurfaceToken) {
                self.host = host
                self.surface = surface
            }

            func onEmit() {
                currentDepth += 1
                if currentDepth > maxDepthReached {
                    maxDepthReached = currentDepth
                }
                if currentDepth < targetDepth {
                    _ = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
                } else if !swappedAtDepth {
                    swappedAtDepth = true
                    // Re-entrant swap at depth 70 (> 64 inline TLS cap) must not deadlock.
                    host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
                }
                currentDepth -= 1
            }
        }

        let deepTrampoline: NvDirectEventSinkFn = { ctx, _, _, _, _, _, _ in
            guard let ctx else { return ModStatus.nullHandle.rawValue }
            Unmanaged<DeepNestCtx>.fromOpaque(ctx).takeUnretainedValue().onEmit()
            return ModStatus.ok.rawValue
        }

        let host = AppleCameraHost()
        let surface = NvSurfaceToken(surface_id: 106, reload_gen: 1)
        let deepCtx = DeepNestCtx(host: host, surface: surface)
        host.setEventSink(NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(deepCtx).toOpaque(),
            emit_fn: deepTrampoline
        ))

        let deepDone = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            _ = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
            deepDone.signal()
        }
        XCTAssertEqual(deepDone.wait(timeout: .now() + 3.0), .success)
        XCTAssertEqual(deepCtx.maxDepthReached, 70)
        XCTAssertTrue(deepCtx.swappedAtDepth)

        // Compare-and-clear must ignore mismatched contexts and drain matching contexts.
        let boxA = AtomicCounterBox()
        let boxB = AtomicCounterBox()
        let ptrA = Unmanaged.passUnretained(boxA).toOpaque()
        let ptrB = Unmanaged.passUnretained(boxB).toOpaque()

        host.setEventSink(NvDirectEventSink(sink_ctx: ptrA, emit_fn: countingSinkTrampoline))
        host.setEventSink(NvDirectEventSink(sink_ctx: ptrB, emit_fn: countingSinkTrampoline))

        XCTAssertFalse(host.clearEventSink(ifContextMatches: ptrA))
        _ = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
        XCTAssertEqual(boxA.count, 0)
        XCTAssertGreaterThan(boxB.count, 0)

        let beforeClear = boxB.count
        XCTAssertTrue(host.clearEventSink(ifContextMatches: ptrB))
        XCTAssertFalse(host.clearEventSink(ifContextMatches: ptrB))
        _ = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
        XCTAssertEqual(boxB.count, beforeClear)

        host.opsPointer.pointee.on_surface_teardown?(host.opsPointer.pointee.host_ctx, surface)
    }
}
