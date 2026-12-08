import CNvAbi
import Foundation

/// Thread-safe, invalidation-aware box holding an `NvDirectEventSink` for Apple Direct-FFI
/// module leaves bridging C/ObjC push callbacks into `libnv_runtime`'s `DirectEventHub`.
///
/// Uses an in-flight emission counter and `NSCondition` drain mirroring `NativeViewAppSceneAppleCore`
/// so `invalidate()` blocks until all other-thread emissions finish before callers free `sink_ctx`.
public final class DirectEventSinkBox: @unchecked Sendable {
    private let condition = NSCondition()
    private var alive = true
    private var sink: NvDirectEventSink
    private var inFlightThreads: [ObjectIdentifier] = []
    private var drainingWaiters: Int = 0

    public init(_ sink: NvDirectEventSink = NvDirectEventSink(sink_ctx: nil, emit_fn: nil)) {
        self.sink = sink
    }

    public func set(_ next: NvDirectEventSink) {
        condition.lock()
        defer { condition.unlock() }
        guard alive else { return }
        sink = next
        if next.emit_fn == nil {
            drainOtherThreadsLocked()
        }
    }

    /// Marks the box dead, clears the stored sink, and waits for any in-flight emissions on
    /// other threads to complete before returning so `sink_ctx` can be freed without UAF.
    public func invalidate() {
        condition.lock()
        alive = false
        sink = NvDirectEventSink(sink_ctx: nil, emit_fn: nil)
        drainOtherThreadsLocked()
        condition.unlock()
    }

    /// Executes `body` with the current `NvDirectEventSink` while holding an in-flight lease
    /// that prevents `invalidate()` from returning on another thread until `body` completes.
    @discardableResult
    public func emit<R>(_ body: (NvDirectEventSink) throws -> R) rethrows -> R? {
        let selfId = ObjectIdentifier(Thread.current)
        condition.lock()
        guard alive, sink.emit_fn != nil else {
            condition.unlock()
            return nil
        }
        let current = sink
        inFlightThreads.append(selfId)
        condition.unlock()
        defer {
            condition.lock()
            if let idx = inFlightThreads.lastIndex(of: selfId) {
                inFlightThreads.remove(at: idx)
            }
            if drainingWaiters > 0 {
                condition.broadcast()
            }
            condition.unlock()
        }
        return try body(current)
    }

    private func drainOtherThreadsLocked() {
        let selfId = ObjectIdentifier(Thread.current)
        drainingWaiters += 1
        while inFlightThreads.contains(where: { $0 != selfId }) {
            condition.wait()
        }
        drainingWaiters -= 1
    }
}
