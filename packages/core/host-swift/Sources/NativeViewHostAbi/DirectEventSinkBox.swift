import CNvAbi
import Foundation

/// Thread-safe, invalidation-aware box holding an `NvDirectEventSink` for Apple Direct-FFI
/// module leaves bridging C/ObjC push callbacks into `libnv_runtime`'s `DirectEventHub`.
///
/// Uses an in-flight emission counter and `NSCondition` drain mirroring `NativeViewAppSceneAppleCore`
/// so `invalidate()` blocks until all other-thread emissions finish before callers free `sink_ctx`.
public final class DirectEventSinkBox: @unchecked Sendable {
    private struct Lease {
        let threadId: ObjectIdentifier
        let generation: UInt64
    }

    private let condition = NSCondition()
    private var alive = true
    private var sink: NvDirectEventSink
    private var sinkGeneration: UInt64 = 0
    private var inFlightLeases: [Lease] = []
    private var drainingThreads: Set<ObjectIdentifier> = []
    private var drainingWaiters: Int = 0

    public init(_ sink: NvDirectEventSink = NvDirectEventSink(sink_ctx: nil, emit_fn: nil)) {
        self.sink = sink
    }

    public func set(_ next: NvDirectEventSink) {
        condition.lock()
        defer { condition.unlock() }
        guard alive else {
            drainOtherThreadsLocked(belowGeneration: nil)
            return
        }
        let hadPreviousSink = sink.emit_fn != nil
        let shouldDrain: Bool
        let drainCutoff: UInt64
        if hadPreviousSink {
            sinkGeneration &+= 1
            drainCutoff = sinkGeneration
            shouldDrain = true
        } else if next.emit_fn == nil {
            drainCutoff = sinkGeneration
            shouldDrain = true
        } else {
            drainCutoff = sinkGeneration
            shouldDrain = false
        }
        sink = next
        if shouldDrain {
            drainOtherThreadsLocked(belowGeneration: drainCutoff)
        }
    }

    /// Marks the box dead, clears the stored sink, and waits for any in-flight emissions on
    /// other threads to complete before returning so `sink_ctx` can be freed without UAF.
    public func invalidate() {
        condition.lock()
        alive = false
        sink = NvDirectEventSink(sink_ctx: nil, emit_fn: nil)
        sinkGeneration &+= 1
        drainOtherThreadsLocked(belowGeneration: nil)
        condition.unlock()
    }

    /// Executes `body` with the current `NvDirectEventSink` while holding an in-flight lease
    /// that prevents `invalidate()` or sink replacement from returning on another thread until
    /// `body` completes.
    @discardableResult
    public func emit<R>(_ body: (NvDirectEventSink) throws -> R) rethrows -> R? {
        let selfId = ObjectIdentifier(Thread.current)
        condition.lock()
        guard alive, sink.emit_fn != nil else {
            condition.unlock()
            return nil
        }
        let current = sink
        let gen = sinkGeneration
        inFlightLeases.append(Lease(threadId: selfId, generation: gen))
        condition.unlock()
        defer {
            condition.lock()
            if let idx = inFlightLeases.lastIndex(where: { $0.threadId == selfId && $0.generation == gen }) {
                inFlightLeases.remove(at: idx)
            }
            if drainingWaiters > 0 {
                condition.broadcast()
            }
            condition.unlock()
        }
        return try body(current)
    }

    private func drainOtherThreadsLocked(belowGeneration: UInt64?) {
        let selfId = ObjectIdentifier(Thread.current)
        let selfHasLease = inFlightLeases.contains { $0.threadId == selfId }
        let inserted = selfHasLease ? drainingThreads.insert(selfId).inserted : false
        drainingWaiters += 1
        if inserted && drainingWaiters > 1 {
            condition.broadcast()
        }
        defer {
            drainingWaiters -= 1
            if inserted {
                drainingThreads.remove(selfId)
            }
        }
        while inFlightLeases.contains(where: { lease in
            if lease.threadId == selfId {
                return false
            }
            if selfHasLease && drainingThreads.contains(lease.threadId) {
                return false
            }
            if let cutoff = belowGeneration {
                return lease.generation < cutoff
            }
            return true
        }) {
            condition.wait()
        }
    }
}
