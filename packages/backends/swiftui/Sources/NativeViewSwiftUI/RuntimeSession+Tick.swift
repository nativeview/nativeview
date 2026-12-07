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

    /// Dispatches host input via `dispatch_events_ex`, returning `(changed, NV_INPUT_DISPOSITION_*,
    /// NV_POINTER_OUTCOME_* bits of the batch's raw pointer samples)`.
    @discardableResult
    public func dispatchEx(_ batch: NvEventBatch) throws -> (changed: Bool, disposition: UInt32, pointerOutcome: UInt32) {
        var changed: UInt32 = 0
        var disp: UInt32 = UInt32(NV_INPUT_DISPOSITION_PASS_THROUGH)
        try check(api.pointee.dispatch_events_ex(handle, batch, &changed, &disp))
        let mask = UInt32(NV_INPUT_DISPOSITION_MASK)
        return (changed != 0, disp & mask, disp & ~mask)
    }

    /// Owner thread; live OS gesture settings (touch slop, long-press / double-tap timeouts, fling
    /// threshold, pointer bound). A `0` field keeps the `GESTURE_POLICY` default; `nil` resets all.
    public func setGestureSettings(_ settings: NvGestureSettings?) throws {
        if var s = settings {
            try check(api.pointee.set_gesture_settings(handle, &s))
        } else {
            try check(api.pointee.set_gesture_settings(handle, nil))
        }
    }

    /// Owner thread; forwards live OS `prefers-reduced-motion` (`true` = reduce).
    public func setReducedMotion(_ reduced: Bool) throws {
        try check(api.pointee.set_reduced_motion(handle, reduced ? 1 : 0))
    }

    /// Owner thread; registers a C-ABI `FrameTickHook` plugin vtable and returns its hook id.
    @discardableResult
    public func addTickHook(_ vtable: NvTickHookVtable, context: UnsafeMutableRawPointer?) throws -> UInt64 {
        var v = vtable
        var id: UInt64 = 0
        try check(api.pointee.add_tick_hook(handle, &v, context, &id))
        return id
    }

    /// Owner thread; removes and destroys a previously registered tick hook by id.
    public func removeTickHook(_ id: UInt64) throws {
        try check(api.pointee.remove_tick_hook(handle, id))
    }

    /// Any thread; broadcasts OS memory pressure (`NV_MEMORY_PRESSURE_*`) to this surface's
    /// `MemoryPressureHub` and returns aggregate trim telemetry.
    @discardableResult
    public func notifyMemoryPressure(_ level: NvMemoryPressureLevel) throws -> NvMemoryTrimReport {
        var report = NvMemoryTrimReport()
        try check(api.pointee.notify_memory_pressure(handle, UInt8(level.rawValue), &report))
        return report
    }
}
