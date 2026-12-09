import Foundation
import NativeViewHost
import XCTest

final class ConcurrencyTests: XCTestCase {
    private enum SampleError: Error { case boom }

    func testLockedStateReadsWritesAndUnlocksOnThrow() {
        let box = NvLockedState(10)
        XCTAssertEqual(box.value, 10)
        box.value = 25
        XCTAssertEqual(box.value, 25)

        XCTAssertThrowsError(try box.withLock { state -> Int in
            state = 99
            throw SampleError.boom
        })
        XCTAssertEqual(box.value, 99)

        let mapped = box.withLockUnchecked { state -> Int in
            state += 1
            return state
        }
        XCTAssertEqual(mapped, 100)
    }

    func testLockedStateConcurrentIncrementsAreRaceFree() {
        let counter = NvLockedState(0)
        let workers = 8
        let iterations = 500
        let group = DispatchGroup()
        let queue = DispatchQueue(label: "nv.test.locked-state", attributes: .concurrent)

        for _ in 0 ..< workers {
            group.enter()
            queue.async {
                for _ in 0 ..< iterations {
                    counter.withLock { $0 += 1 }
                }
                group.leave()
            }
        }
        XCTAssertEqual(group.wait(timeout: .now() + 5.0), .success)
        XCTAssertEqual(counter.value, workers * iterations)
    }

    func testOpaqueHandleRoundTripsAcrossIsolationDomains() async {
        let ptr = UnsafeMutableRawPointer.allocate(byteCount: 8, alignment: 8)
        defer { ptr.deallocate() }
        let handle = NvOpaqueHandle(OpaquePointer(ptr))
        let echoed = await Task.detached { handle }.value
        XCTAssertEqual(echoed, handle)
        XCTAssertEqual(echoed.raw, OpaquePointer(ptr))
    }

    func testCancellableRequestTrackerDeliveryCancellationAndTombstones() {
        let tracker = NvCancellableRequestTracker<String>(maxCancelTombstones: 2)
        let delivered = NvLockedState<[String]>([])

        // 1. Normal single-shot delivery; second deliver is suppressed.
        let box1 = tracker.registerOrSuppress(requestId: 1) { res in
            if case let .success(v) = res { delivered.withLock { $0.append(v) } }
        }
        XCTAssertNotNil(box1)
        box1?.deliver(.success("one"))
        box1?.deliver(.success("one-dup"))
        XCTAssertEqual(delivered.value, ["one"])

        // 2. Cancel active request returns true and suppresses completion.
        let box2 = tracker.registerOrSuppress(requestId: 2) { res in
            if case let .success(v) = res { delivered.withLock { $0.append(v) } }
        }
        XCTAssertNotNil(box2)
        XCTAssertTrue(tracker.cancel(requestId: 2))
        box2?.deliver(.success("two"))
        XCTAssertEqual(delivered.value, ["one"])

        // 3. Cancel before register records tombstone; FIFO eviction at capacity 2.
        XCTAssertFalse(tracker.cancel(requestId: 10))
        XCTAssertFalse(tracker.cancel(requestId: 11))
        XCTAssertFalse(tracker.cancel(requestId: 12)) // evicts 10
        XCTAssertNil(tracker.registerOrSuppress(requestId: 11) { _ in })
        XCTAssertNil(tracker.registerOrSuppress(requestId: 12) { _ in })
        let box10 = tracker.registerOrSuppress(requestId: 10) { res in
            if case let .success(v) = res { delivered.withLock { $0.append(v) } }
        }
        XCTAssertNotNil(box10)
        box10?.deliver(.success("ten"))
        XCTAssertEqual(delivered.value, ["one", "ten"])

        // 4. Duplicate requestId supersedes prior active box.
        let oldBox = tracker.registerOrSuppress(requestId: 20) { res in
            if case let .success(v) = res { delivered.withLock { $0.append(v) } }
        }
        let newBox = tracker.registerOrSuppress(requestId: 20) { res in
            if case let .success(v) = res { delivered.withLock { $0.append(v) } }
        }
        oldBox?.deliver(.success("stale"))
        newBox?.deliver(.success("fresh"))
        XCTAssertEqual(delivered.value, ["one", "ten", "fresh"])

        // 5. markDestroyed suppresses active and rejects future registrations.
        let doomed = tracker.registerOrSuppress(requestId: 30) { res in
            if case let .success(v) = res { delivered.withLock { $0.append(v) } }
        }
        tracker.markDestroyed()
        doomed?.deliver(.success("after-destroy"))
        XCTAssertNil(tracker.registerOrSuppress(requestId: 31) { _ in })
        XCTAssertEqual(delivered.value, ["one", "ten", "fresh"])
    }
}
