import CNvAbi
import Foundation
import NativeViewHost

/// Minimal recording `NvRuntimeApi` double for `NativeViewStandardSwiftTests` (direct-FFI registration
/// lifecycle and session teardown checks).
final class PackMockRuntime: @unchecked Sendable {
    static let shared = PackMockRuntime()
    static let handle = UnsafeMutableRawPointer(bitPattern: 0x1000)!
    static let moduleHandle = UnsafeMutableRawPointer(bitPattern: 0x2000)!

    var registeredInterfaces: [UInt32] = []
    var unregisteredInterfaces: [UInt32] = []

    func reset() {
        registeredInterfaces.removeAll()
        unregisteredInterfaces.removeAll()
    }

    static let api: UnsafePointer<NvRuntimeApi> = {
        var a = NvRuntimeApi()
        a.abi_version = NV_RUNTIME_ABI_VERSION
        a.struct_size = UInt32(MemoryLayout<NvRuntimeApi>.size)
        a.schema_hash = NV_RUNTIME_SCHEMA_HASH
        a.create = { _ in PackMockRuntime.handle }
        a.destroy = { _ in }
        a.set_wake_callback = { _, _, _ in 0 }
        a.set_viewport = { _, _, _, _ in 0 }
        a.attach_app_interface = { _, _ in 0 }
        a.submit_nv02 = { _, _ in 0 }
        a.tick = { _, _, changed in changed?.pointee = 0; return 0 }
        a.dispatch_events = { _, _, changed in changed?.pointee = 0; return 0 }
        a.hit_test = { _, _, _, out in out?.pointee = 0; return 0 }
        a.scroll_by = { _, _, _, _, ox, oy in ox?.pointee = 0; oy?.pointee = 0; return 0 }
        a.scroll_to = { _, _, x, y, ox, oy in ox?.pointee = x; oy?.pointee = y; return 0 }
        a.scene_acquire = { _, _ in 0 }
        a.scene_release = { _ in 0 }
        a.get_metrics = { _, _ in 0 }
        a.pair_connect = { _, _, _ in 0 }
        a.pair_disconnect = { _ in 0 }
        a.pair_is_connected = { _ in 0 }
        a.set_props = { _, _, _, changed in changed?.pointee = 0; return 0 }
        a.drain_emitted_events = { _, _ in 0 }
        a.apply_hot_patch = { _, _, changed in changed?.pointee = 0; return 0 }
        a.snapshot_state = { _, _ in 0 }
        a.restore_state = { _, _ in 0 }
        a.set_paragraph_measurer = { _, _, _, _ in 0 }
        a.resource_payload = { _, _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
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
        a.register_host_ops = { ifaceId, _, _, _ in
            PackMockRuntime.shared.registeredInterfaces.append(ifaceId)
            return Int32(NV_MOD_OK.rawValue)
        }
        a.unregister_host_ops = { ifaceId, _, _ in
            PackMockRuntime.shared.unregisteredInterfaces.append(ifaceId)
            return 1
        }
        a.get_host_ops = { _, _, _ in nil }
        a.direct_async_done = { _, _, _, _, _ in }
        a.direct_event_emit = { _, _, _, _, _, _, _ in Int32(NV_MOD_OK.rawValue) }
        a.direct_surface_token = { _, outToken in
            guard let outToken else { return Int32(NV_RUNTIME_INVALID_ARG.rawValue) }
            outToken.pointee = NvSurfaceToken(surface_id: 1, reload_gen: 1)
            return Int32(NV_RUNTIME_OK.rawValue)
        }
        a.hit_test_painted = { _, _, _, out in out?.pointee = 0; return 0 }
        a.module_load = { _ in PackMockRuntime.moduleHandle }
        a.module_from_interface = { _ in PackMockRuntime.moduleHandle }
        a.module_destroy = { _ in }
        a.attach_module = { _, _, _, _ in 0 }
        a.module_reload = { _, _, _, _ in 0 }
        a.load_app_module_symbol = { _, _, _, _ in 0 }
        a.focus_traverse = { _, _, _, _, outTarget, outFlags in
            outTarget?.pointee = 0
            outFlags?.pointee = 0
            return 0
        }
        a.dispatch_events_ex = { _, _, changed, disposition in
            changed?.pointee = 0
            disposition?.pointee = UInt32(NV_INPUT_DISPOSITION_PASS_THROUGH)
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
        a.notify_memory_pressure = { _, _, outReport in
            outReport?.pointee = NvMemoryTrimReport()
            return 0
        }
        a.invoke_host_service = { _, _, _, _, _, _, _, outLen, _, _, _ in
            outLen?.pointee = 0
            return Int32(NV_RUNTIME_NOT_FOUND.rawValue)
        }
        a.cancel_host_request = { _, _, _ in 0 }
        a.frame0_key = { _, _ in 0 }
        a.set_host_event_callback = { _, _, _ in 0 }
        let p = UnsafeMutablePointer<NvRuntimeApi>.allocate(capacity: 1)
        p.initialize(to: a)
        return UnsafePointer(p)
    }()
}
