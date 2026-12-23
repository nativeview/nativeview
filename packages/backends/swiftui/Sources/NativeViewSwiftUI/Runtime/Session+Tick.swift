import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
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

    // MARK: Surface sizing, Frame-0 boot & host services (ABI v6 / v8)

    public func measureSurface(constraints: NvSizeConstraints, flags: UInt32 = NV_MEASURE_FLAG_DRY_RUN) throws -> NvSurfaceMeasure {
        var c = constraints, out = NvSurfaceMeasure()
        try check(api.pointee.measure_surface(handle, &c, flags, &out))
        return out
    }

    public func setIntrinsicSizeInvalidatedHandler(_ handler: (@Sendable () -> Void)?) throws {
        let next = handler.map { Unmanaged.passRetained(WakeBox($0)) }
        let status = next == nil
            ? api.pointee.set_intrinsic_size_invalidated_callback(handle, nil, nil)
            : api.pointee.set_intrinsic_size_invalidated_callback(handle, { ctx in
                guard let ctx else { return }
                Unmanaged<WakeBox>.fromOpaque(ctx).takeUnretainedValue().handler()
            }, next?.toOpaque())
        try swapBox(&intrinsicSizeBox, next, status)
    }

    @discardableResult
    public func saveFrame0File(path: String, appBuildId: UInt64 = 0, envHash: UInt64 = 0) throws -> Bool {
        var path = path
        return try path.withUTF8 { p in
            try checkFound(api.pointee.save_frame0_file(handle, NvStrSlice(ptr: p.baseAddress, len: p.count), appBuildId, envHash))
        }
    }

    @discardableResult
    public func bootFrame0File(path: String, appBuildId: UInt64 = 0, envHash: UInt64 = 0) throws -> Bool {
        var path = path
        return try path.withUTF8 { p in
            try checkFound(api.pointee.boot_frame0_file(handle, NvStrSlice(ptr: p.baseAddress, len: p.count), appBuildId, envHash))
        }
    }

    @discardableResult
    public func bootFrame0Bytes(_ envelope: Data, appBuildId: UInt64 = 0, envHash: UInt64 = 0) throws -> Bool {
        try withBuffer(envelope) { try checkFound(api.pointee.boot_frame0_bytes(handle, $0, appBuildId, envHash)) }
    }

    public func setHostCallbacks(_ callbacks: NvHostCallbacks?) throws {
        if var cb = callbacks { try check(api.pointee.set_host_callbacks(handle, &cb)) }
        else { try check(api.pointee.set_host_callbacks(handle, nil)) }
    }

    public func completeHostRequest(requestId: UInt64, status: Int32, payload: Data = Data()) throws {
        try withBuffer(payload) { try check(api.pointee.complete_host_request(handle, requestId, status, $0)) }
    }

    public func pushHostEvent(serviceId: UInt32, eventId: UInt32, payload: Data = Data()) throws {
        try withBuffer(payload) { try check(api.pointee.push_host_event(handle, serviceId, eventId, $0)) }
    }

    public func publishHostChannel(channelId: UInt32, flags: UInt32 = 0, payload: Data = Data()) throws {
        try withBuffer(payload) { try check(api.pointee.publish_host_channel(handle, channelId, flags, $0)) }
    }

    @discardableResult
    public func registerHostOps(interfaceId: NvInterfaceId, schemaHash: UInt64, ops: UnsafeRawPointer, opsSize: Int) -> Int32 {
        api.pointee.register_host_ops(interfaceId, schemaHash, ops, opsSize)
    }

    @discardableResult
    public func unregisterHostOps(interfaceId: NvInterfaceId, schemaHash: UInt64, ops: UnsafeRawPointer) -> Bool {
        api.pointee.unregister_host_ops(interfaceId, schemaHash, ops) != 0
    }

    public func getHostOps(interfaceId: NvInterfaceId, schemaHash: UInt64, expectedSize: Int) -> UnsafeRawPointer? {
        api.pointee.get_host_ops(interfaceId, schemaHash, expectedSize)
    }

    public var directRegisterOpsFn: NvDirectRegisterOpsFn { api.pointee.register_host_ops }
    public var directUnregisterOpsFn: NvDirectUnregisterOpsFn { api.pointee.unregister_host_ops }
    public var directRegisterWireBridgeFn: NvDirectRegisterWireBridgeFn? { Self.linkedWireBridgeRegisterFn() }
    public var directEventSink: NvDirectEventSink { NvDirectEventSink(sink_ctx: nil, emit_fn: api.pointee.direct_event_emit) }

    public func directSurfaceToken() throws -> NvSurfaceToken {
        var token = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        try check(api.pointee.direct_surface_token(handle, &token))
        return token
    }

    private func withBuffer<R>(_ data: Data, _ body: (NvBufferSlice) throws -> R) rethrows -> R {
        try data.withUnsafeBytes { raw in
            let bytes = raw.bindMemory(to: UInt8.self)
            return try body(NvBufferSlice(ptr: bytes.baseAddress, len: bytes.count))
        }
    }

    private func checkFound(_ status: Int32) throws -> Bool {
        if status == Int32(NV_RUNTIME_NOT_FOUND.rawValue) { return false }
        try check(status)
        return true
    }
}
