import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi

extension NvRuntimeSession {
    // MARK: Surface sizing, Frame-0 boot & host services (ABI v6)

    /// Measures the surface under `constraints` and `NV_MEASURE_FLAG_*` bits without mutating
    /// committed viewport, rects, or published scene state.
    public func measureSurface(
        constraints: NvSizeConstraints,
        flags: UInt32 = NV_MEASURE_FLAG_DRY_RUN
    ) throws -> NvSurfaceMeasure {
        var c = constraints
        var out = NvSurfaceMeasure()
        try check(api.pointee.measure_surface(handle, &c, flags, &out))
        return out
    }

    /// Registers a handler invoked outside internal locks when layout-affecting dirties
    /// invalidate cached intrinsic surface dimensions (`nil` unregisters and drains in-flight calls).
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

    /// Atomically persists the active scene as a Frame-0 `frame0.nv02` file on disk.
    /// Returns `false` when the surface has no committed frame or live nodes (`NV_RUNTIME_NOT_FOUND`).
    @discardableResult
    public func saveFrame0File(path: String, appBuildId: UInt64 = 0, envHash: UInt64 = 0) throws -> Bool {
        var path = path
        return try path.withUTF8 { p in
            try checkFound(api.pointee.save_frame0_file(handle, NvStrSlice(ptr: p.baseAddress, len: p.count), appBuildId, envHash))
        }
    }

    /// Validates and boots a persisted `frame0.nv02` file immediately.
    /// Returns `false` on cold-start miss, corrupt file, or metadata mismatch (`NV_RUNTIME_NOT_FOUND`).
    @discardableResult
    public func bootFrame0File(path: String, appBuildId: UInt64 = 0, envHash: UInt64 = 0) throws -> Bool {
        var path = path
        return try path.withUTF8 { p in
            try checkFound(api.pointee.boot_frame0_file(handle, NvStrSlice(ptr: p.baseAddress, len: p.count), appBuildId, envHash))
        }
    }

    /// Validates and boots an in-memory `frame0.nv02` envelope buffer (`NSData` / bundled asset).
    /// Returns `false` on corrupt envelope or metadata mismatch (`NV_RUNTIME_NOT_FOUND`).
    @discardableResult
    public func bootFrame0Bytes(_ envelope: Data, appBuildId: UInt64 = 0, envHash: UInt64 = 0) throws -> Bool {
        try envelope.withUnsafeBytes { raw in
            let bytes = raw.bindMemory(to: UInt8.self)
            return try checkFound(api.pointee.boot_frame0_bytes(handle, NvBufferSlice(ptr: bytes.baseAddress, len: bytes.count), appBuildId, envHash))
        }
    }

    /// Installs or clears (`nil`) the host's `NV_IFACE_HOST = 5` callback table.
    public func setHostCallbacks(_ callbacks: NvHostCallbacks?) throws {
        if var cb = callbacks {
            try check(api.pointee.set_host_callbacks(handle, &cb))
        } else {
            try check(api.pointee.set_host_callbacks(handle, nil))
        }
    }

    /// Completes an asynchronous `Pending` host request from ANY thread and wakes the runtime.
    public func completeHostRequest(requestId: UInt64, status: Int32, payload: Data = Data()) throws {
        try payload.withUnsafeBytes { raw in
            let bytes = raw.bindMemory(to: UInt8.self)
            try check(api.pointee.complete_host_request(handle, requestId, status, NvBufferSlice(ptr: bytes.baseAddress, len: bytes.count)))
        }
    }

    /// Enqueues an unsolicited host push event from ANY thread and wakes the runtime.
    public func pushHostEvent(serviceId: UInt32, eventId: UInt32, payload: Data = Data()) throws {
        try payload.withUnsafeBytes { raw in
            let bytes = raw.bindMemory(to: UInt8.self)
            try check(api.pointee.push_host_event(handle, serviceId, eventId, NvBufferSlice(ptr: bytes.baseAddress, len: bytes.count)))
        }
    }

    /// Enqueues an inbound host channel message from ANY thread and wakes the runtime.
    public func publishHostChannel(channelId: UInt32, flags: UInt32 = 0, payload: Data = Data()) throws {
        try payload.withUnsafeBytes { raw in
            let bytes = raw.bindMemory(to: UInt8.self)
            try check(api.pointee.publish_host_channel(handle, channelId, flags, NvBufferSlice(ptr: bytes.baseAddress, len: bytes.count)))
        }
    }

    // MARK: Direct-First Hybrid FFI (ABI v8)

    /// Registers a `NvMod<Name>HostOps` table in the non-reloaded global direct host registry.
    @discardableResult
    public func registerHostOps(
        interfaceId: NvInterfaceId,
        schemaHash: UInt64,
        ops: UnsafeRawPointer,
        opsSize: Int
    ) -> Int32 {
        api.pointee.register_host_ops(interfaceId, schemaHash, ops, opsSize)
    }

    /// Unregisters a previously registered `NvMod<Name>HostOps` table (drains active leases).
    @discardableResult
    public func unregisterHostOps(
        interfaceId: NvInterfaceId,
        schemaHash: UInt64,
        ops: UnsafeRawPointer
    ) -> Bool {
        api.pointee.unregister_host_ops(interfaceId, schemaHash, ops) != 0
    }

    /// Looks up a registered `NvMod<Name>HostOps` table pointer (`nil` when absent).
    public func getHostOps(
        interfaceId: NvInterfaceId,
        schemaHash: UInt64,
        expectedSize: Int
    ) -> UnsafeRawPointer? {
        api.pointee.get_host_ops(interfaceId, schemaHash, expectedSize)
    }

    /// Function pointer registering `NvMod<Name>HostOps` tables in `libnv_runtime` v8.
    public var directRegisterOpsFn: NvDirectRegisterOpsFn {
        api.pointee.register_host_ops
    }

    /// Function pointer unregistering `NvMod<Name>HostOps` tables in `libnv_runtime` v8.
    public var directUnregisterOpsFn: NvDirectUnregisterOpsFn {
        api.pointee.unregister_host_ops
    }

    /// Optional `nv_runtime_register_wire_bridge` pointer when `libnv_runtime` is linked globally.
    public var directRegisterWireBridgeFn: NvDirectRegisterWireBridgeFn? {
        Self.linkedWireBridgeRegisterFn()
    }

    /// Non-reloaded direct-FFI push-event sink backed by `api.pointee.direct_event_emit`.
    public var directEventSink: NvDirectEventSink {
        NvDirectEventSink(sink_ctx: nil, emit_fn: api.pointee.direct_event_emit)
    }

    /// Active attached app's `(surface_id, reload_gen)` token (`{0, 0}` when detached).
    public func directSurfaceToken() throws -> NvSurfaceToken {
        var token = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        try check(api.pointee.direct_surface_token(handle, &token))
        return token
    }

    private func checkFound(_ status: Int32) throws -> Bool {
        if status == Int32(NV_RUNTIME_NOT_FOUND.rawValue) { return false }
        try check(status)
        return true
    }
}
