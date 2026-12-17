//! Guest-side [`WasmGuestApp`] lifecycle wrapper, owned [`GuestTickHook`] container, and
//! `NV_IFACE_HOST` / `NV_IFACE_DIRECT_HOST` trampolines backing `export_nv_wasm_app!`.

use core::ffi::c_void;
use core::mem::size_of;
use core::ptr::NonNull;
use std::sync::Arc;

use nativeview_abi::{
    clear_runtime_dpr, clear_runtime_platform_kind_raw, clear_runtime_platform_os_raw,
    encode_pointer_captures, encode_publish_overrides, next_registered_guest_timer_delay_ms,
    poll_registered_guest_timers, set_runtime_color_scheme, set_runtime_dpr,
    set_runtime_platform_kind_raw, set_runtime_platform_os_raw, BinValueView, ColorScheme,
    DirectHostRegistry, DispatchResult, EventBatchBuf, FrameId, GuestTickDemand, GuestTickResult,
    HostServiceId, InterfaceId, NodeId, NvBufferSlice, NvDirectHostEnv, NvHostCallbacks,
    NvHostEventBatchRef, NvPointerCaptureRequest, NvPropsRef, NvPublishOverride,
    NvTickHookRegistrar, NvValueTag, NvValueTree, SurfaceId, SurfaceToken, TimestampMs,
    ValidatedEvents, WasmHostTransport, MAX_HOST_RPC_PAYLOAD_BYTES, NV_DIRECT_ABI_VERSION,
    NV_GUEST_DIRECT_MSG_COMPLETION, NV_GUEST_DIRECT_MSG_EVENT, NV_GUEST_DIRECT_MSG_HOST_BATCH,
    NV_GUEST_PROPS_BIN_MAP, NV_GUEST_PROPS_COLOR_SCHEME, NV_GUEST_PROPS_RESTORE_STATE,
    NV_GUEST_TICK_PHASE_FRAME, NV_GUEST_TICK_PHASE_POLL_ASYNC,
};

use super::hooks::{registrar_add_guest_hook, GuestTickHook};

use crate::app::tick_hooks::TickHookRegistrar;
use crate::ext::frame::{FrameClock, TickDemand};
use crate::tracker::MAX_ACTIVE_POINTERS;
use crate::{AppWake, NvApp};

impl From<TickDemand> for GuestTickDemand {
    #[inline]
    fn from(d: TickDemand) -> Self {
        match d.normalize() {
            TickDemand::Idle => Self::Idle,
            TickDemand::NextFrame => Self::NextFrame,
            TickDemand::AfterMs(ms) => Self::AfterMs(ms),
        }
    }
}

impl From<GuestTickDemand> for TickDemand {
    #[inline]
    fn from(d: GuestTickDemand) -> Self {
        match d.normalize() {
            GuestTickDemand::Idle => Self::Idle,
            GuestTickDemand::NextFrame => Self::NextFrame,
            GuestTickDemand::AfterMs(ms) => Self::AfterMs(ms),
        }
    }
}

unsafe extern "C" fn wasm_host_invoke_trampoline(
    host_ctx: *mut c_void,
    service_id: u32,
    method_id: u32,
    request_id: u64,
    request: NvBufferSlice,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if host_ctx.is_null() {
        return nativeview_abi::NvHostStatus::InternalError.as_i32();
    }
    // SAFETY: `host_ctx` points to the pinned `WasmHostTransport` kept alive past `bind_host(None)`.
    let transport = unsafe { &*host_ctx.cast::<WasmHostTransport>() };
    // SAFETY: Caller guarantees `request` is readable for this call.
    let req = unsafe { request.as_slice() };
    // SAFETY: Forwarded caller contract for `(out_buf, out_cap, out_len)`.
    unsafe {
        transport.invoke_host_service(
            service_id, method_id, request_id, req, out_buf, out_cap, out_len,
        )
    }
}

unsafe extern "C" fn wasm_direct_get_host_ops(
    _env_ctx: *mut c_void,
    interface_id: InterfaceId,
    schema_hash: u64,
    expected_size: usize,
) -> *const c_void {
    DirectHostRegistry::global().get_raw(interface_id, schema_hash, expected_size)
}

unsafe extern "C" fn wasm_direct_alloc_async(
    env_ctx: *mut c_void,
    _surface: SurfaceToken,
    local_req_id: u64,
    _cancel_fn: Option<nativeview_abi::NvDirectCancelFn>,
    _cancel_ctx: *mut c_void,
) -> u64 {
    if local_req_id != 0 {
        return local_req_id;
    }
    if env_ctx.is_null() {
        return 0;
    }
    // SAFETY: `env_ctx` points to the pinned `WasmHostTransport` kept alive past `bind_direct_host(None)`.
    let transport = unsafe { &*env_ctx.cast::<WasmHostTransport>() };
    transport.allocate_req_id()
}

unsafe extern "C" fn wasm_direct_cancel_async(env_ctx: *mut c_void, request_id: u64) -> i32 {
    if env_ctx.is_null() {
        return nativeview_abi::NvModStatus::InvalidArg.as_i32();
    }
    // SAFETY: `env_ctx` points to the pinned `WasmHostTransport`.
    let transport = unsafe { &*env_ctx.cast::<WasmHostTransport>() };
    nativeview_abi::codec::ByteTransport::cancel_async(transport, request_id);
    nativeview_abi::NvModStatus::Ok.as_i32()
}

unsafe extern "C" fn wasm_direct_wake(env_ctx: *mut c_void) {
    if env_ctx.is_null() {
        return;
    }
    // SAFETY: `env_ctx` points to the pinned `WasmHostTransport` kept alive past hook & env teardown.
    let transport = unsafe { &*env_ctx.cast::<WasmHostTransport>() };
    transport.wake();
}

/// Heap-pinned [`WasmHostTransport`] stored behind a raw [`NonNull`] pointer so moving
/// [`WasmGuestApp`] never invalidates `host_ctx` / `env_ctx` pointers under Stacked Borrows.
struct PinnedTransport(NonNull<WasmHostTransport>);

impl PinnedTransport {
    fn new(transport: WasmHostTransport) -> Self {
        let raw = Box::into_raw(Box::new(transport));
        // SAFETY: `Box::into_raw` is always non-null.
        Self(unsafe { NonNull::new_unchecked(raw) })
    }

    #[inline]
    fn as_ctx_ptr(&self) -> *mut c_void {
        self.0.as_ptr().cast::<c_void>()
    }

    #[inline]
    fn as_ref(&self) -> &WasmHostTransport {
        // SAFETY: Pointee stays exclusively allocated and immutable until `Drop`.
        unsafe { self.0.as_ref() }
    }
}

impl Drop for PinnedTransport {
    fn drop(&mut self) {
        // SAFETY: Pointer was allocated via `Box::into_raw` and `PinnedTransport` is the last
        // field of `WasmGuestApp`, dropping strictly after `hooks`, `wake`, and `app`.
        unsafe { drop(Box::from_raw(self.0.as_ptr())) };
    }
}

/// Guest-side wrapper adapting any [`NvApp`] to the `nv_guest` v1 linear-memory ABI.
#[doc(hidden)]
pub struct WasmGuestApp<A: NvApp> {
    // Drop order: `hooks` -> `wake` -> `app` -> `ctx_transport`.
    hooks: Vec<GuestTickHook>,
    wake: AppWake,
    clock: FrameClock,
    last_hooks_tick_ms: Option<TimestampMs>,
    capture_buf: Vec<u8>,
    override_buf: Vec<u8>,
    override_scratch: Vec<NvPublishOverride>,
    settled_scratch: Vec<(NodeId, u32)>,
    resource_scratch: Vec<nativeview_abi::ResourceOverrideRecord>,
    resource_words: Vec<u32>,
    event_scratch: EventBatchBuf,
    emitted_buf: Vec<u8>,
    app: A,
    ctx_transport: PinnedTransport,
}

impl<A: NvApp> WasmGuestApp<A> {
    /// Creates a guest app instance bound to [`WasmHostTransport::global`].
    #[must_use]
    pub fn create(
        surface: SurfaceId,
        platform_os: u32,
        platform_kind: u32,
        color_scheme: u32,
        dpr_bits: u32,
    ) -> Self {
        Self::create_with_transport(
            surface,
            platform_os,
            platform_kind,
            color_scheme,
            dpr_bits,
            WasmHostTransport::global(),
        )
    }

    /// Creates a guest app instance bound to an explicit [`WasmHostTransport`].
    #[must_use]
    pub fn create_with_transport(
        surface: SurfaceId,
        platform_os: u32,
        platform_kind: u32,
        color_scheme: u32,
        dpr_bits: u32,
        transport: WasmHostTransport,
    ) -> Self {
        match u8::try_from(platform_os) {
            Ok(os_raw) => set_runtime_platform_os_raw(os_raw),
            Err(_) => clear_runtime_platform_os_raw(),
        }
        match u8::try_from(platform_kind) {
            Ok(kind_raw) => set_runtime_platform_kind_raw(kind_raw),
            Err(_) => clear_runtime_platform_kind_raw(),
        }
        let scheme = u8::try_from(color_scheme)
            .ok()
            .and_then(|raw| ColorScheme::opt_from_u8(raw).ok().flatten());
        set_runtime_color_scheme(scheme);

        let dpr = f32::from_bits(dpr_bits);
        let valid_dpr = (dpr.is_finite() && dpr > 0.0).then_some(dpr);
        match valid_dpr {
            Some(d) => set_runtime_dpr(d),
            None => clear_runtime_dpr(),
        }

        let canonical_surface = SurfaceId::from_raw_or_null(surface.raw());
        let ctx_transport = PinnedTransport::new(transport);
        let ctx_ptr = ctx_transport.as_ctx_ptr();

        let wake = AppWake::new();
        let wake_transport = ctx_transport.as_ref().clone();
        wake.bridge().set_sink(Arc::new(move || {
            wake_transport.wake();
        }));

        let mut app = A::create(canonical_surface);
        if let Some(s) = scheme {
            let _ = app.set_color_scheme(s);
        }
        if let Some(d) = valid_dpr {
            let _ = app.set_scale_factor(d);
        }

        app.bind_host(Some(NvHostCallbacks {
            host_ctx: ctx_ptr,
            invoke: Some(wasm_host_invoke_trampoline),
            channel_publish: None,
        }));
        app.bind_direct_host(Some(NvDirectHostEnv {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: size_of::<NvDirectHostEnv>() as u32,
            surface: SurfaceToken::new(canonical_surface, 1),
            env_ctx: ctx_ptr,
            get_host_ops: Some(wasm_direct_get_host_ops),
            alloc_async_slot: Some(wasm_direct_alloc_async),
            cancel_async_slot: Some(wasm_direct_cancel_async),
            async_done: None,
            wake: Some(wasm_direct_wake),
        }));

        let mut hooks: Vec<GuestTickHook> = Vec::new();
        let raw_registrar = NvTickHookRegistrar {
            ctx: core::ptr::from_mut(&mut hooks).cast::<c_void>(),
            add: registrar_add_guest_hook,
        };
        // SAFETY: `raw_registrar` is valid for the duration of `install_tick_hooks`.
        let mut registrar = unsafe { TickHookRegistrar::from_raw(&raw_registrar) };
        app.install_tick_hooks(&mut registrar);
        hooks.sort_by_key(|h| h.vtable.priority);
        for hook in &mut hooks {
            hook.bind_waker(wasm_direct_wake, ctx_ptr);
        }

        Self {
            hooks,
            wake,
            clock: FrameClock::new(),
            last_hooks_tick_ms: None,
            capture_buf: Vec::new(),
            override_buf: Vec::new(),
            override_scratch: Vec::new(),
            settled_scratch: Vec::new(),
            resource_scratch: Vec::new(),
            resource_words: Vec::new(),
            event_scratch: EventBatchBuf::new(),
            emitted_buf: Vec::new(),
            app,
            ctx_transport,
        }
    }

    /// Borrows the underlying [`NvApp`].
    #[inline]
    pub fn app(&self) -> &A {
        &self.app
    }

    /// Mutably borrows the underlying [`NvApp`].
    #[inline]
    pub fn app_mut(&mut self) -> &mut A {
        &mut self.app
    }

    /// Borrows the bound [`WasmHostTransport`].
    #[inline]
    pub fn transport(&self) -> &WasmHostTransport {
        self.ctx_transport.as_ref()
    }

    /// Renders `frame` into the app's reusable `NV02` slice (`&[]` = `Clean`).
    #[inline]
    pub fn render(&mut self, frame: FrameId) -> &[u8] {
        self.app.render(frame)
    }

    /// Decodes an `NV0V` v2 event batch and dispatches it, returning `DispatchResult::bits()`.
    pub fn dispatch(&mut self, ev_bytes: &[u8]) -> u32 {
        if ev_bytes.len() > MAX_HOST_RPC_PAYLOAD_BYTES {
            return 0;
        }
        let dirty = if ev_bytes.is_empty() {
            self.app.dispatch_events(ValidatedEvents::EMPTY)
        } else {
            if self.event_scratch.decode_wire_into(ev_bytes).is_err() {
                return 0;
            }
            self.app.dispatch_events(self.event_scratch.as_validated())
        };
        DispatchResult::from_parts(
            dirty,
            self.app.take_close_request(),
            self.app.take_key_outcome(),
        )
        .bits()
    }

    /// Drains W3C pointer capture requests into a compact binary buffer (`&[]` when none).
    pub fn drain_captures(&mut self) -> &[u8] {
        let mut records = [NvPointerCaptureRequest::default(); MAX_ACTIVE_POINTERS];
        let mut count = 0usize;
        self.app.drain_pointer_capture_requests(&mut |req| {
            if count < MAX_ACTIVE_POINTERS {
                records[count] = req.to_abi();
                count += 1;
            }
        });
        if count == 0 {
            self.capture_buf.clear();
            return &[];
        }
        if encode_pointer_captures(&records[..count], &mut self.capture_buf).is_err() {
            self.capture_buf.clear();
            return &[];
        }
        &self.capture_buf
    }

    fn tick_hooks_at(&mut self, now_ms: u64) -> TickDemand {
        if self.hooks.is_empty() {
            self.clock.reset();
            self.last_hooks_tick_ms = Some(TimestampMs(now_ms));
            return TickDemand::Idle;
        }
        let active_before = !self.hooks_demand().is_idle();
        let dt_s = self
            .clock
            .step_at(active_before, (now_ms as f64) * 1e-3)
            .unwrap_or(0.0);
        let mut demand = TickDemand::Idle;
        for hook in &mut self.hooks {
            demand = demand.merge(hook.tick(dt_s, now_ms));
        }
        if demand.is_idle() {
            self.clock.reset();
        }
        self.last_hooks_tick_ms = Some(TimestampMs(now_ms));
        demand
    }

    fn hooks_demand(&self) -> TickDemand {
        let mut demand = TickDemand::Idle;
        for hook in &self.hooks {
            demand = demand.merge(hook.demand());
        }
        demand
    }

    fn hooks_have_publish_overrides(&self) -> bool {
        self.hooks.iter().any(GuestTickHook::has_publish_overrides)
    }

    /// Runs requested `phase_flags` (`POLL_ASYNC`, `FRAME`) at `now_ms`, returning lossless
    /// bit-packed [`GuestTickResult`].
    pub fn tick(&mut self, now_ms: u64, phase_flags: u32) -> u64 {
        let run_poll = (phase_flags & NV_GUEST_TICK_PHASE_POLL_ASYNC) != 0;
        let run_frame = (phase_flags & NV_GUEST_TICK_PHASE_FRAME) != 0;
        let mut dirty = false;

        // Poll due guest timers BEFORE polling async tasks so waking futures run in this tick.
        if run_frame || run_poll {
            let _ = poll_registered_guest_timers(now_ms);
        }
        if run_poll {
            let _ = self.wake.bridge().take_pending();
            dirty |= self.app.poll_work(self.wake.waker());
        }
        let hooks_demand = if run_frame {
            dirty |= self.app.tick(now_ms);
            self.tick_hooks_at(now_ms)
        } else {
            let d = self.hooks_demand();
            if d.is_idle() {
                self.clock.reset();
            }
            d
        };

        let mut demand = self.app.tick_demand(now_ms).merge(hooks_demand);
        if let Some(delay_ms) = next_registered_guest_timer_delay_ms(now_ms) {
            demand = demand.merge(TickDemand::AfterMs(delay_ms));
        }
        if self.wake.bridge().is_pending() {
            demand = demand.merge(TickDemand::NextFrame);
        }
        GuestTickResult {
            demand: demand.into(),
            dirty,
            has_overrides: self.hooks_have_publish_overrides(),
        }
        .pack()
    }

    /// Evaluates guest tick hooks (if not already ticked at `now_ms`) and encodes active
    /// `NvPublishOverride` records + settled masks into a compact binary buffer (`&[]` when none).
    pub fn collect_overrides(&mut self, now_ms: u64) -> &[u8] {
        if self.hooks.is_empty() {
            self.override_buf.clear();
            return &[];
        }
        if self.last_hooks_tick_ms != Some(TimestampMs(now_ms)) {
            let _ = self.tick_hooks_at(now_ms);
        }
        self.override_scratch.clear();
        self.settled_scratch.clear();
        self.resource_scratch.clear();
        self.resource_words.clear();
        for hook in &mut self.hooks {
            if hook.has_publish_overrides() {
                hook.collect_publish_overrides(
                    &mut self.override_scratch,
                    &mut self.settled_scratch,
                    &mut self.resource_scratch,
                    &mut self.resource_words,
                );
            }
            let _ = hook.take_publish_dirty();
        }
        if self.hooks_demand().is_idle() {
            self.clock.reset();
        }
        if self.override_scratch.is_empty() && self.settled_scratch.is_empty() && self.resource_scratch.is_empty() {
            self.override_buf.clear();
            return &[];
        }
        if encode_publish_overrides(
            &self.override_scratch,
            &self.settled_scratch,
            nativeview_abi::ResourceOverrideSlice { records: &self.resource_scratch, words: &self.resource_words },
            &mut self.override_buf,
        )
        .is_err()
        {
            self.override_buf.clear();
            return &[];
        }
        &self.override_buf
    }

    /// Applies host props (`NV_GUEST_PROPS_{BIN_MAP, COLOR_SCHEME, RESTORE_STATE}`), returning
    /// `1` if the surface dirtied or `0` otherwise.
    pub fn set_props(&mut self, kind: u32, raw_arg_or_val: u32, payload: &[u8]) -> u32 {
        match kind {
            NV_GUEST_PROPS_BIN_MAP => {
                if payload.is_empty() {
                    return u32::from(self.app.set_props(NvPropsRef::EMPTY));
                }
                if payload.len() > MAX_HOST_RPC_PAYLOAD_BYTES {
                    return 0;
                }
                let Ok(view) = BinValueView::parse(payload) else {
                    return 0;
                };
                if view.tag() != NvValueTag::Map {
                    return 0;
                }
                let tree = NvValueTree::new(view);
                let Some(map_ref) = tree.as_value_ref().as_map() else {
                    return 0;
                };
                u32::from(self.app.set_props(map_ref))
            }
            NV_GUEST_PROPS_COLOR_SCHEME => {
                if !payload.is_empty() {
                    return 0;
                }
                let Ok(raw_u8) = u8::try_from(raw_arg_or_val) else {
                    return 0;
                };
                let Some(scheme) = ColorScheme::try_from_u8(raw_u8) else {
                    return 0;
                };
                set_runtime_color_scheme(Some(scheme));
                u32::from(self.app.set_color_scheme(scheme))
            }
            NV_GUEST_PROPS_RESTORE_STATE => {
                if payload.len() > MAX_HOST_RPC_PAYLOAD_BYTES {
                    return 0;
                }
                self.app.restore_state(payload);
                u32::from(!payload.is_empty())
            }
            _ => 0,
        }
    }

    /// Serializes live app state for preservation (`&[]` when unsupported or empty).
    #[inline]
    pub fn snapshot(&mut self) -> &[u8] {
        self.app.snapshot_state()
    }

    /// Drains component-emitted outbound events encoded as an `NV0V` v2 wire frame (`&[]` when empty).
    pub fn drain_emitted(&mut self) -> &[u8] {
        self.emitted_buf.clear();
        self.event_scratch.clear();
        let events = self.app.drain_emitted_events();
        if events.is_empty() {
            return &[];
        }
        self.event_scratch.extend_from_validated(events);
        if self.event_scratch.try_encode_wire(&mut self.emitted_buf).is_err() {
            self.emitted_buf.clear();
            return &[];
        }
        &self.emitted_buf
    }

    /// Delivers Direct-FFI async completions (`0`), Direct-FFI push events (`1`), or canonical
    /// `NVHB` v1 `NV_IFACE_HOST` batches (`2`, e.g. `SERVICE_WINDOW` insets). Returns `1` if dirty.
    pub fn direct_msg(
        &mut self,
        msg_kind: u32,
        id_or_service: u64,
        status_or_event: i32,
        flags: u32,
        payload: &[u8],
    ) -> u32 {
        if payload.len() > MAX_HOST_RPC_PAYLOAD_BYTES {
            return 0;
        }
        match msg_kind {
            NV_GUEST_DIRECT_MSG_COMPLETION => {
                if id_or_service == 0 {
                    return 0;
                }
                if WasmHostTransport::is_transport_req_id(id_or_service) {
                    u32::from(self.ctx_transport.as_ref().deliver_async_completion(
                        id_or_service,
                        status_or_event,
                        payload,
                    ))
                } else {
                    u32::from(self.app.dispatch_direct_completion(
                        id_or_service,
                        status_or_event,
                        payload,
                    ))
                }
            }
            NV_GUEST_DIRECT_MSG_EVENT => {
                let Ok(svc_raw) = u32::try_from(id_or_service) else {
                    return 0;
                };
                let service_id = HostServiceId(svc_raw);
                let event_id = status_or_event as u32;
                let listener_dirty = self
                    .ctx_transport
                    .as_ref()
                    .deliver_push_event(service_id, event_id, flags, payload);
                let app_dirty =
                    self.app
                        .dispatch_direct_event(service_id, event_id, flags, payload);
                u32::from(listener_dirty || app_dirty)
            }
            NV_GUEST_DIRECT_MSG_HOST_BATCH => {
                if payload.is_empty() || NvHostEventBatchRef::parse(payload).is_err() {
                    return 0;
                }
                u32::from(self.app.dispatch_host_events(payload))
            }
            _ => 0,
        }
    }
}

impl<A: NvApp> Drop for WasmGuestApp<A> {
    fn drop(&mut self) {
        self.hooks.clear();
        self.wake.bridge().clear_sink();
        self.app.bind_direct_host(None);
        self.app.bind_host(None);
    }
}
