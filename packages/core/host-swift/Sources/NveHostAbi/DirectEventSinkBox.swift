import CNveAbi
import Foundation

/// Thread-safe, invalidation-aware box holding an `NveDirectEventSink` for Apple Direct-FFI
/// module leaves bridging C/ObjC push callbacks into `libnve_runtime`'s `DirectEventHub`.
public final class DirectEventSinkBox: @unchecked Sendable {
    private let lock = NSLock()
    private var alive = true
    private var sink: NveDirectEventSink

    public init(_ sink: NveDirectEventSink = NveDirectEventSink(sink_ctx: nil, emit_fn: nil)) {
        self.sink = sink
    }

    public func set(_ next: NveDirectEventSink) {
        lock.lock()
        defer { lock.unlock() }
        if alive { sink = next }
    }

    public func invalidate() {
        lock.lock()
        defer { lock.unlock() }
        alive = false
        sink = NveDirectEventSink(sink_ctx: nil, emit_fn: nil)
    }

    public func snapshot() -> NveDirectEventSink? {
        lock.lock()
        defer { lock.unlock() }
        guard alive, sink.emit_fn != nil else { return nil }
        return sink
    }
}
