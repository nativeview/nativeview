import CNvAbi
import Foundation
import NativeViewCameraApple
import NativeViewCameraAppleCore
import NativeViewHost
import XCTest

internal final class BlockingSinkState: @unchecked Sendable {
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

internal func blockingSinkTrampoline(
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

internal final class AtomicCounterBox: @unchecked Sendable {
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

internal func countingSinkTrampoline(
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

internal func waitUntilSinkCondition(
    timeoutSeconds: TimeInterval = 2.0,
    condition: () -> Bool
) -> Bool {
    let deadline = Date().addingTimeInterval(timeoutSeconds)
    while !condition() {
        if Date() >= deadline {
            return false
        }
        Thread.sleep(forTimeInterval: 0.001)
    }
    return true
}

private struct SendableRawPtr: @unchecked Sendable {
    let raw: UnsafeRawPointer
}

final class EventSinkRetiredAndDestroyDrainTests: XCTestCase {
    func testReentrantSwapThenExternalClearIfCtxDrainsRetiredCallbackWithoutReplacementStarvation() {
        final class ReentrantSwapActionCtx: @unchecked Sendable {
            let host: AppleCameraHost
            let replacementSink: NvDirectEventSink
            let swapped = DispatchSemaphore(value: 0)
            let allowReturn = DispatchSemaphore(value: 0)
            private let lock = NSLock()
            private var _finished = false

            init(host: AppleCameraHost, replacementSink: NvDirectEventSink) {
                self.host = host
                self.replacementSink = replacementSink
            }

            func onEmit() {
                // Re-entrantly swap `sinkA -> sinkB` while T1 is still inside `emit_fn(ptrA)`.
                host.setEventSink(replacementSink)
                swapped.signal()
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

        let trampolineA: NvDirectEventSinkFn = { ctx, _, _, _, _, _, _ in
            guard let ctx else { return ModStatus.nullHandle.rawValue }
            Unmanaged<ReentrantSwapActionCtx>.fromOpaque(ctx).takeUnretainedValue().onEmit()
            return ModStatus.ok.rawValue
        }

        let host = AppleCameraHost()
        let surface = NvSurfaceToken(surface_id: 201, reload_gen: 1)
        let sinkBState = BlockingSinkState()
        let sinkB = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(sinkBState).toOpaque(),
            emit_fn: blockingSinkTrampoline
        )
        let ctxA = ReentrantSwapActionCtx(host: host, replacementSink: sinkB)
        let ptrA = Unmanaged.passUnretained(ctxA).toOpaque()
        host.setEventSink(NvDirectEventSink(sink_ctx: ptrA, emit_fn: trampolineA))

        // T1 enters `emit_fn(ptrA)`, re-entrantly installs `sinkB`, and stays inside `emit_fn(ptrA)`.
        let t1Done = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            _ = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
            t1Done.signal()
        }
        XCTAssertEqual(ctxA.swapped.wait(timeout: .now() + 2.0), .success)

        // T2 enters the replacement `sinkB` and stays active inside `emit_fn(sinkB)` while T3 drains.
        let t2Done = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            _ = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
            t2Done.signal()
        }
        XCTAssertEqual(sinkBState.entered.wait(timeout: .now() + 2.0), .success)

        // T3 calls external `clear_if_ctx(ptrA)` after `sinkB` is already installed.
        // It MUST block until T1 finishes `emit_fn(ptrA)` even though `sinkB` is installed.
        final class ClearResultBox: @unchecked Sendable {
            private let lock = NSLock()
            private var _value = true
            func set(_ v: Bool) { lock.lock(); _value = v; lock.unlock() }
            var value: Bool { lock.lock(); defer { lock.unlock() }; return _value }
        }
        let clearResult = ClearResultBox()
        let sendablePtrA = SendableRawPtr(raw: UnsafeRawPointer(ptrA))
        let t3Done = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            clearResult.set(host.clearEventSink(ifContextMatches: sendablePtrA.raw))
            t3Done.signal()
        }

        XCTAssertTrue(waitUntilSinkCondition {
            nv_camera_apple_core_sink_waiter_count(host.rawCore) >= 1
        })
        XCTAssertEqual(t3Done.wait(timeout: .now() + 0.05), .timedOut)
        XCTAssertFalse(ctxA.isFinished)

        // Releasing T1 MUST unblock T3 even while T2 is still blocked in replacement `sinkB`!
        ctxA.allowReturn.signal()
        XCTAssertEqual(t3Done.wait(timeout: .now() + 2.0), .success)
        XCTAssertEqual(t1Done.wait(timeout: .now() + 2.0), .success)
        XCTAssertTrue(ctxA.isFinished)
        XCTAssertFalse(clearResult.value)
        XCTAssertFalse(sinkBState.isFinished)

        // Release T2 and clean up.
        sinkBState.release.signal()
        XCTAssertEqual(t2Done.wait(timeout: .now() + 2.0), .success)
        XCTAssertTrue(sinkBState.isFinished)

        host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        host.opsPointer.pointee.on_surface_teardown?(host.opsPointer.pointee.host_ctx, surface)
    }

    func testReentrantClearIfCtxThenExternalClearIfCtxDrainsRetiredCallback() {
        final class ReentrantClearCtx: @unchecked Sendable {
            let host: AppleCameraHost
            let cleared = DispatchSemaphore(value: 0)
            let allowReturn = DispatchSemaphore(value: 0)
            private let lock = NSLock()
            private var _finished = false
            private var _reentrantMatched = false

            init(host: AppleCameraHost) {
                self.host = host
            }

            func onEmit(selfPtr: UnsafeRawPointer) {
                let matched = host.clearEventSink(ifContextMatches: selfPtr)
                lock.lock()
                _reentrantMatched = matched
                lock.unlock()
                cleared.signal()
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

            var reentrantMatched: Bool {
                lock.lock()
                defer { lock.unlock() }
                return _reentrantMatched
            }
        }

        let trampoline: NvDirectEventSinkFn = { ctx, _, _, _, _, _, _ in
            guard let ctx else { return ModStatus.nullHandle.rawValue }
            Unmanaged<ReentrantClearCtx>.fromOpaque(ctx).takeUnretainedValue()
                .onEmit(selfPtr: UnsafeRawPointer(ctx))
            return ModStatus.ok.rawValue
        }

        let host = AppleCameraHost()
        let surface = NvSurfaceToken(surface_id: 202, reload_gen: 1)
        let ctxA = ReentrantClearCtx(host: host)
        let ptrA = Unmanaged.passUnretained(ctxA).toOpaque()
        host.setEventSink(NvDirectEventSink(sink_ctx: ptrA, emit_fn: trampoline))

        let t1Done = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            _ = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
            t1Done.signal()
        }
        XCTAssertEqual(ctxA.cleared.wait(timeout: .now() + 2.0), .success)
        XCTAssertTrue(ctxA.reentrantMatched)

        let sendablePtrA = SendableRawPtr(raw: UnsafeRawPointer(ptrA))
        let t2Done = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            _ = host.clearEventSink(ifContextMatches: sendablePtrA.raw)
            t2Done.signal()
        }

        XCTAssertTrue(waitUntilSinkCondition {
            nv_camera_apple_core_sink_waiter_count(host.rawCore) >= 1
        })
        XCTAssertEqual(t2Done.wait(timeout: .now() + 0.05), .timedOut)
        XCTAssertFalse(ctxA.isFinished)

        ctxA.allowReturn.signal()
        XCTAssertEqual(t2Done.wait(timeout: .now() + 2.0), .success)
        XCTAssertEqual(t1Done.wait(timeout: .now() + 2.0), .success)
        XCTAssertTrue(ctxA.isFinished)

        host.opsPointer.pointee.on_surface_teardown?(host.opsPointer.pointee.host_ctx, surface)
    }

    func testConcurrentDestroyAndDrainBlocksExternalClearIfCtxAndSwapUntilCallbackFinishes() {
        let host = AppleCameraHost()
        let surface = NvSurfaceToken(surface_id: 203, reload_gen: 1)
        let stateA = BlockingSinkState()
        let ptrA = Unmanaged.passUnretained(stateA).toOpaque()
        host.setEventSink(NvDirectEventSink(sink_ctx: ptrA, emit_fn: blockingSinkTrampoline))

        // T1 enters `emit_fn(ptrA)` and blocks.
        let t1Done = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            _ = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
            t1Done.signal()
        }
        XCTAssertEqual(stateA.entered.wait(timeout: .now() + 2.0), .success)

        // T2 starts `destroy_and_drain` (`destroyed = true`, blocks waiting on T1).
        let t2Done = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            nv_camera_apple_core_sink_mark_destroyed_and_drain(host.rawCore)
            t2Done.signal()
        }
        XCTAssertTrue(waitUntilSinkCondition {
            nv_camera_apple_core_sink_waiter_count(host.rawCore) >= 1
        })

        // T3 calls external `clear_if_ctx(ptrA)` and T4 calls external `swap(NULL)` after `destroyed == true`.
        // Both MUST block until T1 finishes `emit_fn(ptrA)`.
        let sendablePtrA = SendableRawPtr(raw: UnsafeRawPointer(ptrA))
        let t3Done = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            _ = host.clearEventSink(ifContextMatches: sendablePtrA.raw)
            t3Done.signal()
        }
        let t4Done = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
            t4Done.signal()
        }

        XCTAssertTrue(waitUntilSinkCondition {
            nv_camera_apple_core_sink_waiter_count(host.rawCore) >= 3
        })
        XCTAssertEqual(t2Done.wait(timeout: .now()), .timedOut)
        XCTAssertEqual(t3Done.wait(timeout: .now()), .timedOut)
        XCTAssertEqual(t4Done.wait(timeout: .now()), .timedOut)
        XCTAssertFalse(stateA.isFinished)

        stateA.release.signal()
        XCTAssertEqual(t1Done.wait(timeout: .now() + 2.0), .success)
        XCTAssertEqual(t2Done.wait(timeout: .now() + 2.0), .success)
        XCTAssertEqual(t3Done.wait(timeout: .now() + 2.0), .success)
        XCTAssertEqual(t4Done.wait(timeout: .now() + 2.0), .success)
        XCTAssertTrue(stateA.isFinished)

        host.opsPointer.pointee.on_surface_teardown?(host.opsPointer.pointee.host_ctx, surface)
    }

    func testDestroyDuringDrainingWaitStillDrainsExternalWaitersBeforeReturning() {
        let host = AppleCameraHost()
        let surface = NvSurfaceToken(surface_id: 204, reload_gen: 1)
        let stateA = BlockingSinkState()
        let ptrA = Unmanaged.passUnretained(stateA).toOpaque()
        host.setEventSink(NvDirectEventSink(sink_ctx: ptrA, emit_fn: blockingSinkTrampoline))

        // T1 enters `emit_fn(ptrA)` and blocks.
        let t1Done = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            _ = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
            t1Done.signal()
        }
        XCTAssertEqual(stateA.entered.wait(timeout: .now() + 2.0), .success)

        // T2 starts an external swap (`draining = true`) and waits on T1.
        let t2Done = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
            t2Done.signal()
        }
        XCTAssertTrue(waitUntilSinkCondition {
            nv_camera_apple_core_sink_is_draining(host.rawCore)
                && nv_camera_apple_core_sink_waiter_count(host.rawCore) >= 1
        })

        // T3 (`clear_if_ctx`) and T4 (`swap(nil)`) park on `while (state->draining && !state->destroyed)`.
        let sendablePtrA = SendableRawPtr(raw: UnsafeRawPointer(ptrA))
        let t3Done = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            _ = host.clearEventSink(ifContextMatches: sendablePtrA.raw)
            t3Done.signal()
        }
        let t4Done = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
            t4Done.signal()
        }
        XCTAssertTrue(waitUntilSinkCondition {
            nv_camera_apple_core_sink_waiter_count(host.rawCore) >= 3
        })

        // T5 triggers `destroy_and_drain`, waking T3/T4 out of the draining loop into the `destroyed` branch.
        // All of T2, T3, T4, and T5 MUST still remain blocked until T1 completes `emit_fn(ptrA)`.
        let t5Done = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            nv_camera_apple_core_sink_mark_destroyed_and_drain(host.rawCore)
            t5Done.signal()
        }
        XCTAssertTrue(waitUntilSinkCondition {
            nv_camera_apple_core_sink_waiter_count(host.rawCore) >= 4
        })
        XCTAssertEqual(t3Done.wait(timeout: .now() + 0.05), .timedOut)
        XCTAssertEqual(t4Done.wait(timeout: .now()), .timedOut)
        XCTAssertFalse(stateA.isFinished)

        stateA.release.signal()
        XCTAssertEqual(t1Done.wait(timeout: .now() + 2.0), .success)
        XCTAssertEqual(t2Done.wait(timeout: .now() + 2.0), .success)
        XCTAssertEqual(t3Done.wait(timeout: .now() + 2.0), .success)
        XCTAssertEqual(t4Done.wait(timeout: .now() + 2.0), .success)
        XCTAssertEqual(t5Done.wait(timeout: .now() + 2.0), .success)
        XCTAssertTrue(stateA.isFinished)

        host.opsPointer.pointee.on_surface_teardown?(host.opsPointer.pointee.host_ctx, surface)
    }

    private func runReplacementSinkClearRetiredTest(secondSwapSink: NvDirectEventSink?) {
        final class RetiringCtxA: @unchecked Sendable {
            let host: AppleCameraHost
            var sinkB = NvDirectEventSink(sink_ctx: nil, emit_fn: nil)
            let sinkC: NvDirectEventSink?
            let swappedB = DispatchSemaphore(value: 0)
            let allowSwapC = DispatchSemaphore(value: 0)
            let swappedC = DispatchSemaphore(value: 0)
            let allowReturn = DispatchSemaphore(value: 0)
            private let lock = NSLock()
            private var _finished = false

            init(host: AppleCameraHost, sinkC: NvDirectEventSink?) {
                self.host = host
                self.sinkC = sinkC
            }

            func onEmit() {
                host.setEventSink(sinkB)
                swappedB.signal()
                if let sinkC {
                    allowSwapC.wait()
                    host.setEventSink(sinkC)
                    swappedC.signal()
                }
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

        final class ClearingCtxB: @unchecked Sendable {
            let host: AppleCameraHost
            let ptrA: UnsafeRawPointer
            let ctxA: RetiringCtxA
            let entered = DispatchSemaphore(value: 0)
            let clearReturned = DispatchSemaphore(value: 0)
            private let lock = NSLock()
            private var _clearMatched = true
            private var _sawAFinished = false

            init(host: AppleCameraHost, ptrA: UnsafeRawPointer, ctxA: RetiringCtxA) {
                self.host = host
                self.ptrA = ptrA
                self.ctxA = ctxA
            }

            func onEmit() {
                entered.signal()
                let matched = host.clearEventSink(ifContextMatches: ptrA)
                let finished = ctxA.isFinished
                lock.lock()
                _clearMatched = matched
                _sawAFinished = finished
                lock.unlock()
                clearReturned.signal()
            }

            var clearMatched: Bool {
                lock.lock()
                defer { lock.unlock() }
                return _clearMatched
            }

            var sawAFinished: Bool {
                lock.lock()
                defer { lock.unlock() }
                return _sawAFinished
            }
        }

        let trampolineA: NvDirectEventSinkFn = { ctx, _, _, _, _, _, _ in
            guard let ctx else { return ModStatus.nullHandle.rawValue }
            Unmanaged<RetiringCtxA>.fromOpaque(ctx).takeUnretainedValue().onEmit()
            return ModStatus.ok.rawValue
        }
        let trampolineB: NvDirectEventSinkFn = { ctx, _, _, _, _, _, _ in
            guard let ctx else { return ModStatus.nullHandle.rawValue }
            Unmanaged<ClearingCtxB>.fromOpaque(ctx).takeUnretainedValue().onEmit()
            return ModStatus.ok.rawValue
        }

        let host = AppleCameraHost()
        let surface = NvSurfaceToken(surface_id: secondSwapSink == nil ? 205 : 206, reload_gen: 1)
        let ctxA = RetiringCtxA(host: host, sinkC: secondSwapSink)
        let ptrA = Unmanaged.passUnretained(ctxA).toOpaque()
        let ctxB = ClearingCtxB(host: host, ptrA: UnsafeRawPointer(ptrA), ctxA: ctxA)
        let ptrB = Unmanaged.passUnretained(ctxB).toOpaque()
        ctxA.sinkB = NvDirectEventSink(sink_ctx: ptrB, emit_fn: trampolineB)
        host.setEventSink(NvDirectEventSink(sink_ctx: ptrA, emit_fn: trampolineA))

        // T1 enters `emit_fn(ptrA)`, re-entrantly swaps `sinkA -> sinkB`, and stays inside `emit_fn(ptrA)`.
        let t1Done = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            _ = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
            t1Done.signal()
        }
        XCTAssertEqual(ctxA.swappedB.wait(timeout: .now() + 2.0), .success)

        // T2 enters replacement `emit_fn(sinkB)` and calls `clear_if_ctx(ptrA)` while T1 is still active.
        let t2Done = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            _ = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
            t2Done.signal()
        }
        XCTAssertEqual(ctxB.entered.wait(timeout: .now() + 2.0), .success)
        XCTAssertTrue(waitUntilSinkCondition {
            nv_camera_apple_core_sink_waiter_count(host.rawCore) >= 1
        })

        if secondSwapSink != nil {
            // T1 swaps to `sinkC` while T2 is waiting: must NOT deadlock T1 or T2, and T2 must still wait for T1.
            ctxA.allowSwapC.signal()
            XCTAssertEqual(ctxA.swappedC.wait(timeout: .now() + 2.0), .success)
        }

        XCTAssertEqual(ctxB.clearReturned.wait(timeout: .now() + 0.05), .timedOut)
        XCTAssertFalse(ctxA.isFinished)

        // Releasing T1 must unblock T2 only after T1 finishes `emit_fn(ptrA)`.
        ctxA.allowReturn.signal()
        XCTAssertEqual(ctxB.clearReturned.wait(timeout: .now() + 2.0), .success)
        XCTAssertEqual(t2Done.wait(timeout: .now() + 2.0), .success)
        XCTAssertEqual(t1Done.wait(timeout: .now() + 2.0), .success)
        XCTAssertTrue(ctxA.isFinished)
        XCTAssertTrue(ctxB.sawAFinished)
        XCTAssertFalse(ctxB.clearMatched)

        host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        host.opsPointer.pointee.on_surface_teardown?(host.opsPointer.pointee.host_ctx, surface)
    }

    func testReentrantClearIfCtxFromReplacementSinkDrainsRetiredCallback() {
        runReplacementSinkClearRetiredTest(secondSwapSink: nil)
    }

    func testReentrantClearIfCtxFromReplacementSinkSurvivesConcurrentSwapByRetiredCallback() {
        let sinkCBox = AtomicCounterBox()
        let sinkC = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(sinkCBox).toOpaque(),
            emit_fn: countingSinkTrampoline
        )
        withExtendedLifetime(sinkCBox) {
            runReplacementSinkClearRetiredTest(secondSwapSink: sinkC)
        }
    }
}
