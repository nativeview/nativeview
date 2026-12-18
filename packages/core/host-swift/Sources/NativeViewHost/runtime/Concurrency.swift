/// Swift 6 strict-concurrency primitives shared across NativeViewHost, Apple Direct-FFI
/// module leaves, and SwiftUI overlays (`NvLockedState`, `NvOpaqueHandle`, `NvCancelTombstones`,
/// and `NvCancellableRequestTracker`).

import Foundation

/// Mutex-guarded mutable state safe to share across Swift 6 isolation domains.
///
/// Replaces ad-hoc `NSLock` + `@unchecked Sendable` classes and `nonisolated(unsafe) static var`
/// caches with one lock-disciplined box. Prefer `withLock` (which requires a `Sendable` return
/// value) over `withLockUnchecked` whenever possible.
public final class NvLockedState<State>: @unchecked Sendable {
    private let lock = NSLock()
    private var state: State

    public init(_ initialState: State) {
        self.state = initialState
    }

    /// Runs `body` while holding the lock, returning a `Sendable` result.
    @discardableResult
    public func withLock<R: Sendable>(_ body: (inout State) throws -> R) rethrows -> R {
        lock.lock()
        defer { lock.unlock() }
        return try body(&state)
    }

    /// Runs `body` while holding the lock without requiring `R: Sendable`.
    @discardableResult
    public func withLockUnchecked<R>(_ body: (inout State) throws -> R) rethrows -> R {
        lock.lock()
        defer { lock.unlock() }
        return try body(&state)
    }
}

public extension NvLockedState where State: Sendable {
    /// Atomically reads or replaces the locked value.
    var value: State {
        get { withLock { $0 } }
        set { withLock { $0 = newValue } }
    }
}

/// Sendable value wrapper for an unmanaged C `OpaquePointer` whose underlying C/ObjC handle is
/// thread-safe or externally synchronized. Keeps Swift host classes compiler-checked `Sendable`.
public struct NvOpaqueHandle: Hashable, @unchecked Sendable {
    public let raw: OpaquePointer

    @inlinable
    public init(_ raw: OpaquePointer) {
        self.raw = raw
    }
}

/// Bounded FIFO set of request ids cancelled before their request started: a cancel that races
/// ahead of its request leaves a tombstone the request consumes, and the oldest tombstones are
/// evicted beyond `capacity` so unmatched cancels cannot grow memory.
public struct NvCancelTombstones: Sendable {
    private var ids: Set<UInt64> = []
    private var order: [UInt64] = []
    private let capacity: Int

    public init(capacity: Int = 256) {
        self.capacity = max(1, capacity)
    }

    /// Records a tombstone for `requestId` (idempotent), evicting the oldest beyond capacity.
    public mutating func insert(_ requestId: UInt64) {
        guard ids.insert(requestId).inserted else { return }
        order.append(requestId)
        if order.count > capacity {
            ids.remove(order.removeFirst())
        }
    }

    /// Removes the tombstone for `requestId`, returning whether one was recorded.
    public mutating func consume(_ requestId: UInt64) -> Bool {
        guard ids.remove(requestId) != nil else { return false }
        if let idx = order.firstIndex(of: requestId) {
            order.remove(at: idx)
        }
        return true
    }

    public mutating func removeAll() {
        ids.removeAll()
        order.removeAll()
    }
}

/// Single-shot, cancellation-aware callback box owned by ``NvCancellableRequestTracker``.
///
/// Holds a `weak` reference to its tracker so `tracker -> active[id] -> box` never forms a retain
/// cycle. `@unchecked Sendable` is sound because `requestId` and `completion` are immutable
/// `Sendable` constants and `tracker` is initialized once in `init`, never reassigned, and loaded
/// atomically through Swift's weak side table.
public final class NvCancellableRequestBox<Value: Sendable>: @unchecked Sendable {
    public let requestId: UInt64
    public let completion: @Sendable (Result<Value, DirectError>) -> Void
    private weak var tracker: NvCancellableRequestTracker<Value>?

    fileprivate init(
        requestId: UInt64,
        tracker: NvCancellableRequestTracker<Value>,
        completion: @escaping @Sendable (Result<Value, DirectError>) -> Void
    ) {
        self.requestId = requestId
        self.tracker = tracker
        self.completion = completion
    }

    /// Claims completion for this box. Returns `true` if suppressed (cancelled, superseded,
    /// already delivered, or tracker destroyed/deallocated), `false` if this call should invoke
    /// `completion`.
    public func finish() -> Bool {
        guard let tracker else { return true }
        return tracker.finish(self)
    }

    /// Delivers `result` to `completion` iff this box was not cancelled, superseded, or destroyed.
    public func deliver(_ result: Result<Value, DirectError>) {
        if !finish() {
            completion(result)
        }
    }
}

/// Thread-safe in-flight request + bounded cancel-tombstone tracker for async Direct-FFI hosts.
public final class NvCancellableRequestTracker<Value: Sendable>: Sendable {
    private struct State {
        var destroyed = false
        var active: [UInt64: NvCancellableRequestBox<Value>] = [:]
        var tombstones: NvCancelTombstones
    }

    private let state: NvLockedState<State>

    public init(maxCancelTombstones: Int = 256) {
        self.state = NvLockedState(State(tombstones: NvCancelTombstones(capacity: maxCancelTombstones)))
    }

    /// Registers `requestId` unless the host was destroyed or a matching cancel tombstone arrived
    /// early. Any previously active box with the same `requestId` is superseded (suppressed) and
    /// released outside the lock.
    public func registerOrSuppress(
        requestId: UInt64,
        completion: @escaping @Sendable (Result<Value, DirectError>) -> Void
    ) -> NvCancellableRequestBox<Value>? {
        let (box, displaced): (NvCancellableRequestBox<Value>?, NvCancellableRequestBox<Value>?) = state.withLock { s in
            if s.destroyed {
                return (nil, nil)
            }
            if s.tombstones.consume(requestId) {
                return (nil, nil)
            }
            let box = NvCancellableRequestBox(requestId: requestId, tracker: self, completion: completion)
            let previous = s.active.updateValue(box, forKey: requestId)
            return (box, previous)
        }
        withExtendedLifetime(displaced) {}
        return box
    }

    /// Claims `box` at most once. Returns `true` when suppressed (cancelled/superseded/destroyed).
    public func finish(_ box: NvCancellableRequestBox<Value>) -> Bool {
        let (suppressed, removed): (Bool, NvCancellableRequestBox<Value>?) = state.withLock { s in
            if s.destroyed {
                if s.active[box.requestId] === box {
                    return (true, s.active.removeValue(forKey: box.requestId))
                }
                return (true, nil)
            }
            guard s.active[box.requestId] === box else {
                return (true, nil)
            }
            return (false, s.active.removeValue(forKey: box.requestId))
        }
        withExtendedLifetime(removed) {}
        return suppressed
    }

    /// Cancels an active request (`true`) or records a bounded FIFO tombstone (`false`).
    /// Post-destroy cancellations are no-ops returning `false` without inserting tombstones.
    @discardableResult
    public func cancel(requestId: UInt64) -> Bool {
        let (cancelled, removed): (Bool, NvCancellableRequestBox<Value>?) = state.withLock { s in
            if s.destroyed {
                return (false, nil)
            }
            if let removed = s.active.removeValue(forKey: requestId) {
                return (true, removed)
            }
            s.tombstones.insert(requestId)
            return (false, nil)
        }
        withExtendedLifetime(removed) {}
        return cancelled
    }

    /// Marks the owning host destroyed and suppresses all active and future requests.
    /// Active boxes are released outside the lock to prevent re-entrant `NSLock` deadlocks.
    public func markDestroyed() {
        let removed: [UInt64: NvCancellableRequestBox<Value>] = state.withLock { s in
            s.destroyed = true
            let active = s.active
            s.active = [:]
            s.tombstones.removeAll()
            return active
        }
        withExtendedLifetime(removed) {}
    }
}
