import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import XCTest

private final class DrainTestContext: @unchecked Sendable {
    let enteredEmit = DispatchSemaphore(value: 0)
    let allowFinish = DispatchSemaphore(value: 0)
    let lock = NSLock()
    var emitFinished = false
    var invalidatedBeforeEmitFinished = false
    var callCount = 0
}

private let blockingEmitFn: NvDirectEventSinkFn = { ctx, _, _, _, _, _, _ in
    guard let ctx else { return ModStatus.invalidArg.rawValue }
    let state = Unmanaged<DrainTestContext>.fromOpaque(ctx).takeUnretainedValue()
    state.lock.lock()
    state.callCount += 1
    state.lock.unlock()
    state.enteredEmit.signal()
    _ = state.allowFinish.wait(timeout: .now() + 5.0)
    state.lock.lock()
    state.emitFinished = true
    state.lock.unlock()
    return ModStatus.ok.rawValue
}

private let countingEmitFn: NvDirectEventSinkFn = { ctx, _, _, _, _, _, _ in
    guard let ctx else { return ModStatus.invalidArg.rawValue }
    let state = Unmanaged<DrainTestContext>.fromOpaque(ctx).takeUnretainedValue()
    state.lock.lock()
    state.callCount += 1
    state.lock.unlock()
    return ModStatus.ok.rawValue
}

final class DirectEventSinkBoxTests: XCTestCase {
    func testInvalidateWaitsForInFlightEmitBeforeReturning() {
        let state = DrainTestContext()
        let sink = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(state).toOpaque(),
            emit_fn: blockingEmitFn
        )
        let box = DirectEventSinkBox(sink)

        let emitDone = expectation(description: "background emit completed")
        DispatchQueue.global(qos: .userInitiated).async {
            let rc = box.emit { s in
                s.emit_fn?(s.sink_ctx, NvSurfaceToken(surface_id: 0, reload_gen: 0), 1, 1, 0, nil, 0)
            }
            XCTAssertEqual(rc, ModStatus.ok.rawValue)
            emitDone.fulfill()
        }

        XCTAssertEqual(state.enteredEmit.wait(timeout: .now() + 2.0), .success)

        let invalidateDone = expectation(description: "invalidate returned after emit drained")
        DispatchQueue.global(qos: .userInitiated).async {
            box.invalidate()
            state.lock.lock()
            state.invalidatedBeforeEmitFinished = !state.emitFinished
            state.lock.unlock()
            invalidateDone.fulfill()
        }

        // Release the blocked emitter shortly after invalidate starts waiting.
        DispatchQueue.global(qos: .userInitiated).asyncAfter(deadline: .now() + 0.05) {
            state.allowFinish.signal()
        }

        wait(for: [emitDone, invalidateDone], timeout: 3.0)
        state.lock.lock()
        XCTAssertFalse(state.invalidatedBeforeEmitFinished, "invalidate() returned while emit() was still in flight")
        state.lock.unlock()

        // Subsequent emissions after invalidate() must be no-ops.
        let postInvalidate = box.emit { _ in 42 }
        XCTAssertNil(postInvalidate)
    }

    func testReentrantInvalidateFromSameThreadDoesNotDeadlock() {
        let state = DrainTestContext()
        let sink = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(state).toOpaque(),
            emit_fn: countingEmitFn
        )
        let box = DirectEventSinkBox(sink)

        let rc = box.emit { s -> Int32 in
            box.invalidate()
            return s.emit_fn?(s.sink_ctx, NvSurfaceToken(surface_id: 0, reload_gen: 0), 1, 1, 0, nil, 0) ?? -1
        }
        XCTAssertEqual(rc, ModStatus.ok.rawValue)
        XCTAssertEqual(state.callCount, 1)
        XCTAssertNil(box.emit { _ in 1 })
    }

    func testSetReplacingLiveSinkDrainsPreviousSinkWithoutStarvingOnNewSink() {
        let stateA = DrainTestContext()
        let stateB = DrainTestContext()
        let sinkA = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(stateA).toOpaque(),
            emit_fn: blockingEmitFn
        )
        let box = DirectEventSinkBox(sinkA)

        // Start a blocked emission on sinkA (generation 0).
        let emitADone = expectation(description: "sinkA emit finished")
        DispatchQueue.global(qos: .userInitiated).async {
            let rc = box.emit { s in
                s.emit_fn?(s.sink_ctx, NvSurfaceToken(surface_id: 0, reload_gen: 0), 1, 1, 0, nil, 0)
            }
            XCTAssertEqual(rc, ModStatus.ok.rawValue)
            emitADone.fulfill()
        }
        XCTAssertEqual(stateA.enteredEmit.wait(timeout: .now() + 2.0), .success)

        // Replace sinkA with sinkB: must wait for sinkA to finish, NOT sinkB.
        let setBDone = expectation(description: "set(sinkB) drained sinkA")
        let replacedBeforeAFinished = DrainTestContext()
        DispatchQueue.global(qos: .userInitiated).async {
            let sinkB = NvDirectEventSink(
                sink_ctx: Unmanaged.passUnretained(stateB).toOpaque(),
                emit_fn: blockingEmitFn
            )
            box.set(sinkB)
            stateA.lock.lock()
            let finished = stateA.emitFinished
            stateA.lock.unlock()
            replacedBeforeAFinished.lock.lock()
            replacedBeforeAFinished.invalidatedBeforeEmitFinished = !finished
            replacedBeforeAFinished.lock.unlock()
            setBDone.fulfill()
        }

        // Start a blocked emission on sinkB (generation 1) while set(sinkB) is draining sinkA.
        let emitBDone = expectation(description: "sinkB emit finished")
        DispatchQueue.global(qos: .userInitiated).asyncAfter(deadline: .now() + 0.03) {
            let rc = box.emit { s in
                s.emit_fn?(s.sink_ctx, NvSurfaceToken(surface_id: 0, reload_gen: 0), 1, 2, 0, nil, 0)
            }
            XCTAssertEqual(rc, ModStatus.ok.rawValue)
            emitBDone.fulfill()
        }
        XCTAssertEqual(stateB.enteredEmit.wait(timeout: .now() + 2.0), .success)

        // Release sinkA while sinkB is STILL blocked: set(sinkB) must return promptly!
        stateA.allowFinish.signal()
        wait(for: [emitADone, setBDone], timeout: 2.0)

        replacedBeforeAFinished.lock.lock()
        XCTAssertFalse(
            replacedBeforeAFinished.invalidatedBeforeEmitFinished,
            "set(sinkB) returned before in-flight sinkA emit drained"
        )
        replacedBeforeAFinished.lock.unlock()

        // Release sinkB so cleanup finishes cleanly.
        stateB.allowFinish.signal()
        wait(for: [emitBDone], timeout: 2.0)
    }

    func testConcurrentSetNilAndSetValidDoesNotStarveDrain() {
        let stateA = DrainTestContext()
        let stateB = DrainTestContext()
        let sinkA = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(stateA).toOpaque(),
            emit_fn: blockingEmitFn
        )
        let box = DirectEventSinkBox(sinkA)

        let emitADone = expectation(description: "sinkA emit finished")
        DispatchQueue.global(qos: .userInitiated).async {
            _ = box.emit { s in
                s.emit_fn?(s.sink_ctx, NvSurfaceToken(surface_id: 0, reload_gen: 0), 1, 1, 0, nil, 0)
            }
            emitADone.fulfill()
        }
        XCTAssertEqual(stateA.enteredEmit.wait(timeout: .now() + 2.0), .success)

        let setNilDone = expectation(description: "set(nil) completed without starvation")
        let setBDone = expectation(description: "set(sinkB) completed")
        DispatchQueue.global(qos: .userInitiated).async {
            box.set(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
            stateA.lock.lock()
            XCTAssertTrue(stateA.emitFinished, "set(nil) returned while sinkA was still in flight")
            stateA.lock.unlock()
            setNilDone.fulfill()
        }

        // Concurrently install sinkB and issue continuous emits on sinkB while sinkA is still blocked.
        let stopStorm = DrainTestContext()
        let stormDone = expectation(description: "emit storm finished")
        DispatchQueue.global(qos: .userInitiated).asyncAfter(deadline: .now() + 0.02) {
            let sinkB = NvDirectEventSink(
                sink_ctx: Unmanaged.passUnretained(stateB).toOpaque(),
                emit_fn: countingEmitFn
            )
            box.set(sinkB)
            setBDone.fulfill()
            while true {
                stopStorm.lock.lock()
                let done = stopStorm.emitFinished
                stopStorm.lock.unlock()
                if done { break }
                _ = box.emit { s in
                    s.emit_fn?(s.sink_ctx, NvSurfaceToken(surface_id: 0, reload_gen: 0), 1, 2, 0, nil, 0)
                }
            }
            stormDone.fulfill()
        }

        DispatchQueue.global(qos: .userInitiated).asyncAfter(deadline: .now() + 0.06) {
            stateA.allowFinish.signal()
        }

        wait(for: [emitADone, setNilDone, setBDone], timeout: 3.0)
        stopStorm.lock.lock()
        stopStorm.emitFinished = true
        stopStorm.lock.unlock()
        wait(for: [stormDone], timeout: 2.0)
    }

    func testTwoThreadMutualReentrantInvalidateDoesNotDeadlock() {
        let state = DrainTestContext()
        let sink = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(state).toOpaque(),
            emit_fn: countingEmitFn
        )
        let box = DirectEventSinkBox(sink)

        let bothEntered = DispatchGroup()
        let releaseInvalidate = DispatchSemaphore(value: 0)
        let threadADone = expectation(description: "thread A completed re-entrant invalidate")
        let threadBDone = expectation(description: "thread B completed re-entrant invalidate")

        for done in [threadADone, threadBDone] {
            bothEntered.enter()
            DispatchQueue.global(qos: .userInitiated).async {
                let rc = box.emit { s -> Int32 in
                    bothEntered.leave()
                    _ = releaseInvalidate.wait(timeout: .now() + 2.0)
                    box.invalidate()
                    return s.emit_fn?(s.sink_ctx, NvSurfaceToken(surface_id: 0, reload_gen: 0), 1, 1, 0, nil, 0) ?? -1
                }
                XCTAssertEqual(rc, ModStatus.ok.rawValue)
                done.fulfill()
            }
        }

        XCTAssertEqual(bothEntered.wait(timeout: .now() + 2.0), .success)
        releaseInvalidate.signal()
        releaseInvalidate.signal()

        wait(for: [threadADone, threadBDone], timeout: 3.0)
        XCTAssertEqual(state.callCount, 2)
        XCTAssertNil(box.emit { _ in 1 })
    }
}
