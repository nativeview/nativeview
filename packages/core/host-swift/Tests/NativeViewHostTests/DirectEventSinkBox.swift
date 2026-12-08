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
}
