import CNvAbi
import Foundation

/// Thread-safe, invalidation-aware box holding an `NvDirectEventSink` for Apple Direct-FFI
/// module leaves bridging C/ObjC push callbacks into `libnv_runtime`'s `DirectEventHub`.
public final class DirectEventSinkBox: @unchecked Sendable {
    private let lock = NSLock()
    private var alive = true
    private var sink: NvDirectEventSink

    public init(_ sink: NvDirectEventSink = NvDirectEventSink(sink_ctx: nil, emit_fn: nil)) {
        self.sink = sink
    }

    public func set(_ next: NvDirectEventSink) {
        lock.lock()
        defer { lock.unlock() }
        if alive { sink = next }
    }

    public func invalidate() {
        lock.lock()
        defer { lock.unlock() }
        alive = false
        sink = NvDirectEventSink(sink_ctx: nil, emit_fn: nil)
    }

    public func snapshot() -> NvDirectEventSink? {
        lock.lock()
        defer { lock.unlock() }
        guard alive, sink.emit_fn != nil else { return nil }
        return sink
    }
}
