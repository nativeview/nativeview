/// Swift 6 strict-concurrency primitives shared across NativeViewHost, Apple Direct-FFI
/// module leaves, and SwiftUI overlays (`NvLockedState`, `NvOpaqueHandle`, and
/// `NvCancellableRequestTracker`).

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

/// Single-shot, cancellation-aware callback box owned by ``NvCancellableRequestTracker``.
/// Has zero mutable stored properties so Swift 6 verifies `Sendable` conformance automatically.
public final class NvCancellableRequestBox<Value: Sendable>: Sendable {
    public let requestId: UInt64
    public let completion: @Sendable (Result<Value, DirectError>) -> Void
    private let tracker: NvCancellableRequestTracker<Value>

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
    /// already delivered, or host destroyed), `false` if this call should invoke `completion`.
    public func finish() -> Bool {
        tracker.finish(self)
    }

    /// Delivers `result` to `completion` iff this box was not cancelled, superseded, or destroyed.
    public func deliver(_ result: Result<Value, DirectError>) {
        if !tracker.finish(self) {
            completion(result)
        }
    }
}

/// Thread-safe in-flight request + bounded cancel-tombstone tracker for async Direct-FFI hosts.
public final class NvCancellableRequestTracker<Value: Sendable>: Sendable {
    private struct State {
        var destroyed = false
        var active: [UInt64: NvCancellableRequestBox<Value>] = [:]
        var cancelledTombstones: Set<UInt64> = []
        var cancelOrder: [UInt64] = []
    }

    private let maxCancelTombstones: Int
    private let state = NvLockedState(State())

    public init(maxCancelTombstones: Int = 256) {
        self.maxCancelTombstones = max(1, maxCancelTombstones)
    }

    /// Registers `requestId` unless the host was destroyed or a matching cancel tombstone arrived
    /// early. Any previously active box with the same `requestId` is superseded (suppressed).
    public func registerOrSuppress(
        requestId: UInt64,
        completion: @escaping @Sendable (Result<Value, DirectError>) -> Void
    ) -> NvCancellableRequestBox<Value>? {
        state.withLock { s in
            if s.destroyed || s.cancelledTombstones.remove(requestId) != nil {
                return nil
            }
            let box = NvCancellableRequestBox(requestId: requestId, tracker: self, completion: completion)
            s.active[requestId] = box
            return box
        }
    }

    /// Claims `box` at most once. Returns `true` when suppressed (cancelled/superseded/destroyed).
    public func finish(_ box: NvCancellableRequestBox<Value>) -> Bool {
        state.withLock { s in
            if s.destroyed {
                if s.active[box.requestId] === box {
                    s.active.removeValue(forKey: box.requestId)
                }
                return true
            }
            guard s.active[box.requestId] === box else {
                return true
            }
            s.active.removeValue(forKey: box.requestId)
            return false
        }
    }

    /// Cancels an active request (`true`) or records a bounded FIFO tombstone (`false`).
    @discardableResult
    public func cancel(requestId: UInt64) -> Bool {
        state.withLock { s in
            if s.active.removeValue(forKey: requestId) != nil {
                return true
            }
            if s.cancelledTombstones.insert(requestId).inserted {
                s.cancelOrder.append(requestId)
                if s.cancelOrder.count > maxCancelTombstones {
                    let evicted = s.cancelOrder.removeFirst()
                    s.cancelledTombstones.remove(evicted)
                }
            }
            return false
        }
    }

    /// Marks the owning host destroyed and suppresses all active and future requests.
    public func markDestroyed() {
        state.withLock { s in
            s.destroyed = true
            s.active.removeAll()
            s.cancelledTombstones.removeAll()
            s.cancelOrder.removeAll()
        }
    }
}
