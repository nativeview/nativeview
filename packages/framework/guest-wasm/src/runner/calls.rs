//! Typed `wasmi` guest export invocation wrappers, fuel refill, scratch buffers, and
//! unconditional trap/detach teardown ([`GuestVm`]).

use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use nativeview_abi::{
    unpack_wasm_slice, DirectHostRegistry, DispatchResult, EventBatchBuf, FrameId, GuestTickDemand,
    GuestTickResult, NvHostCallbacks, SurfaceToken, ValidatedEvents, MAX_HOST_RPC_PAYLOAD_BYTES,
    NV_GUEST_PROPS_COLOR_SCHEME,
};
use nativeview_engine::ext::frame::TickDemand;
use wasmi::{Memory, Store, TrapCode, TypedFunc};

use crate::error::{GuestTrapKind, GuestTrapState};
use crate::sanitize::Nv02Sanitizer;

use super::imports::HostState;
use super::telemetry::GuestTelemetryState;
use super::WasmGuestLimits;

/// Shared atomic override coordination state read by [`super::hooks::GuestOverridesTickHook`]
/// with zero allocations and zero mutex locks when idle.
pub(crate) struct OverrideSyncState {
    pub(crate) has_overrides: AtomicBool,
    pub(crate) publish_dirty: AtomicBool,
    pub(crate) last_now_ms: AtomicU64,
}

impl OverrideSyncState {
    pub(crate) fn new() -> Self {
        Self {
            has_overrides: AtomicBool::new(false),
            publish_dirty: AtomicBool::new(false),
            last_now_ms: AtomicU64::new(0),
        }
    }
}

/// Cached O(1) side-effect-free scheduling demand updated after every guest boundary call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum CachedTickDemand {
    #[default]
    Idle,
    NextFrame,
    AtDeadline(u64),
    RelativeAfterMs(u32),
}

impl CachedTickDemand {
    #[inline]
    pub(crate) fn from_guest(demand: GuestTickDemand, now_ms: Option<u64>) -> Self {
        match demand.normalize() {
            GuestTickDemand::Idle => Self::Idle,
            GuestTickDemand::NextFrame => Self::NextFrame,
            GuestTickDemand::AfterMs(ms) => match now_ms {
                Some(now) => Self::AtDeadline(now.saturating_add(u64::from(ms))),
                None => Self::RelativeAfterMs(ms),
            },
        }
    }

    #[inline]
    pub(crate) fn demand_at(self, now_ms: u64) -> TickDemand {
        match self {
            Self::Idle => TickDemand::Idle,
            Self::NextFrame => TickDemand::NextFrame,
            Self::RelativeAfterMs(ms) => TickDemand::AfterMs(ms),
            Self::AtDeadline(deadline) => {
                if now_ms >= deadline {
                    TickDemand::NextFrame
                } else {
                    TickDemand::AfterMs((deadline - now_ms).min(u64::from(u32::MAX)) as u32)
                }
            }
        }
    }
}

type DirectMsgFn = TypedFunc<(u32, u32, u64, i32, u32, u32, u32), u32>;

/// Resolved `nv_guest` v1 exports from the instantiated WASM module.
pub(crate) struct GuestExports {
    pub(crate) abi_info: TypedFunc<u32, u32>,
    pub(crate) alloc: TypedFunc<u32, u32>,
    pub(crate) free: TypedFunc<(u32, u32), ()>,
    pub(crate) create: TypedFunc<(u32, u32, u32, u32, u32), u32>,
    pub(crate) destroy: TypedFunc<u32, ()>,
    pub(crate) render: TypedFunc<(u32, u64), u64>,
    pub(crate) dispatch: TypedFunc<(u32, u32, u32), u32>,
    pub(crate) drain_captures: TypedFunc<u32, u64>,
    pub(crate) tick: TypedFunc<(u32, u64, u32), u64>,
    pub(crate) collect_overrides: TypedFunc<(u32, u64), u64>,
    pub(crate) set_props: TypedFunc<(u32, u32, u32, u32), u32>,
    pub(crate) snapshot: TypedFunc<u32, u64>,
    pub(crate) direct_msg: DirectMsgFn,
    pub(crate) drain_emitted: Option<TypedFunc<u32, u64>>,
}

/// Owned `wasmi` 2.0.x sandbox VM driving one `nv_guest` instance.
pub(crate) struct GuestVm {
    pub(crate) store: Store<HostState>,
    pub(crate) memory: Memory,
    pub(crate) exports: GuestExports,
    pub(crate) handle: u32,
    pub(crate) limits: WasmGuestLimits,
    pub(crate) surface_token: SurfaceToken,
    pub(crate) sanitizer: Nv02Sanitizer,
    pub(crate) override_sync: Arc<OverrideSyncState>,
    pub(crate) telemetry: Arc<GuestTelemetryState>,
    pub(crate) last_fuel_budget: u64,
    pub(crate) trapped: Option<GuestTrapState>,
    pub(crate) torn_down: bool,
    pub(crate) needs_keyframe_fuel: bool,
    pub(crate) render_buf: Vec<u8>,
    pub(crate) snapshot_buf: Vec<u8>,
    pub(crate) capture_buf: Vec<u8>,
    pub(crate) override_buf: Vec<u8>,
    pub(crate) emitted_buf: Vec<u8>,
    pub(crate) ev_wire_buf: Vec<u8>,
}

/// Bounds-checked linear-memory read helper keeping disjoint borrows from `GuestVm`'s scratch buffers.
#[inline]
pub(crate) fn read_linear_mem(
    store: &Store<HostState>,
    memory: Memory,
    ptr: u32,
    len: u32,
) -> Option<&[u8]> {
    if len == 0 {
        return Some(&[]);
    }
    if ptr == 0 || (len as usize) > MAX_HOST_RPC_PAYLOAD_BYTES {
        return None;
    }
    let start = ptr as usize;
    let end = start.checked_add(len as usize)?;
    memory.data(store).get(start..end)
}

impl GuestVm {
    #[inline]
    pub(crate) fn is_trapped(&self) -> bool {
        self.trapped.is_some()
    }

    #[inline]
    pub(crate) fn set_fuel(&mut self, fuel: u64) {
        self.last_fuel_budget = fuel;
        let _ = self.store.set_fuel(fuel);
    }

    #[inline]
    pub(crate) fn fuel_remaining(&self) -> u64 {
        self.store.get_fuel().unwrap_or(0)
    }

    #[inline]
    pub(crate) fn memory_bytes(&self) -> usize {
        self.memory.data(&self.store).len()
    }

    #[inline]
    pub(crate) fn sync_telemetry(&self, budget: u64) {
        self.telemetry
            .record_call(self.memory_bytes(), budget, self.fuel_remaining());
    }

    fn copy_to_guest(&mut self, op: &'static str, bytes: &[u8]) -> Option<(u32, u32)> {
        if bytes.is_empty() {
            return Some((0, 0));
        }
        let len = u32::try_from(bytes.len()).ok()?;
        let ptr = match self.exports.alloc.call(&mut self.store, len) {
            Ok(p) => p,
            Err(e) => {
                self.record_wasmi_trap(op, &e);
                return None;
            }
        };
        if ptr == 0 {
            self.record_custom_trap(
                GuestTrapKind::MemoryLimit,
                op,
                "guest nv_hybrid_alloc returned null",
            );
            return None;
        }
        let start = ptr as usize;
        let Some(end) = start.checked_add(bytes.len()) else {
            self.record_custom_trap(GuestTrapKind::InvalidAbiOutput, op, "alloc pointer overflow");
            return None;
        };
        let Some(dst) = self.memory.data_mut(&mut self.store).get_mut(start..end) else {
            self.record_custom_trap(
                GuestTrapKind::InvalidAbiOutput,
                op,
                "alloc pointer out of linear memory bounds",
            );
            return None;
        };
        dst.copy_from_slice(bytes);
        Some((ptr, len))
    }

    fn free_in_guest(&mut self, ptr: u32, len: u32) -> bool {
        if ptr == 0 || len == 0 || self.is_trapped() {
            return !self.is_trapped();
        }
        if let Err(e) = self.exports.free.call(&mut self.store, (ptr, len)) {
            self.record_wasmi_trap("nv_hybrid_free", &e);
            return false;
        }
        true
    }

    /// Calls `nv_guest_render`, sanitizes the `NV02` delta, and copies sanitized bytes into
    /// `self.render_buf`. Returns `true` if a non-empty frame is ready in `self.render_buf`.
    pub(crate) fn render(&mut self, frame_id: FrameId) -> bool {
        self.render_buf.clear();
        if self.is_trapped() || self.handle == 0 {
            return false;
        }
        // Initial keyframe render and full remounts immediately after `set_props`/`restore_state`
        // run `ReactiveSurface::mount_body`, so they receive `create_fuel`; every subsequent
        // incremental frame runs within `call_fuel`.
        let budget = if self.needs_keyframe_fuel {
            self.limits.create_fuel
        } else {
            self.limits.call_fuel
        };
        self.set_fuel(budget);
        let packed = match self.exports.render.call(&mut self.store, (self.handle, frame_id.raw())) {
            Ok(v) => {
                self.needs_keyframe_fuel = false;
                v
            }
            Err(e) => {
                self.record_wasmi_trap("nv_guest_render", &e);
                return false;
            }
        };
        self.sync_telemetry(budget);
        let (ptr, len) = unpack_wasm_slice(packed);
        if len == 0 {
            return false;
        }
        let Some(raw) = read_linear_mem(&self.store, self.memory, ptr, len) else {
            self.record_custom_trap(
                GuestTrapKind::InvalidAbiOutput,
                "nv_guest_render",
                "returned out-of-bounds NV02 slice",
            );
            return false;
        };
        self.render_buf.extend_from_slice(raw);
        let sanitized = match self.sanitizer.sanitize_frame(&self.render_buf) {
            Ok(Cow::Borrowed(_)) => None,
            Ok(Cow::Owned(rewritten)) => Some(rewritten),
            Err(err) => {
                self.render_buf.clear();
                self.record_custom_trap(
                    GuestTrapKind::SanitizeViolation,
                    "nv_guest_render",
                    err.to_string(),
                );
                return false;
            }
        };
        if let Some(rewritten) = sanitized {
            self.render_buf = rewritten;
        }
        !self.render_buf.is_empty()
    }

    pub(crate) fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> DispatchResult {
        if self.is_trapped() || self.handle == 0 {
            return DispatchResult::empty();
        }
        self.ev_wire_buf.clear();
        if !events.is_empty() {
            let mut batch = EventBatchBuf::with_capacity(events.len(), 0);
            batch.extend_from_validated(events);
            if batch.try_encode_wire(&mut self.ev_wire_buf).is_err() {
                return DispatchResult::empty();
            }
        }
        self.set_fuel(self.limits.call_fuel);
        let wire_copy = core::mem::take(&mut self.ev_wire_buf);
        let Some((ptr, len)) = self.copy_to_guest("nv_guest_dispatch", &wire_copy) else {
            self.ev_wire_buf = wire_copy;
            return DispatchResult::empty();
        };
        self.ev_wire_buf = wire_copy;
        let res = self
            .exports
            .dispatch
            .call(&mut self.store, (self.handle, ptr, len));
        match res {
            Ok(bits) => {
                if !self.free_in_guest(ptr, len) {
                    return DispatchResult::empty();
                }
                self.sync_telemetry(self.limits.call_fuel);
                DispatchResult::from_bits_truncate(bits)
            }
            Err(e) => {
                self.record_wasmi_trap("nv_guest_dispatch", &e);
                DispatchResult::empty()
            }
        }
    }

    pub(crate) fn drain_captures(&mut self) -> &[u8] {
        self.capture_buf.clear();
        if self.is_trapped() || self.handle == 0 {
            return &[];
        }
        self.set_fuel(self.limits.call_fuel);
        let packed = match self.exports.drain_captures.call(&mut self.store, self.handle) {
            Ok(v) => v,
            Err(e) => {
                self.record_wasmi_trap("nv_guest_drain_captures", &e);
                return &[];
            }
        };
        let (ptr, len) = unpack_wasm_slice(packed);
        if len == 0 {
            return &[];
        }
        let Some(raw) = read_linear_mem(&self.store, self.memory, ptr, len) else {
            self.record_custom_trap(
                GuestTrapKind::InvalidAbiOutput,
                "nv_guest_drain_captures",
                "returned out-of-bounds capture slice",
            );
            return &[];
        };
        self.capture_buf.extend_from_slice(raw);
        &self.capture_buf
    }

    pub(crate) fn tick(&mut self, now_ms: u64, phase_flags: u32) -> Option<GuestTickResult> {
        if self.is_trapped() || self.handle == 0 {
            return None;
        }
        self.set_fuel(self.limits.call_fuel);
        let raw = match self
            .exports
            .tick
            .call(&mut self.store, (self.handle, now_ms, phase_flags))
        {
            Ok(v) => v,
            Err(e) => {
                self.record_wasmi_trap("nv_guest_tick", &e);
                return None;
            }
        };
        if phase_flags != 0 {
            self.sync_telemetry(self.limits.call_fuel);
        }
        let parsed = match GuestTickResult::unpack(raw) {
            Ok(r) => r,
            Err(err) => {
                self.record_custom_trap(
                    GuestTrapKind::InvalidAbiOutput,
                    "nv_guest_tick",
                    format!("invalid GuestTickResult bits: {err}"),
                );
                return None;
            }
        };
        self.override_sync.last_now_ms.store(now_ms, Ordering::Release);
        self.override_sync
            .has_overrides
            .store(parsed.has_overrides, Ordering::Release);
        if parsed.has_overrides {
            self.override_sync
                .publish_dirty
                .store(true, Ordering::Release);
        }
        Some(parsed)
    }

    pub(crate) fn collect_overrides(&mut self, now_ms: u64) -> &[u8] {
        self.override_buf.clear();
        if self.is_trapped() || self.handle == 0 {
            return &[];
        }
        self.set_fuel(self.limits.call_fuel);
        let packed = match self
            .exports
            .collect_overrides
            .call(&mut self.store, (self.handle, now_ms))
        {
            Ok(v) => v,
            Err(e) => {
                self.record_wasmi_trap("nv_guest_collect_overrides", &e);
                return &[];
            }
        };
        let (ptr, len) = unpack_wasm_slice(packed);
        if len == 0 {
            self.override_sync
                .has_overrides
                .store(false, Ordering::Release);
            return &[];
        }
        let Some(raw) = read_linear_mem(&self.store, self.memory, ptr, len) else {
            self.record_custom_trap(
                GuestTrapKind::InvalidAbiOutput,
                "nv_guest_collect_overrides",
                "returned out-of-bounds override slice",
            );
            return &[];
        };
        self.override_buf.extend_from_slice(raw);
        &self.override_buf
    }

    pub(crate) fn set_props(&mut self, kind: u32, raw_arg: u32, payload: &[u8]) -> bool {
        if self.is_trapped() || self.handle == 0 {
            return false;
        }
        self.set_fuel(self.limits.call_fuel);
        let (ptr, len, allocated) = if kind == NV_GUEST_PROPS_COLOR_SCHEME {
            (raw_arg, 0, false)
        } else {
            let Some((p, l)) = self.copy_to_guest("nv_guest_set_props", payload) else {
                return false;
            };
            (p, l, l != 0)
        };
        let res = self
            .exports
            .set_props
            .call(&mut self.store, (self.handle, kind, ptr, len));
        match res {
            Ok(v) => {
                if allocated && !self.free_in_guest(ptr, len) {
                    return false;
                }
                let dirty = v != 0;
                if dirty && kind != NV_GUEST_PROPS_COLOR_SCHEME {
                    self.needs_keyframe_fuel = true;
                }
                dirty
            }
            Err(e) => {
                self.record_wasmi_trap("nv_guest_set_props", &e);
                false
            }
        }
    }

    pub(crate) fn snapshot(&mut self) -> &[u8] {
        self.snapshot_buf.clear();
        if self.is_trapped() || self.handle == 0 {
            return &[];
        }
        self.set_fuel(self.limits.call_fuel);
        let packed = match self.exports.snapshot.call(&mut self.store, self.handle) {
            Ok(v) => v,
            Err(e) => {
                self.record_wasmi_trap("nv_guest_snapshot", &e);
                return &[];
            }
        };
        let (ptr, len) = unpack_wasm_slice(packed);
        if len == 0 {
            return &[];
        }
        let Some(raw) = read_linear_mem(&self.store, self.memory, ptr, len) else {
            self.record_custom_trap(
                GuestTrapKind::InvalidAbiOutput,
                "nv_guest_snapshot",
                "returned out-of-bounds snapshot slice",
            );
            return &[];
        };
        self.snapshot_buf.extend_from_slice(raw);
        &self.snapshot_buf
    }

    pub(crate) fn direct_msg(
        &mut self,
        msg_kind: u32,
        id_or_service: u64,
        status_or_event: i32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        if self.is_trapped() || self.handle == 0 {
            return false;
        }
        self.set_fuel(self.limits.call_fuel);
        let Some((ptr, len)) = self.copy_to_guest("nv_guest_direct_msg", payload) else {
            return false;
        };
        let res = self.exports.direct_msg.call(
            &mut self.store,
            (self.handle, msg_kind, id_or_service, status_or_event, flags, ptr, len),
        );
        match res {
            Ok(v) => {
                if !self.free_in_guest(ptr, len) {
                    return false;
                }
                v != 0
            }
            Err(e) => {
                self.record_wasmi_trap("nv_guest_direct_msg", &e);
                false
            }
        }
    }

    pub(crate) fn drain_emitted(&mut self) -> Option<&[u8]> {
        self.emitted_buf.clear();
        if self.is_trapped() || self.handle == 0 {
            return None;
        }
        let func = self.exports.drain_emitted?;
        self.set_fuel(self.limits.call_fuel);
        let packed = match func.call(&mut self.store, self.handle) {
            Ok(v) => v,
            Err(e) => {
                self.record_wasmi_trap("nv_guest_drain_emitted", &e);
                return None;
            }
        };
        let (ptr, len) = unpack_wasm_slice(packed);
        if len == 0 {
            return Some(&[]);
        }
        let Some(raw) = read_linear_mem(&self.store, self.memory, ptr, len) else {
            self.record_custom_trap(
                GuestTrapKind::InvalidAbiOutput,
                "nv_guest_drain_emitted",
                "returned out-of-bounds emitted events slice",
            );
            return None;
        };
        self.emitted_buf.extend_from_slice(raw);
        Some(&self.emitted_buf)
    }

    pub(crate) fn set_host_callbacks(&mut self, callbacks: Option<NvHostCallbacks>) {
        self.store.data_mut().host_callbacks = callbacks;
    }

    /// Cleanly destroys the guest instance (only when not trapped) and unconditionally tears down
    /// host Direct-FFI sessions, in-flight async ops, and generation fences.
    pub(crate) fn destroy_and_teardown(&mut self) {
        if self.handle != 0 && !self.is_trapped() {
            let h = core::mem::take(&mut self.handle);
            self.set_fuel(self.limits.call_fuel);
            let _ = self.exports.destroy.call(&mut self.store, h);
        } else {
            self.handle = 0;
        }
        self.teardown_host_resources();
    }

    pub(crate) fn record_wasmi_trap(
        &mut self,
        operation: &'static str,
        err: &wasmi::Error,
    ) -> GuestTrapState {
        let kind = match err.as_trap_code() {
            Some(TrapCode::OutOfFuel) => GuestTrapKind::FuelExhausted,
            _ => {
                let msg = err.to_string();
                if msg.contains("fuel") {
                    GuestTrapKind::FuelExhausted
                } else if msg.contains("memory") || msg.contains("grow") {
                    GuestTrapKind::MemoryLimit
                } else {
                    GuestTrapKind::WasmTrap
                }
            }
        };
        self.record_custom_trap(kind, operation, err.to_string())
    }

    pub(crate) fn record_custom_trap(
        &mut self,
        kind: GuestTrapKind,
        operation: &'static str,
        message: impl Into<String>,
    ) -> GuestTrapState {
        let fuel_remaining = self.fuel_remaining();
        let memory_bytes = self.memory_bytes();
        let origin_id = self.store.data().proxy.origin_id().as_hex().to_owned();
        let reload_gen = self.store.data().proxy.reload_gen();
        let state = GuestTrapState {
            kind,
            operation,
            message: message.into(),
            fuel_remaining,
            memory_bytes,
            origin_id,
            reload_gen,
        };
        self.trapped = Some(state.clone());
        let budget = if self.last_fuel_budget != 0 {
            self.last_fuel_budget
        } else {
            self.limits.call_fuel
        };
        self.telemetry.record_trap(state.clone(), budget);
        self.handle = 0;
        self.override_sync
            .has_overrides
            .store(false, Ordering::Release);
        self.teardown_host_resources();
        state
    }

    pub(crate) fn teardown_host_resources(&mut self) {
        if self.torn_down {
            return;
        }
        self.torn_down = true;
        let data = self.store.data_mut();
        data.stashed_reply = None;
        let _ = data.proxy.advance_reload_gen();
        data.dispatcher.shutdown();
        data.queues.clear_all();
        DirectHostRegistry::global().notify_surface_teardown(self.surface_token);
    }
}

impl Drop for GuestVm {
    fn drop(&mut self) {
        self.destroy_and_teardown();
    }
}
