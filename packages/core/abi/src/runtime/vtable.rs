//! `NvRuntimeApi` vtable and `NvRuntimeGetInterfaceFn` entry-point signature, derived directly
//! via `#[derive(NvAbi)]` and `abi_callbacks!` (single source of truth for C/Dart/Java/TS
//! bindings, compile-time slot locks, and [`super::NV_RUNTIME_SCHEMA_HASH`]).

use core::ffi::c_void;

use nativeview_abi_macros::NvAbi;

use super::{
    NvFrame0Environment, NvFrame0Key, NvGestureSettings, NvModuleHandle,
    NvRuntimeConfig, NvRuntimeHandle, NvRuntimeHitTestParagraphFn,
    NvRuntimeIntrinsicSizeInvalidatedFn, NvRuntimeLayoutParagraphPlaceholdersFn,
    NvRuntimeMeasureLeafFn, NvRuntimeMeasureParagraphFn,
    NvRuntimeMetrics, NvRuntimeWakeFn, NvSceneView, NvSurfaceMeasure, NvTickHookVtable,
    NvTickOutcome,
};
use crate::event::NvEventBatch;
use crate::ffi::{NvBufferSlice, NvGetInterfaceFn, NvSizeConstraints};
use crate::host::{HostRequestId, HostServiceId, NvHostCallbacks, NvOwnedBuf};
use crate::id::{InterfaceId, NodeId};
use crate::memory_pressure::NvMemoryTrimReport;
use crate::sink::SurfaceToken as NvSurfaceToken;
use crate::value::{NvMapEntry, NvStrSlice};

/// Single exported C ABI vtable returned by `nv_runtime_get_interface(uint32_t abi_version)`.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(vtable, slots_offset = 16)]
pub struct NvRuntimeApi {
    /// Runtime C ABI version ([`super::NV_RUNTIME_ABI_VERSION`]).
    #[nativeview_abi(offset = 0)]
    pub abi_version: u32,
    /// Exact byte size of `NvRuntimeApi` for forward/backward compatibility checks.
    #[nativeview_abi(offset = 4)]
    pub struct_size: u32,
    /// Compile-time XXH64 fingerprint ([`super::NV_RUNTIME_SCHEMA_HASH`]).
    #[nativeview_abi(offset = 8)]
    pub schema_hash: u64,
    /// Creates a surface bound to the calling (owner) thread; NULL config = defaults.
    pub create: unsafe extern "C" fn(config: *const NvRuntimeConfig) -> NvRuntimeHandle,
    /// Owner thread; drains wake callbacks and readers, then frees.
    pub destroy: unsafe extern "C" fn(handle: NvRuntimeHandle),
    /// Installs (NULL clears) the wake callback.
    pub set_wake_callback: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        cb: Option<NvRuntimeWakeFn>,
        ctx: *mut c_void,
    ) -> i32,
    /// Owner thread; finite, > 0.
    pub set_viewport: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        width: f32,
        height: f32,
        scale_factor: f32,
    ) -> i32,
    /// Owner thread; installs a native paragraph measurer and optional per-run glyph hit-tester (NULL restores the built-in one) and relayouts; `ctx` must outlive it.
    pub set_paragraph_measurer: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        measure: Option<NvRuntimeMeasureParagraphFn>,
        hit_test: Option<NvRuntimeHitTestParagraphFn>,
        ctx: *mut c_void,
    ) -> i32,
    /// Owner thread; attaches (NULL detaches) an `nv_get_interface` app.
    pub attach_app_interface: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        get_iface: Option<NvGetInterfaceFn>,
    ) -> i32,
    /// Owner thread; loads an app cdylib from a private staged copy (a rebuilt file always runs new code) and attaches it; the old module unloads after its app is destroyed. Nonzero carry_state restores the running app's NV_IFACE_DEV state into the new app before it goes live. IO: cannot stage/open; NOT_FOUND: no nv_get_interface; UNSUPPORTED: no complete NV_IFACE_SURFACE (or wasm32). A failure leaves the running app or pairing untouched.
    pub load_app_module: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        utf8_path: NvStrSlice,
        carry_state: u32,
    ) -> i32,
    /// Owner thread; forwards embedding-host props (NV_IFACE_COMPONENT); UNSUPPORTED without it.
    pub set_props: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        entries: *const NvMapEntry,
        count: u32,
        out_changed: *mut u32,
    ) -> i32,
    /// Owner thread; drains app-emitted events, borrowed until the next owner-thread call.
    pub drain_emitted_events:
        unsafe extern "C" fn(handle: NvRuntimeHandle, out_events: *mut NvEventBatch) -> i32,
    /// Owner thread; app state snapshot (NV_IFACE_DEV), borrowed until the next owner-thread call.
    pub snapshot_state:
        unsafe extern "C" fn(handle: NvRuntimeHandle, out_state: *mut NvBufferSlice) -> i32,
    /// Owner thread; restores a snapshot and schedules a re-render.
    pub restore_state: unsafe extern "C" fn(handle: NvRuntimeHandle, state: NvBufferSlice) -> i32,
    /// Owner thread; writes the app's state snapshot as a crash-atomic checksummed StateFile (an older-schema file is rotated to `<file>.v<n>`, a corrupt one quarantined); NOT_FOUND when the app has no state.
    pub save_state_file: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        utf8_path: NvStrSlice,
        schema_version: u32,
    ) -> i32,
    /// Owner thread; restores a save_state_file file into the app; NOT_FOUND when missing, corrupt (quarantined to `<file>.corrupt`), or older-schema (rotated to `<file>.v<n>`); IO for a newer schema.
    pub restore_state_file: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        utf8_path: NvStrSlice,
        schema_version: u32,
    ) -> i32,
    /// Owner thread; deletes a state file (cold start); OK when already absent.
    pub clear_state_file:
        unsafe extern "C" fn(handle: NvRuntimeHandle, utf8_path: NvStrSlice) -> i32,
    /// Owner thread; validates and forwards one `NV_HOT_PATCH` hot patch (NV_IFACE_DEV).
    pub apply_hot_patch: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        patch: NvBufferSlice,
        out_changed: *mut u32,
    ) -> i32,
    /// Owner thread; applies an NV02 frame (no app attached).
    pub submit_nv02:
        unsafe extern "C" fn(handle: NvRuntimeHandle, frame: NvBufferSlice) -> i32,
    /// Owner thread; renders, lays out, publishes.
    pub tick:
        unsafe extern "C" fn(handle: NvRuntimeHandle, dt_s: f32, out_changed: *mut u32) -> i32,
    /// Owner thread.
    pub dispatch_events: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        batch: NvEventBatch,
        out_changed: *mut u32,
    ) -> i32,
    /// Owner thread; 0 = no hit.
    pub hit_test: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        x: f32,
        y: f32,
        out_node_id: *mut NodeId,
    ) -> i32,
    /// Owner thread.
    pub scroll_by: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        node_id: NodeId,
        dx: f32,
        dy: f32,
        out_x: *mut f32,
        out_y: *mut f32,
    ) -> i32,
    /// Owner thread; a native scroller has brought `node_id` to `(x, y)`. Writes where the runtime has it now, which is as far
    /// as its content goes.
    pub scroll_to: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        node_id: NodeId,
        x: f32,
        y: f32,
        out_x: *mut f32,
        out_y: *mut f32,
    ) -> i32,
    /// Any thread; BUSY while a write is in progress.
    pub scene_acquire:
        unsafe extern "C" fn(handle: NvRuntimeHandle, out_view: *mut NvSceneView) -> i32,
    /// Any thread.
    pub scene_release: unsafe extern "C" fn(handle: NvRuntimeHandle) -> i32,
    /// Any thread holding scene_acquire; canonical payload bytes + kind Key64 of a published ResourceId, borrowed until scene_release; NOT_FOUND when stale.
    pub resource_payload: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        resource_id: u32,
        out_kind: *mut u64,
        out_payload: *mut NvBufferSlice,
    ) -> i32,
    /// Any thread.
    pub get_metrics:
        unsafe extern "C" fn(handle: NvRuntimeHandle, out_metrics: *mut NvRuntimeMetrics) -> i32,
    /// Owner thread; replaces the local app or previous pairing (a rejected URI/token leaves it running).
    pub pair_connect: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        uri: NvStrSlice,
        token: NvStrSlice,
    ) -> i32,
    /// Owner thread.
    pub pair_disconnect: unsafe extern "C" fn(handle: NvRuntimeHandle) -> i32,
    /// Any thread.
    pub pair_is_connected: unsafe extern "C" fn(handle: NvRuntimeHandle) -> u32,
    /// Calling thread's last error (NUL-terminated); returns the full byte length.
    pub last_error: unsafe extern "C" fn(out_buf: *mut u8, cap: usize) -> usize,
    /// Owner thread; measures surface under constraints (`NV_MEASURE_FLAG_DRY_RUN` never mutates committed viewport/rects or publishes; `NV_MEASURE_FLAG_IDEAL` requests intrinsic unconstrained size).
    pub measure_surface: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        constraints: *const NvSizeConstraints,
        flags: u32,
        out_measure: *mut NvSurfaceMeasure,
    ) -> i32,
    /// Installs (NULL clears and drains) the intrinsic-size-invalidated callback; invoked outside internal locks on layout-affecting commits.
    pub set_intrinsic_size_invalidated_callback: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        cb: Option<NvRuntimeIntrinsicSizeInvalidatedFn>,
        ctx: *mut c_void,
    ) -> i32,
    /// Owner thread; writes the active scene as a crash-atomic checksummed Frame-0 NV02 file; NOT_FOUND when empty, UNSUPPORTED on wasm32.
    pub save_frame0_file: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        utf8_path: NvStrSlice,
        app_build_id: u64,
        env_hash: u64,
    ) -> i32,
    /// Owner thread; validates and boots a Frame-0 NV02 file into the replica scene; auto-removes corrupt/mismatched files and returns NOT_FOUND, UNSUPPORTED on wasm32.
    pub boot_frame0_file: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        utf8_path: NvStrSlice,
        app_build_id: u64,
        env_hash: u64,
    ) -> i32,
    /// Owner thread; validates and boots an in-memory Frame-0 NV02 envelope into the replica scene (works on wasm32).
    pub boot_frame0_bytes: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        envelope: NvBufferSlice,
        app_build_id: u64,
        env_hash: u64,
    ) -> i32,
    /// Owner thread; installs (NULL clears and drains) host capability callbacks for NV_IFACE_HOST = 5.
    pub set_host_callbacks: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        callbacks: *const NvHostCallbacks,
    ) -> i32,
    /// Any thread; completes an in-flight NV_HOST_PENDING request in the runtime host router and triggers wake (stale/unknown ids are dropped).
    pub complete_host_request: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        request_id: HostRequestId,
        status: i32,
        payload: NvBufferSlice,
    ) -> i32,
    /// Any thread; enqueues an unsolicited host push event for delivery on the next tick and triggers wake.
    pub push_host_event: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        service_id: HostServiceId,
        event_id: u32,
        payload: NvBufferSlice,
    ) -> i32,
    /// Any thread; enqueues an inbound host channel message for delivery on the next tick and triggers wake.
    pub publish_host_channel: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        channel_id: u32,
        flags: u32,
        payload: NvBufferSlice,
    ) -> i32,
    /// Any thread; registers a `NvMod<Name>HostOps` table in the non-reloaded global registry.
    pub register_host_ops: unsafe extern "C" fn(
        interface_id: InterfaceId,
        schema_hash: u64,
        ops: *const c_void,
        ops_size: usize,
    ) -> i32,
    /// Any thread; unregisters a `NvMod<Name>HostOps` table and drains active foreign leases (`1` = removed, `0` = not found).
    pub unregister_host_ops: unsafe extern "C" fn(
        interface_id: InterfaceId,
        schema_hash: u64,
        ops: *const c_void,
    ) -> u32,
    /// Any thread; looks up a registered `NvMod<Name>HostOps` pointer matching `(interface_id, schema_hash)` and `ops_size >= expected_size` (`NULL` if missing).
    pub get_host_ops: unsafe extern "C" fn(
        interface_id: InterfaceId,
        schema_hash: u64,
        expected_size: usize,
    ) -> *const c_void,
    /// Any thread; completes an in-flight direct-FFI async request in the non-reloaded `DirectAsyncSlab` (`user_ctx` is ignored; stale/late completions are no-ops).
    pub direct_async_done: unsafe extern "C" fn(
        user_ctx: *mut c_void,
        request_id: u64,
        status: i32,
        ptr: *const u8,
        len: usize,
    ),
    /// Any thread; emits a direct-FFI host push event into the non-reloaded `DirectEventHub`.
    pub direct_event_emit: unsafe extern "C" fn(
        sink_ctx: *mut c_void,
        target: NvSurfaceToken,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        ptr: *const u8,
        len: usize,
    ) -> i32,
    /// Any thread; writes the active attached app's `(surface_id, reload_gen)` token (`SurfaceToken::NULL` when detached) into `out_token`.
    pub direct_surface_token: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        out_token: *mut NvSurfaceToken,
    ) -> i32,
    /// Owner thread; writes the deepest painted node at viewport `(x, y)` (no listener filter;
    /// `NodeId::NULL`: none) into `out_node_id`: the press hit every host feeds the top-layer press
    /// policy and press focus (`nativeview_layout::top_layer_press`). `hit_test` stays the event target.
    pub hit_test_painted: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        x: f32,
        y: f32,
        out_node_id: *mut NodeId,
    ) -> i32,
    /// Any thread; stages and `dlopen`s an app `cdylib` once into a shared ref-counted module
    /// handle (`NULL` on error; inspect `last_error`).
    pub module_load: unsafe extern "C" fn(utf8_path: NvStrSlice) -> NvModuleHandle,
    /// Any thread; wraps a statically linked `nv_get_interface` entry point as a shared module
    /// handle (`NULL` on error or when `get_iface` is `NULL`).
    pub module_from_interface:
        unsafe extern "C" fn(get_iface: Option<NvGetInterfaceFn>) -> NvModuleHandle,
    /// Releases a module handle created by `module_load` or `module_from_interface` (attached
    /// surfaces retain their own `Arc<StagedDylib>` until detached or destroyed).
    pub module_destroy: unsafe extern "C" fn(module: NvModuleHandle),
    /// Owner thread; attaches a surface to a shared `module` (sharing the single loaded `cdylib`),
    /// forwarding optional logical `surface_key` and binary `props_bytes` via `NV_IFACE_COMPONENT`.
    pub attach_module: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        module: NvModuleHandle,
        surface_key: NvStrSlice,
        props_bytes: NvBufferSlice,
    ) -> i32,
    /// Owner thread; atomically reloads `module` across every live attached surface: stages and
    /// `dlopen`s Gen N+1 once, snapshots/restores state when `carry_state != 0` (attaching optional
    /// encoded `PlaceRemap` bytes in `place_remap` so line-shifted reactive signals hydrate),
    /// recreates every attached surface with incremented `reload_gen`, deactivates Gen N direct
    /// bindings, and drops Gen N. Any failure before commit leaves every Gen N surface untouched.
    pub module_reload: unsafe extern "C" fn(
        module: NvModuleHandle,
        new_utf8_path: NvStrSlice,
        carry_state: u32,
        place_remap: NvBufferSlice,
    ) -> i32,
    /// Owner thread; validates `symbol_name` (`""` -> `nv_get_interface`, otherwise
    /// `nv_get_interface` or `nv_get_interface_[A-Za-z0-9_]+`), loads it from staged `utf8_path`
    /// (or from the current process image when `utf8_path` is empty), optionally carries state,
    /// and attaches atomically. Any failure leaves the running app or pairing untouched.
    pub load_app_module_symbol: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        utf8_path: NvStrSlice,
        symbol_name: NvStrSlice,
        carry_state: u32,
    ) -> i32,
    /// Owner thread; computes the next focus target in `direction` (`NV_FOCUS_DIR_*`) from
    /// `current_focused` (`NodeId::NULL` when unfocused) under the surface's installed
    /// `FocusTraversalPolicy`, honoring `flags` (`NV_FOCUS_TRAVERSE_*`) and writing the resolved
    /// target (`NodeId::NULL` when none) and output flags (`NV_FOCUS_TRAVERSE_OUT_*`) to
    /// `out_target` and `out_flags`.
    pub focus_traverse: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        current_focused: NodeId,
        direction: u8,
        flags: u32,
        out_target: *mut NodeId,
        out_flags: *mut u32,
    ) -> i32,
    /// Owner thread; dispatches `batch` through the surface's `InputInterceptor`s, attached app,
    /// static #0 `CloseRequestAction`, and dynamic `DefaultAction`s, writing whether app state
    /// changed (`0`/`1`) into `out_changed` (nullable) and the aggregate `NV_INPUT_DISPOSITION_*`
    /// value (`& NV_INPUT_DISPOSITION_MASK`) plus the raw-pointer `NV_POINTER_OUTCOME_*` bits
    /// into `out_disposition` (nullable). `RAW_POINTER` samples are hit-tested, tracked and
    /// resolved into targeted events by the core first.
    pub dispatch_events_ex: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        batch: NvEventBatch,
        out_changed: *mut u32,
        out_disposition: *mut u32,
    ) -> i32,
    /// Owner thread; renders, lays out, ticks hooks and scroll physics, and publishes, writing
    /// whether a new scene frame was published and the aggregate `NV_TICK_DEMAND_*` pacing hint
    /// into `out_outcome` (nullable). Does not synchronously trigger the wake callback for
    /// `NEXT_FRAME` or `AFTER_MS`; callers pace the next tick from `out_outcome`.
    pub tick_ex: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        dt_s: f32,
        now_ms: u64,
        out_outcome: *mut NvTickOutcome,
    ) -> i32,
    /// Any thread (caller must not race `destroy` of the same handle); broadcasts OS memory
    /// pressure (`NV_MEMORY_PRESSURE_*`: 1=Moderate, 2=Background, 3=Critical) to this surface's
    /// `MemoryPressureHub` and optionally writes aggregate trim telemetry into `out_report`
    /// (nullable; must be properly aligned when non-null).
    pub notify_memory_pressure: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        level: u8,
        out_report: *mut NvMemoryTrimReport,
    ) -> i32,
    /// Owner thread; installs the OS gesture settings (`0` fields keep the `GESTURE_POLICY`
    /// defaults; NULL restores every default). Call once and again whenever the OS value changes.
    pub set_gesture_settings: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        settings: *const NvGestureSettings,
    ) -> i32,
    /// Owner thread; forwards OS `prefers-reduced-motion` (`0` = full motion, non-zero = reduce)
    /// into scroll physics, `@media (prefers-reduced-motion)` `MediaEnv`, and every registered
    /// `FrameTickHook` (including C-ABI hooks).
    pub set_reduced_motion: unsafe extern "C" fn(handle: NvRuntimeHandle, reduced: u32) -> i32,
    /// Owner thread; registers a module-free C-ABI `FrameTickHook` vtable + opaque `ctx` on this
    /// surface (calling `hook.destroy(ctx)` automatically on `remove_tick_hook` or `destroy`),
    /// writing its stable `TickHookId` into `out_hook_id` (nullable).
    pub add_tick_hook: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        hook: *const NvTickHookVtable,
        ctx: *mut c_void,
        out_hook_id: *mut u64,
    ) -> i32,
    /// Owner thread; removes a previously registered C-ABI tick hook by `hook_id` (calling its
    /// `destroy` callback); `NOT_FOUND` when unknown.
    pub remove_tick_hook: unsafe extern "C" fn(handle: NvRuntimeHandle, hook_id: u64) -> i32,
    /// Owner thread; installs (NULL clears) a host-provided intrinsic leaf-measurement callback
    /// for nodes carrying the table identified by `table_key` (`Key64`), binding automatically to
    /// both static and dynamically decoded table slots and scheduling relayout; `ctx` must outlive
    /// the registration (clear with NULL before destroying `ctx`).
    pub set_leaf_measurer: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        table_key: u64,
        measure: Option<NvRuntimeMeasureLeafFn>,
        ctx: *mut c_void,
    ) -> i32,
    /// Owner thread; advertises the host's [`super::NvCompositorAnimCaps`] bitmask (default `0`,
    /// keeping CPU publish overrides unchanged until a host opts in) to every registered
    /// `FrameTickHook`.
    pub set_compositor_anim_caps: unsafe extern "C" fn(handle: NvRuntimeHandle, caps: u32) -> i32,
    /// Any thread; invokes a host/runtime service `(service_id, method_id, request)` from the host
    /// side through `RuntimeHostRouter` (falling back to registered `DirectHostRegistry` wire
    /// bridges when no router backend handles `service_id`). Returns an `NvHostStatus` code:
    /// `NV_HOST_OK` (synchronous reply in `out_buf`/`*out_len`), `NV_HOST_BUFFER_TOO_SMALL`
    /// (required bytes in `*out_len`), `NV_HOST_PENDING` (`*out_request_id` set and `on_complete`
    /// fires at most once on completion or cancellation), or a negative `NvHostStatus`. `owner_tag`
    /// isolates caller generations for cancellation.
    pub invoke_host_service: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        owner_tag: u64,
        service_id: HostServiceId,
        method_id: u32,
        request: NvBufferSlice,
        out_buf: *mut u8,
        out_cap: usize,
        out_len: *mut usize,
        out_request_id: *mut HostRequestId,
        on_complete: Option<NvHostInvokeCompleteFn>,
        complete_ctx: *mut c_void,
    ) -> i32,
    /// Any thread; cancels an in-flight host-side request (`request_id != 0`, matching `owner_tag`
    /// strictly) or every in-flight host-side request belonging to `owner_tag`
    /// (`request_id == 0`, `owner_tag != 0`), firing each cancelled slot's `on_complete` with
    /// `NV_HOST_CANCELLED` outside internal locks. Returns the number of cancelled requests.
    pub cancel_host_request: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        owner_tag: u64,
        request_id: HostRequestId,
    ) -> u32,
    /// Any thread; installs (NULL clears and drains cross-thread calls) a host-side event observer
    /// callback receiving push events from `push_host_event` and `DirectEventHub`.
    pub set_host_event_callback: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        cb: Option<NvHostEventCallbackFn>,
        ctx: *mut c_void,
    ) -> i32,
    /// Any thread, no surface needed; writes the cache key of a first frame rendered in `env`.
    /// `NOT_FOUND` when `binary_path` cannot be read: use no cache then.
    pub frame0_key: unsafe extern "C" fn(
        env: *const NvFrame0Environment,
        out_key: *mut NvFrame0Key,
    ) -> i32,
    /// Owner thread; installs (NULL clears) an optional native inline placeholder layout callback
    /// used alongside `set_paragraph_measurer` so embedded widget boxes match the host text
    /// engine's native U+FFFC placeholder boxes; `ctx` must outlive it.
    pub set_paragraph_placeholder_measurer: unsafe extern "C" fn(
        handle: NvRuntimeHandle,
        layout_placeholders: Option<NvRuntimeLayoutParagraphPlaceholdersFn>,
        ctx: *mut c_void,
    ) -> i32,
}

impl NvRuntimeApi {
    /// Minimum `struct_size` required for a host vtable to expose `add_tick_hook` safely.
    pub const MIN_ADD_TICK_HOOK_SIZE: usize =
        core::mem::offset_of!(Self, add_tick_hook) + core::mem::size_of::<usize>();
}

nativeview_abi_macros::abi_callbacks! {
    pub(super) const RUNTIME_HOST_CALLBACKS;

    /// Asynchronous completion callback for host-side `invoke_host_service` calls; may fire on
    /// any thread (including inline before `invoke_host_service` returns) at most once.
    /// When `payload.release` is non-null, ownership of the buffer transfers to the callback,
    /// which MUST invoke `payload.release(payload.release_ctx)` once done reading (synchronously
    /// or from another thread / GC finalizer). When `payload.release` is null, `payload` is
    /// borrowed only for the duration of this callback.
    pub type NvHostInvokeCompleteFn = unsafe extern "C" fn(
        ctx: *mut c_void,
        request_id: HostRequestId,
        status: i32,
        payload: NvOwnedBuf,
    );

    /// Host-side event observer callback installed via `set_host_event_callback`; may fire on
    /// any thread for `push_host_event` and `DirectEventHub` events.
    /// Ownership follows the same `NvOwnedBuf` contract: release once if `payload.release != NULL`,
    /// otherwise borrowed for the duration of this callback.
    pub type NvHostEventCallbackFn = unsafe extern "C" fn(
        ctx: *mut c_void,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: NvOwnedBuf,
    );
}

nativeview_abi_macros::abi_callbacks! {
    pub(super) const RUNTIME_ENTRY_CALLBACKS;

    /// Entry-point signature exported by `libnv_runtime` (`nv_runtime_get_interface`).
    pub type NvRuntimeGetInterfaceFn = unsafe extern "C" fn(abi_version: u32) -> *const NvRuntimeApi;
}
