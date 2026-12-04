import CNvAbi
import NativeViewHostAbi

extension NvRuntimeSession {
    /// Renders, reconciles, lays out, and publishes; `true` when a new scene was published.
    @discardableResult
    public func tick(dt: Float = 0) throws -> Bool {
        var changed: UInt32 = 0
        try check(api.pointee.tick(handle, dt, &changed))
        return changed != 0
    }

    /// Advances one frame at monotonic `nowMs` via `tick_ex`, returning `(changed, demand, nextTickMs)`.
    @discardableResult
    public func tickEx(
        dt: Float = 0,
        nowMs: UInt64 = 0
    ) throws -> (changed: Bool, demand: UInt32, nextTickMs: UInt32) {
        var out = NvTickOutcome()
        try check(api.pointee.tick_ex(handle, dt, nowMs, &out))
        return (out.changed != 0, out.demand, out.next_tick_ms)
    }

    /// Dispatches host input; `true` when the app requested a re-render.
    @discardableResult
    public func dispatch(_ batch: NvEventBatch) throws -> Bool {
        var changed: UInt32 = 0
        try check(api.pointee.dispatch_events(handle, batch, &changed))
        return changed != 0
    }

    /// Dispatches host input via `dispatch_events_ex`, returning `(changed, NV_INPUT_DISPOSITION_*)`.
    @discardableResult
    public func dispatchEx(_ batch: NvEventBatch) throws -> (changed: Bool, disposition: UInt32) {
        var changed: UInt32 = 0
        var disp: UInt32 = UInt32(NV_INPUT_DISPOSITION_PASS_THROUGH)
        try check(api.pointee.dispatch_events_ex(handle, batch, &changed, &disp))
        return (changed != 0, disp)
    }
}
