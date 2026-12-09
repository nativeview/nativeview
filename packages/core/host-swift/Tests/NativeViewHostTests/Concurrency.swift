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

    func testCancellableRequestTrackerTombstoneReuseAndPostDestroyCancel() {
        // Capacity 1: cancel(10) -> registerOrSuppress(10) -> cancel(10) must keep 10 suppressed.
        // Without removing consumed IDs from cancelOrder, the stale [10] entry would overflow
        // capacity on the second cancel(10) and immediately evict the live tombstone for 10.
        let cap1 = NvCancellableRequestTracker<Int>(maxCancelTombstones: 1)
        XCTAssertFalse(cap1.cancel(requestId: 10))
        XCTAssertNil(cap1.registerOrSuppress(requestId: 10) { _ in })
        XCTAssertFalse(cap1.cancel(requestId: 10))
        XCTAssertNil(cap1.registerOrSuppress(requestId: 10) { _ in })

        // Capacity 2: consumed tombstone must not occupy a FIFO slot or evict an active tombstone.
        let cap2 = NvCancellableRequestTracker<Int>(maxCancelTombstones: 2)
        XCTAssertFalse(cap2.cancel(requestId: 1))
        XCTAssertNil(cap2.registerOrSuppress(requestId: 1) { _ in })
        XCTAssertFalse(cap2.cancel(requestId: 2))
        XCTAssertFalse(cap2.cancel(requestId: 1))
        // Both 1 and 2 must remain active tombstones.
        XCTAssertNil(cap2.registerOrSuppress(requestId: 1) { _ in })
        XCTAssertNil(cap2.registerOrSuppress(requestId: 2) { _ in })

        // Post-destroy cancel returns false and never re-enables or inserts tombstones.
        cap2.markDestroyed()
        XCTAssertFalse(cap2.cancel(requestId: 99))
        XCTAssertNil(cap2.registerOrSuppress(requestId: 99) { _ in })
    }

    func testCancellableRequestTrackerBreaksRetainCycleAndSuppressesAfterDealloc() {
        weak var weakTracker: NvCancellableRequestTracker<String>?
        var escapedBox: NvCancellableRequestBox<String>?
        let delivered = NvLockedState(0)

        do {
            let tracker = NvCancellableRequestTracker<String>()
            weakTracker = tracker
            escapedBox = tracker.registerOrSuppress(requestId: 42) { _ in
                delivered.withLock { $0 += 1 }
            }
            XCTAssertNotNil(escapedBox)
        }

        // Tracker must deallocate even while an active box was never cancelled or finished.
        XCTAssertNil(weakTracker)
        XCTAssertEqual(escapedBox?.finish(), true)
        escapedBox?.deliver(.success("late"))
        XCTAssertEqual(delivered.value, 0)
    }

    private final class DeinitHook: @unchecked Sendable {
        private let onDeinit: @Sendable () -> Void
        init(_ onDeinit: @escaping @Sendable () -> Void) { self.onDeinit = onDeinit }
        deinit { onDeinit() }
    }

    func testCancellableRequestTrackerDeallocatesBoxesOutsideLock() {
        let tracker = NvCancellableRequestTracker<Int>()
        let reentered = NvLockedState(0)

        func makeCompletion(_ id: UInt64) -> @Sendable (Result<Int, DirectError>) -> Void {
            let hook = DeinitHook {
                // Re-entering tracker from box deinit would deadlock NSLock if dealloc ran under lock.
                _ = tracker.cancel(requestId: id + 10_000)
                reentered.withLock { $0 += 1 }
            }
            return { _ in _ = hook }
        }

        // 1. Supersede via registerOrSuppress (drop caller ref so tracker holds the sole ref).
        _ = tracker.registerOrSuppress(requestId: 1, completion: makeCompletion(1))
        _ = tracker.registerOrSuppress(requestId: 1, completion: makeCompletion(2))

        // 2. Cancel active request (tracker holds the sole ref).
        XCTAssertTrue(tracker.cancel(requestId: 1))

        // 3. markDestroyed clears remaining active boxes outside lock.
        _ = tracker.registerOrSuppress(requestId: 3, completion: makeCompletion(3))
        _ = tracker.registerOrSuppress(requestId: 4, completion: makeCompletion(4))
        tracker.markDestroyed()

        XCTAssertEqual(reentered.value, 4)
    }

    func testCancellableRequestTrackerConcurrentDeliverCancelDestroyIsSingleShot() {
        let queue = DispatchQueue(label: "nv.test.cancellable-race", attributes: .concurrent)

        for round in 0 ..< 25 {
            let tracker = NvCancellableRequestTracker<Int>(maxCancelTombstones: 16)
            let requestCount = 64
            let counts = NvLockedState([Int](repeating: 0, count: requestCount))
            let group = DispatchGroup()

            var boxes: [NvCancellableRequestBox<Int>] = []
            boxes.reserveCapacity(requestCount)
            for id in 0 ..< requestCount {
                let reqId = UInt64(id)
                guard let box = tracker.registerOrSuppress(requestId: reqId, completion: { _ in
                    counts.withLock { $0[id] += 1 }
                }) else {
                    XCTFail("round \(round): unexpected nil box for fresh id \(id)")
                    continue
                }
                boxes.append(box)
            }

            // Race duplicate deliveries, cancels, and markDestroyed concurrently across all boxes.
            for (id, box) in boxes.enumerated() {
                let reqId = UInt64(id)
                group.enter()
                queue.async {
                    box.deliver(.success(id))
                    group.leave()
                }
                group.enter()
                queue.async {
                    box.deliver(.success(id))
                    group.leave()
                }
                group.enter()
                queue.async {
                    _ = tracker.cancel(requestId: reqId)
                    group.leave()
                }
                if id == requestCount / 2 {
                    group.enter()
                    queue.async {
                        tracker.markDestroyed()
                        group.leave()
                    }
                }
            }

            XCTAssertEqual(group.wait(timeout: .now() + 10.0), .success, "round \(round) timed out")
            let snapshot = counts.value
            for (id, count) in snapshot.enumerated() {
                XCTAssertLessThanOrEqual(count, 1, "round \(round) request \(id) delivered \(count) times")
            }
        }
    }
}
