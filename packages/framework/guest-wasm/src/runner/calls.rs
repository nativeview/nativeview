//! Engine-agnostic guest export invocation wrappers, fuel refill, scratch buffers, and
//! unconditional trap/detach teardown ([`GuestVm`]).

use std::borrow::Cow;
use std::sync::Arc;

use nativeview_abi::{
    decode_publish_overrides_with, unpack_wasm_slice, DirectHostRegistry, DispatchResult,
    EventBatchBuf, FrameId, GuestTickResult, NodeId, NvHostCallbacks, NvParamOverride,
    NvPublishOverride, SurfaceToken, ValidatedEvents, NV_GUEST_PROPS_COLOR_SCHEME,
};

use crate::error::{GuestTrapKind, GuestTrapState};
use crate::sanitize::Nv02Sanitizer;

use super::backend::{BackendInstance, BackendTrap, GuestBackend};
use super::hooks::OverrideSyncState;
use super::telemetry::GuestTelemetryState;
use super::WasmGuestLimits;

/// Owned sandbox VM driving one `nv_guest` instance over a [`BackendInstance`].
pub(crate) struct GuestVm {
    pub(crate) backend: BackendInstance,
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
    pub(crate) override_decoded_buf: Vec<NvPublishOverride>,
    pub(crate) override_settled_buf: Vec<(NodeId, u32)>,
    pub(crate) override_resource_buf: super::hooks::GuestResources,
    pub(crate) override_param_buf: Vec<NvParamOverride>,
    pub(crate) emitted_buf: Vec<u8>,
    pub(crate) ev_wire_buf: Vec<u8>,
    pub(crate) ev_batch_buf: EventBatchBuf,
    pub(crate) scratch_ptr: u32,
    pub(crate) scratch_cap: u32,
}

impl GuestVm {
    #[inline]
    pub(crate) fn is_trapped(&self) -> bool {
        self.trapped.is_some()
    }

    #[inline]
    pub(crate) fn set_fuel(&mut self, fuel: u64) {
        self.last_fuel_budget = fuel;
        self.backend.set_fuel(fuel);
    }

    #[inline]
    pub(crate) fn fuel_remaining(&self) -> u64 {
        self.backend.fuel_remaining()
    }

    #[inline]
    pub(crate) fn memory_bytes(&self) -> usize {
        self.backend.memory_bytes()
    }

    #[inline]
    pub(crate) fn sync_telemetry(&self, budget: u64) {
        self.telemetry
            .record_call(self.memory_bytes(), budget, self.fuel_remaining());
    }

    /// Allocates a temporary buffer in guest linear memory (for infrequent or large payloads like
    /// `set_props` / `restore_state` that should not stay pinned in the reusable scratch buffer).
    fn copy_to_guest(&mut self, op: &'static str, bytes: &[u8]) -> Option<(u32, u32)> {
        if bytes.is_empty() {
            return Some((0, 0));
        }
        let len = u32::try_from(bytes.len()).ok()?;
        let ptr = match self.backend.call_alloc(len) {
            Ok(p) => p,
            Err(trap) => {
                self.record_backend_trap(op, trap);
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
        if !self.backend.write_linear_mem(ptr, bytes) {
            self.record_custom_trap(
                GuestTrapKind::InvalidAbiOutput,
                op,
                "alloc pointer out of linear memory bounds",
            );
            return None;
        }
        Some((ptr, len))
    }

    /// Copies `bytes` into a reusable grow-only allocation in guest linear memory, avoiding
    /// per-event `nv_hybrid_alloc` + `nv_hybrid_free` WASM crossings in steady state.
    fn stage_in_guest_scratch(&mut self, op: &'static str, bytes: &[u8]) -> Option<(u32, u32)> {
        if bytes.is_empty() {
            return Some((0, 0));
        }
        let len = u32::try_from(bytes.len()).ok()?;
        if self.scratch_ptr == 0 || len > self.scratch_cap {
            if self.scratch_ptr != 0 && self.scratch_cap != 0 {
                let old_ptr = core::mem::take(&mut self.scratch_ptr);
                let old_cap = core::mem::take(&mut self.scratch_cap);
                if !self.free_in_guest(old_ptr, old_cap) {
                    return None;
                }
            }
            let target_cap = if len <= 256 { 256 } else { len };
            let (ptr, cap) = match self.backend.call_alloc(target_cap) {
                Ok(p) if p != 0 => (p, target_cap),
                Ok(_) if target_cap != len => match self.backend.call_alloc(len) {
                    Ok(p) if p != 0 => (p, len),
                    Ok(_) => {
                        self.record_custom_trap(
                            GuestTrapKind::MemoryLimit,
                            op,
                            "guest nv_hybrid_alloc returned null",
                        );
                        return None;
                    }
                    Err(trap) => {
                        self.record_backend_trap(op, trap);
                        return None;
                    }
                },
                Ok(_) => {
                    self.record_custom_trap(
                        GuestTrapKind::MemoryLimit,
                        op,
                        "guest nv_hybrid_alloc returned null",
                    );
                    return None;
                }
                Err(trap) => {
                    self.record_backend_trap(op, trap);
                    return None;
                }
            };
            self.scratch_ptr = ptr;
            self.scratch_cap = cap;
        }
        if !self.backend.write_linear_mem(self.scratch_ptr, bytes) {
            self.record_custom_trap(
                GuestTrapKind::InvalidAbiOutput,
                op,
                "alloc pointer out of linear memory bounds",
            );
            return None;
        }
        Some((self.scratch_ptr, len))
    }

    fn free_in_guest(&mut self, ptr: u32, len: u32) -> bool {
        if ptr == 0 || len == 0 || self.is_trapped() {
            return !self.is_trapped();
        }
        if let Err(trap) = self.backend.call_free(ptr, len) {
            self.record_backend_trap("nv_hybrid_free", trap);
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
        let packed = match self.backend.call_render(self.handle, frame_id.raw()) {
            Ok(v) => {
                self.needs_keyframe_fuel = false;
                v
            }
            Err(trap) => {
                self.record_backend_trap("nv_guest_render", trap);
                return false;
            }
        };
        self.sync_telemetry(budget);
        let (ptr, len) = unpack_wasm_slice(packed);
        if len == 0 {
            return false;
        }
        let Some(raw) = self.backend.read_linear_mem(ptr, len) else {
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
        if self.is_trapped() || self.handle == 0 || events.is_empty() {
            return DispatchResult::empty();
        }
        self.ev_wire_buf.clear();
        self.ev_batch_buf.clear();
        self.ev_batch_buf.extend_from_validated(events);
        if self.ev_batch_buf.try_encode_wire(&mut self.ev_wire_buf).is_err() {
            return DispatchResult::empty();
        }
        let wire_copy = core::mem::take(&mut self.ev_wire_buf);
        let res = self.dispatch_wire_bytes(&wire_copy);
        self.ev_wire_buf = wire_copy;
        res
    }

    pub(crate) fn dispatch_wire_bytes(&mut self, wire_bytes: &[u8]) -> DispatchResult {
        if self.is_trapped() || self.handle == 0 || wire_bytes.is_empty() {
            return DispatchResult::empty();
        }
        self.set_fuel(self.limits.call_fuel);
        let Some((ptr, len)) = self.stage_in_guest_scratch("nv_guest_dispatch", wire_bytes) else {
            return DispatchResult::empty();
        };
        match self.backend.call_dispatch(self.handle, ptr, len) {
            Ok(bits) => {
                self.sync_telemetry(self.limits.call_fuel);
                DispatchResult::from_bits_truncate(bits)
            }
            Err(trap) => {
                self.record_backend_trap("nv_guest_dispatch", trap);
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
        let packed = match self.backend.call_drain_captures(self.handle) {
            Ok(v) => v,
            Err(trap) => {
                self.record_backend_trap("nv_guest_drain_captures", trap);
                return &[];
            }
        };
        let (ptr, len) = unpack_wasm_slice(packed);
        if len == 0 {
            return &[];
        }
        let Some(raw) = self.backend.read_linear_mem(ptr, len) else {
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
        let raw = match self.backend.call_tick(self.handle, now_ms, phase_flags) {
            Ok(v) => v,
            Err(trap) => {
                self.record_backend_trap("nv_guest_tick", trap);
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
        if parsed.has_overrides {
            self.refresh_overrides_snapshot(now_ms);
            if self.is_trapped() {
                return None;
            }
        } else {
            self.override_sync.clear_if_active();
        }
        Some(parsed)
    }

    pub(crate) fn refresh_overrides_snapshot(&mut self, now_ms: u64) {
        self.override_decoded_buf.clear();
        self.override_settled_buf.clear();
        self.override_resource_buf.clear();
        self.override_param_buf.clear();
        let has_bytes = !self.collect_overrides(now_ms).is_empty();
        if !has_bytes {
            self.override_sync.clear_if_active();
            return;
        }
        let decode_res = decode_publish_overrides_with(
            &self.override_buf,
            |raw| self.override_decoded_buf.push(raw),
            |node, mask| self.override_settled_buf.push((node, mask)),
            |res| {
                let buf = &mut self.override_resource_buf;
                let start = buf.words.len() as u32;
                buf.words.extend(res.words());
                buf.records.push(nativeview_abi::ResourceOverrideRecord {
                    node: res.node,
                    field: res.field,
                    kind: res.kind,
                    start,
                    len: res.len(),
                });
            },
            |param| self.override_param_buf.push(param),
        );
        if let Err(err) = decode_res {
            self.override_decoded_buf.clear();
            self.override_settled_buf.clear();
            self.override_resource_buf.clear();
            self.override_param_buf.clear();
            self.override_sync.clear_if_active();
            self.record_custom_trap(
                GuestTrapKind::InvalidAbiOutput,
                "nv_guest_collect_overrides",
                format!("corrupt publish override payload: {err}"),
            );
            return;
        }
        self.override_sync.publish(
            &self.override_decoded_buf,
            &self.override_settled_buf,
            &self.override_resource_buf,
            &self.override_param_buf,
        );
    }

    pub(crate) fn collect_overrides(&mut self, now_ms: u64) -> &[u8] {
        self.override_buf.clear();
        if self.is_trapped() || self.handle == 0 {
            return &[];
        }
        self.set_fuel(self.limits.call_fuel);
        let packed = match self.backend.call_collect_overrides(self.handle, now_ms) {
            Ok(v) => v,
            Err(trap) => {
                self.record_backend_trap("nv_guest_collect_overrides", trap);
                return &[];
            }
        };
        let (ptr, len) = unpack_wasm_slice(packed);
        if len == 0 {
            self.override_sync.clear_if_active();
            return &[];
        }
        let Some(raw) = self.backend.read_linear_mem(ptr, len) else {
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
        match self.backend.call_set_props(self.handle, kind, ptr, len) {
            Ok(v) => {
                if allocated && !self.free_in_guest(ptr, len) {
                    return false;
                }
                let dirty = v != 0;
                if dirty {
                    self.needs_keyframe_fuel = true;
                }
                dirty
            }
            Err(trap) => {
                self.record_backend_trap("nv_guest_set_props", trap);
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
        let packed = match self.backend.call_snapshot(self.handle) {
            Ok(v) => v,
            Err(trap) => {
                self.record_backend_trap("nv_guest_snapshot", trap);
                return &[];
            }
        };
        let (ptr, len) = unpack_wasm_slice(packed);
        if len == 0 {
            return &[];
        }
        let Some(raw) = self.backend.read_linear_mem(ptr, len) else {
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
        const MAX_SCRATCH_DIRECT_MSG: usize = 4096;
        let use_scratch = payload.len() <= MAX_SCRATCH_DIRECT_MSG;
        let Some((ptr, len)) = (if use_scratch {
            self.stage_in_guest_scratch("nv_guest_direct_msg", payload)
        } else {
            self.copy_to_guest("nv_guest_direct_msg", payload)
        }) else {
            return false;
        };
        match self.backend.call_direct_msg(
            self.handle,
            msg_kind,
            id_or_service,
            status_or_event,
            flags,
            ptr,
            len,
        ) {
            Ok(v) => {
                if !use_scratch && !self.free_in_guest(ptr, len) {
                    return false;
                }
                v != 0
            }
            Err(trap) => {
                self.record_backend_trap("nv_guest_direct_msg", trap);
                false
            }
        }
    }

    pub(crate) fn drain_emitted(&mut self) -> Option<&[u8]> {
        self.emitted_buf.clear();
        if self.is_trapped() || self.handle == 0 || !self.backend.has_drain_emitted() {
            return None;
        }
        self.set_fuel(self.limits.call_fuel);
        let packed = match self.backend.call_drain_emitted(self.handle) {
            Ok(v) => v,
            Err(trap) => {
                self.record_backend_trap("nv_guest_drain_emitted", trap);
                return None;
            }
        };
        let (ptr, len) = unpack_wasm_slice(packed);
        if len == 0 {
            return Some(&[]);
        }
        let Some(raw) = self.backend.read_linear_mem(ptr, len) else {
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
        self.backend.host_core_mut().host_callbacks = callbacks;
    }

    /// Cleanly destroys the guest instance (only when not trapped) and unconditionally tears down
    /// host Direct-FFI sessions, in-flight async ops, and generation fences.
    pub(crate) fn destroy_and_teardown(&mut self) {
        if !self.is_trapped() {
            if self.scratch_ptr != 0 && self.scratch_cap != 0 {
                let ptr = core::mem::take(&mut self.scratch_ptr);
                let cap = core::mem::take(&mut self.scratch_cap);
                self.set_fuel(self.limits.call_fuel);
                let _ = self.backend.call_free(ptr, cap);
            }
            if self.handle != 0 {
                let h = core::mem::take(&mut self.handle);
                self.set_fuel(self.limits.call_fuel);
                let _ = self.backend.call_destroy(h);
            }
        } else {
            self.handle = 0;
            self.scratch_ptr = 0;
            self.scratch_cap = 0;
        }
        self.teardown_host_resources();
    }

    pub(crate) fn record_backend_trap(
        &mut self,
        operation: &'static str,
        trap: BackendTrap,
    ) -> GuestTrapState {
        self.record_custom_trap(trap.kind, operation, trap.message)
    }

    pub(crate) fn record_custom_trap(
        &mut self,
        kind: GuestTrapKind,
        operation: &'static str,
        message: impl Into<String>,
    ) -> GuestTrapState {
        let fuel_remaining = self.fuel_remaining();
        let memory_bytes = self.memory_bytes();
        let origin_id = self.backend.host_core().proxy.origin_id().as_hex().to_owned();
        let reload_gen = self.backend.host_core().proxy.reload_gen();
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
        self.override_sync.clear_if_active();
        self.teardown_host_resources();
        state
    }

    pub(crate) fn teardown_host_resources(&mut self) {
        if self.torn_down {
            return;
        }
        self.torn_down = true;
        let data = self.backend.host_core_mut();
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
