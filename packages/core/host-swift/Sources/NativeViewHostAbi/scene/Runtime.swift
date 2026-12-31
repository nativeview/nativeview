import CNvAbi
import Foundation
import NativeViewHost

/// `nv_get_interface` of a surface with no app attached: every interface lookup misses.
public func nvNoAppInterface(_ id: UInt32) -> UnsafeRawPointer? { nil }

/// An in-process `NvRuntimeApi` serving registered `SceneSurface`s instead of `libnv_runtime`:
/// scene acquire / release, resource payloads and input dispatch reach the surface registered
/// under the session's surface id; every other entry is an inert success. Hosts pass `api` as the
/// runtime of a surface controller whose scene they write themselves.
public final class SceneRuntime: @unchecked Sendable {
    public static let shared = SceneRuntime()

    private let lock = NSLock()
    /// Auto-assigned ids start high so they never meet a caller-chosen id.
    private var nextSurfaceId: UInt32 = 0x0001_0000
    private var surfaces: [UInt32: (surface: SceneSurface, refs: Int)] = [:]

    /// Registers `surface` under `surfaceId` (or a fresh id) and returns the id. Each registration
    /// is undone by one `unregister` or by `destroy` of a session on that id.
    @discardableResult
    public func register(_ surface: SceneSurface, surfaceId: UInt32? = nil) -> UInt32 {
        lock.lock()
        defer { lock.unlock() }
        let id = surfaceId ?? {
            while surfaces[nextSurfaceId] != nil || nextSurfaceId == 0 { nextSurfaceId &+= 1 }
            defer { nextSurfaceId &+= 1 }
            return nextSurfaceId
        }()
        if let entry = surfaces[id], entry.surface === surface {
            surfaces[id] = (surface, entry.refs + 1)
        } else {
            surfaces[id] = (surface, 1)
        }
        return id
    }

    public func unregister(surfaceId: UInt32) {
        lock.lock()
        defer { lock.unlock() }
        guard let entry = surfaces[surfaceId] else { return }
        if entry.refs > 1 {
            surfaces[surfaceId] = (entry.surface, entry.refs - 1)
        } else {
            surfaces.removeValue(forKey: surfaceId)
        }
    }

    public func surface(forId surfaceId: UInt32) -> SceneSurface? {
        lock.lock()
        defer { lock.unlock() }
        return surfaces[surfaceId]?.surface
    }

    /// The runtime handle `api.create` returns for `surfaceId`.
    public static func handle(surfaceId: UInt32) -> UnsafeMutableRawPointer {
        UnsafeMutableRawPointer(bitPattern: max(1, Int(surfaceId)))!
    }

    private static func surface(_ handle: UnsafeMutableRawPointer?) -> SceneSurface? {
        guard let handle else { return nil }
        return shared.surface(forId: UInt32(truncatingIfNeeded: UInt(bitPattern: handle)))
    }

    /// Validates `batch` and hands it to its surface; returns `(changed, disposition)`.
    private static func dispatchEx(_ handle: UnsafeMutableRawPointer?, _ batch: NvEventBatch) -> (Bool, UInt32) {
        guard let surface = surface(handle), let events = try? EventBatchReader.validate(batch: batch) else {
            return (false, UInt32(NV_INPUT_DISPOSITION_PASS_THROUGH))
        }
        return surface.dispatchEx(events)
    }

    /// Validates `batch` and hands it to its surface; returns whether the scene changed.
    private static func dispatch(_ handle: UnsafeMutableRawPointer?, _ batch: NvEventBatch) -> Bool {
        dispatchEx(handle, batch).0
    }

    /// `resource_payload` for `surfaceId`, as a session calls it (`withOut: false` passes a null out slice).
    public static func resourcePayloadStatus(surfaceId: UInt32, id: UInt32, withOut: Bool = true) -> Int32 {
        var kind: UInt64 = 0
        var slice = NvBufferSlice(ptr: nil, len: 0)
        let handle = handle(surfaceId: surfaceId)
        return withOut
            ? api.pointee.resource_payload(handle, id, &kind, &slice)
            : api.pointee.resource_payload(handle, id, &kind, nil)
    }

    nonisolated(unsafe) public static let api: UnsafePointer<NvRuntimeApi> = {
        var a = NvRuntimeApi()
        a.abi_version = NV_RUNTIME_ABI_VERSION
        a.struct_size = UInt32(MemoryLayout<NvRuntimeApi>.size)
        a.schema_hash = NV_RUNTIME_SCHEMA_HASH
        a.create = { cfg in SceneRuntime.handle(surfaceId: cfg?.pointee.surface_id ?? 0) }
        a.destroy = { handle in
            if let handle { SceneRuntime.shared.unregister(surfaceId: UInt32(truncatingIfNeeded: UInt(bitPattern: handle))) }
        }
        a.set_wake_callback = { _, _, _ in 0 }
        a.set_viewport = { _, _, _, _ in 0 }
        a.attach_app_interface = { _, _ in 0 }
        a.submit_nv02 = { _, _ in 0 }
        a.tick = { _, _, ch in ch?.pointee = 1; return 0 }
        a.dispatch_events = { handle, batch, ch in
            ch?.pointee = SceneRuntime.dispatch(handle, batch) ? 1 : 0
            return 0
        }
        a.hit_test = { _, _, _, out in out?.pointee = 0; return 0 }
        a.scroll_by = { _, _, _, _, ox, oy in ox?.pointee = 0; oy?.pointee = 0; return 0 }
        a.scroll_to = { _, _, x, y, ox, oy in ox?.pointee = x; oy?.pointee = y; return 0 }
        a.scene_acquire = { handle, out in
            guard let surface = SceneRuntime.surface(handle) else { return Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
            guard let out else { return Int32(NV_RUNTIME_INVALID_ARG.rawValue) }
            out.pointee = surface.acquireScene()
            return 0
        }
        a.scene_release = { handle in
            guard let surface = SceneRuntime.surface(handle) else { return Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
            return surface.releaseScene()
        }
        a.get_metrics = { _, _ in 0 }
        a.pair_connect = { _, _, _ in 0 }
        a.pair_disconnect = { _ in 0 }
        a.pair_is_connected = { _ in 0 }
        a.set_props = { _, _, _, ch in ch?.pointee = 0; return 0 }
        a.drain_emitted_events = { _, out in out?.pointee = NvEventBatch(); return 0 }
        a.apply_hot_patch = { _, _, ch in ch?.pointee = 0; return 0 }
        a.snapshot_state = { _, _ in 0 }
        a.restore_state = { _, _ in 0 }
        a.set_paragraph_measurer = { _, _, _, _ in 0 }
        a.resource_payload = { handle, id, kind, out in
            guard handle != nil else { return Int32(NV_RUNTIME_INVALID_ARG.rawValue) }
            guard let surface = SceneRuntime.surface(handle) else { return Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
            guard let out else { return Int32(NV_RUNTIME_INVALID_ARG.rawValue) }
            switch surface.resource(id) {
            case .notBorrowed: return Int32(NV_RUNTIME_INVALID_ARG.rawValue)
            case .notFound: return Int32(NV_RUNTIME_NOT_FOUND.rawValue)
            case let .found(resKind, slice):
                kind?.pointee = resKind
                out.pointee = slice
                return 0
            }
        }
        a.load_app_module = { _, _, _ in 0 }
        a.save_state_file = { _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
        a.restore_state_file = { _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
        a.clear_state_file = { _, _ in 0 }
        a.last_error = { _, _ in 0 }
        a.measure_surface = { _, _, _, _ in 0 }
        a.set_intrinsic_size_invalidated_callback = { _, _, _ in 0 }
        a.save_frame0_file = { _, _, _, _ in 0 }
        a.boot_frame0_file = { _, _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
        a.boot_frame0_bytes = { _, _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
        a.set_host_callbacks = { _, _ in 0 }
        a.complete_host_request = { _, _, _, _ in 0 }
        a.push_host_event = { _, _, _, _ in 0 }
        a.publish_host_channel = { _, _, _, _ in 0 }
        a.register_host_ops = { _, _, _, _ in 0 }
        a.unregister_host_ops = { _, _, _ in 1 }
        a.get_host_ops = { _, _, _ in nil }
        a.direct_async_done = { _, _, _, _, _ in }
        a.direct_event_emit = { _, _, _, _, _, _, _ in 0 }
        a.direct_surface_token = { _, out in out?.pointee = NvSurfaceToken(surface_id: 1, reload_gen: 1); return 0 }
        a.hit_test_painted = { _, _, _, out in out?.pointee = 0; return 0 }
        a.module_load = { _ in UnsafeMutableRawPointer(bitPattern: 0x4101) }
        a.module_from_interface = { _ in UnsafeMutableRawPointer(bitPattern: 0x4101) }
        a.module_destroy = { _ in }
        a.attach_module = { _, _, _, _ in 0 }
        a.module_reload = { _, _, _, _ in 0 }
        a.load_app_module_symbol = { _, _, _, _ in 0 }
        a.focus_traverse = { _, _, _, _, outTarget, outFlags in
            outTarget?.pointee = 0
            outFlags?.pointee = 0
            return 0
        }
        a.dispatch_events_ex = { handle, batch, changed, disposition in
            let (didChange, disp) = SceneRuntime.dispatchEx(handle, batch)
            changed?.pointee = didChange ? 1 : 0
            disposition?.pointee = disp
            return 0
        }
        a.tick_ex = { _, _, _, outOutcome in
            outOutcome?.pointee = NvTickOutcome(changed: 0, demand: UInt32(NV_TICK_DEMAND_IDLE), next_tick_ms: 0, flags: 0)
            return 0
        }
        a.set_gesture_settings = { _, _ in 0 }
        a.set_compositor_anim_caps = { _, _ in 0 }
        a.set_reduced_motion = { _, _ in 0 }
        a.add_tick_hook = { _, _, _, outId in outId?.pointee = 1; return 0 }
        a.remove_tick_hook = { _, _ in 0 }
        a.set_leaf_measurer = { _, _, _, _ in 0 }
        a.invoke_host_service = { _, _, _, _, _, _, _, outLen, outReqId, _, _ in
            outLen?.pointee = 0
            outReqId?.pointee = 0
            return 0
        }
        a.cancel_host_request = { _, _, _ in 0 }
        a.frame0_key = { _, _ in 0 }
        a.set_host_event_callback = { _, _, _ in 0 }
        a.set_paragraph_placeholder_measurer = { _, _, _ in 0 }
        a.notify_memory_pressure = { _, _, outReport in
            outReport?.pointee = NvMemoryTrimReport()
            return 0
        }
        let ptr = UnsafeMutablePointer<NvRuntimeApi>.allocate(capacity: 1)
        ptr.initialize(to: a)
        return UnsafePointer(ptr)
    }()
}
