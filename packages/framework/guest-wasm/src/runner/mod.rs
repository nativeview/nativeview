//! Sandboxed [`WasmGuestApp`] implementing [`RuntimeApp`] over `wasmi` 2.0.x with fuel metering,
//! `StoreLimits` memory/table caps, `OriginPolicyProxy`, `NV02` sanitization, host
//! `DeclarativeMotionTickHook` + lazy `nv_guest_collect_overrides`, and unconditional trap teardown.

mod backend;
mod calls;
mod config;
mod hooks;
mod host_core;
mod loader;
mod queues;
mod sandbox;
mod telemetry;
#[cfg(all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos")))]
pub(crate) mod jsc;
#[cfg(feature = "engine-wasmi")]
mod wasmi;

pub use backend::GuestEngineKind;
pub use config::WasmGuestConfig;
pub use sandbox::{
    validate_guest_artifact, WasmGuestLimits, DEFAULT_CALL_FUEL, DEFAULT_CREATE_FUEL,
    DEFAULT_MAX_MEMORY_BYTES, DEFAULT_MAX_TABLE_ELEMENTS, MAX_CONFIGURABLE_MEMORY_BYTES,
};
pub use telemetry::WasmGuestTelemetry;

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    encode_bin_value, BinWriter, ColorScheme, EventBatchBuf, FrameId, HostServiceId,
    InteractionEvent, KeyOutcome, NvDirectHostEnv, NvHostCallbacks, NvPropsRef,
    NvTickHookRegistrar, ValidatedEvents, NV_GUEST_DIRECT_MSG_COMPLETION,
    NV_GUEST_DIRECT_MSG_EVENT, NV_GUEST_DIRECT_MSG_HOST_BATCH, NV_GUEST_PROPS_BIN_MAP,
    NV_GUEST_PROPS_COLOR_SCHEME, NV_GUEST_PROPS_RESTORE_STATE, NV_GUEST_TICK_PHASE_FRAME,
    NV_GUEST_TICK_PHASE_POLL_ASYNC,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::tracker::PointerCaptureRequest;
use nativeview_engine::{AppFrame, CapabilityUnsupported, RuntimeApp, TickHookRegistrar, WakeBridge};
use nativeview_motion::DeclarativeMotionTickHook;

use crate::error::{GuestLoadError, GuestLogBuffer, GuestLogRecord, GuestTrapState};
use crate::policy::{OriginId, OriginPolicyProxy};
use crate::sanitize::Nv02Sanitizer;

use backend::GuestBackend;
use calls::{CachedTickDemand, GuestVm, OverrideSyncState};
use hooks::GuestOverridesTickHook;
use queues::GuestAsyncQueues;
use telemetry::GuestTelemetryState;

/// Sandboxed `wasmi` 2.0.x / Apple JSC guest application implementing [`RuntimeApp`] for `SurfaceRuntime`.
pub struct WasmGuestApp {
    vm: Arc<Mutex<GuestVm>>,
    proxy: Arc<OriginPolicyProxy>,
    queues: Arc<GuestAsyncQueues>,
    logs: Arc<Mutex<GuestLogBuffer>>,
    override_sync: Arc<OverrideSyncState>,
    telemetry: Arc<GuestTelemetryState>,
    last_render_wire: Vec<u8>,
    primed_render_wire: Vec<u8>,
    primed_followup_dirty: bool,
    last_snapshot: Vec<u8>,
    last_emitted_batch: EventBatchBuf,
    cached_demand: CachedTickDemand,
    last_now_ms: Option<u64>,
    close_request: bool,
    key_outcome: KeyOutcome,
    needs_poll_async: bool,
    has_drain_emitted: bool,
    emitted_dirty: bool,
    demand_initialized: bool,
}

impl WasmGuestApp {
    /// Compiles, validates `nv_guest_abi_info`, and instantiates `wasm_bytes` inside a
    /// fuel- and memory-bounded `wasmi` sandbox.
    pub fn load(wasm_bytes: &[u8], mut config: WasmGuestConfig) -> Result<Self, GuestLoadError> {
        if config.policy.surface_id.is_none() {
            config.policy.surface_id = Some(config.surface_id);
        }
        let proxy = Arc::new(OriginPolicyProxy::new(config.policy, config.permissions));
        let sanitizer = Nv02Sanitizer::new(config.sanitizer)
            .map_err(|e| GuestLoadError::InvalidConfig(e.to_string()))?
            .with_policy_proxy(Arc::clone(&proxy));
        let queues = Arc::new(GuestAsyncQueues::new());
        let logs = Arc::new(Mutex::new(GuestLogBuffer::new()));
        let override_sync = Arc::new(OverrideSyncState::new());
        let telemetry = Arc::new(GuestTelemetryState::new(
            config.limits.max_memory_bytes,
            config.limits.call_fuel,
        ));

        let vm = GuestVm::instantiate(
            config.engine,
            wasm_bytes,
            config.surface_id,
            u32::from(config.platform_os as u8),
            u32::from(config.platform_kind as u8),
            u32::from(ColorScheme::opt_to_u8(Some(config.color_scheme))),
            config.dpr,
            config.limits,
            sanitizer,
            Arc::clone(&proxy),
            Arc::clone(&queues),
            Arc::clone(&logs),
            Arc::clone(&override_sync),
            Arc::clone(&telemetry),
        )?;

        let has_drain_emitted = vm.backend.has_drain_emitted();
        Ok(Self {
            vm: Arc::new(Mutex::new(vm)),
            proxy,
            queues,
            logs,
            override_sync,
            telemetry,
            last_render_wire: Vec::new(),
            primed_render_wire: Vec::new(),
            primed_followup_dirty: false,
            last_snapshot: Vec::new(),
            last_emitted_batch: EventBatchBuf::new(),
            cached_demand: CachedTickDemand::Idle,
            last_now_ms: None,
            close_request: false,
            key_outcome: KeyOutcome::Consumed,
            needs_poll_async: true,
            has_drain_emitted,
            emitted_dirty: has_drain_emitted,
            demand_initialized: false,
        })
    }

    /// Returns this guest's 128-bit cryptographic [`OriginId`].
    #[must_use]
    pub fn origin_id(&self) -> &OriginId {
        self.proxy.origin_id()
    }

    /// Borrows this guest's [`OriginPolicyProxy`].
    #[must_use]
    pub fn policy_proxy(&self) -> &Arc<OriginPolicyProxy> {
        &self.proxy
    }

    /// Returns a cloneable, VM-lock-free [`WasmGuestTelemetry`] handle for the host Dev Sheet.
    #[must_use]
    pub fn telemetry(&self) -> WasmGuestTelemetry {
        WasmGuestTelemetry {
            state: Arc::clone(&self.telemetry),
            logs: Arc::clone(&self.logs),
        }
    }

    /// Returns the structured [`GuestTrapState`] if the guest trapped.
    #[must_use]
    pub fn trap_state(&self) -> Option<GuestTrapState> {
        self.vm
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .trapped
            .clone()
    }

    /// Returns `true` if the guest has trapped and been torn down.
    #[must_use]
    pub fn is_trapped(&self) -> bool {
        self.vm
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_trapped()
    }

    /// Snapshots all bounded `nv_host_log` records captured from this guest for the host Dev Sheet.
    #[must_use]
    pub fn log_records(&self) -> Vec<GuestLogRecord> {
        self.logs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot()
    }

    /// Approximate linear memory footprint of the guest VM in bytes.
    #[must_use]
    pub fn memory_bytes(&self) -> usize {
        self.vm
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .memory_bytes()
    }

    /// Remaining `wasmi` fuel from the most recent guest call.
    #[must_use]
    pub fn fuel_remaining(&self) -> u64 {
        self.vm
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .fuel_remaining()
    }

    /// Delivers optional initial props (e.g. `route`) and eagerly renders + sanitizes the first
    /// `NV02` keyframe (`FrameId(1)`) off the UI thread so the first [`RuntimeApp::render_frame`]
    /// on the UI thread returns in O(1) with zero WASM crossings.
    pub fn prime_initial_frame(&mut self, props: Option<NvPropsRef<'_>>) {
        if let Some(p) = props {
            let _ = self.set_props(p);
        }
        let mut vm = self.vm.lock().unwrap_or_else(|e| e.into_inner());
        if vm.is_trapped() {
            return;
        }
        let has_frame = vm.render(FrameId(1));
        if has_frame {
            self.primed_render_wire.clear();
            self.primed_followup_dirty = false;
            core::mem::swap(&mut self.primed_render_wire, &mut vm.render_buf);
        }
        self.emitted_dirty = self.has_drain_emitted;
        if !vm.is_trapped() {
            self.demand_initialized = true;
            Self::refresh_demand(&mut self.cached_demand, self.last_now_ms, &mut vm);
        }
    }

    fn refresh_demand(cached: &mut CachedTickDemand, now_ms: Option<u64>, vm: &mut GuestVm) {
        if let Some(res) = vm.tick(now_ms.unwrap_or(0), 0) {
            *cached = CachedTickDemand::from_guest(res.demand, now_ms);
        } else {
            *cached = CachedTickDemand::Idle;
        }
    }

    /// Records that guest state changed while an already-emitted primed keyframe is still queued
    /// for delivery to the host. We must never discard `primed_render_wire` (doing so would drop
    /// the guest's only `NV02` keyframe and desync the replica store); instead we deliver the
    /// keyframe first and immediately request a follow-up frame for the delta.
    #[inline]
    fn mark_primed_followup(primed_wire: &[u8], followup_dirty: &mut bool) {
        if !primed_wire.is_empty() {
            *followup_dirty = true;
        }
    }
}

impl Drop for WasmGuestApp {
    fn drop(&mut self) {
        self.queues
            .wake_bridge
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        self.override_sync
            .has_overrides
            .store(false, Ordering::Release);
        let mut vm = self.vm.lock().unwrap_or_else(|e| e.into_inner());
        vm.destroy_and_teardown();
    }
}

impl RuntimeApp for WasmGuestApp {
    fn render_frame(&mut self, frame_id: FrameId) -> AppFrame<'_> {
        self.last_render_wire.clear();
        if !self.primed_render_wire.is_empty() {
            core::mem::swap(&mut self.last_render_wire, &mut self.primed_render_wire);
            if self.primed_followup_dirty {
                self.cached_demand = CachedTickDemand::NextFrame;
            }
            return AppFrame::Wire(&self.last_render_wire);
        }
        self.primed_followup_dirty = false;
        let mut vm = self.vm.lock().unwrap_or_else(|e| e.into_inner());
        if vm.is_trapped() {
            return AppFrame::Clean;
        }
        let has_frame = vm.render(frame_id);
        if has_frame {
            core::mem::swap(&mut self.last_render_wire, &mut vm.render_buf);
        }
        self.emitted_dirty = self.has_drain_emitted;
        if !vm.is_trapped() && (has_frame || !self.demand_initialized) {
            self.demand_initialized = true;
            Self::refresh_demand(&mut self.cached_demand, self.last_now_ms, &mut vm);
        }
        if self.last_render_wire.is_empty() {
            AppFrame::Clean
        } else {
            AppFrame::Wire(&self.last_render_wire)
        }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        if events.is_empty() {
            self.close_request = false;
            self.key_outcome = KeyOutcome::Unconsumed;
            return false;
        }
        let mut vm = self.vm.lock().unwrap_or_else(|e| e.into_inner());
        if vm.is_trapped() {
            return false;
        }
        // Grant user-gesture activation ONLY for explicit user-activation events (never passive
        // PointerMove, Focus, Blur, or Resize/Viewport events).
        let has_user_activation = events.iter().any(|ev| {
            matches!(
                ev.interaction(),
                Some(
                    InteractionEvent::Press
                        | InteractionEvent::PointerDown
                        | InteractionEvent::KeyDown
                )
            )
        });
        if has_user_activation {
            self.proxy.set_user_gesture(true);
        }
        let res = vm.dispatch_events(events);
        if has_user_activation {
            self.proxy.set_user_gesture(false);
        }
        self.emitted_dirty = self.has_drain_emitted;
        self.close_request = res.is_close_request();
        self.key_outcome = res.key_outcome();
        let dirty = res.is_dirty();
        if dirty {
            Self::mark_primed_followup(&self.primed_render_wire, &mut self.primed_followup_dirty);
        }
        if !vm.is_trapped() {
            self.demand_initialized = true;
            Self::refresh_demand(&mut self.cached_demand, self.last_now_ms, &mut vm);
        }
        dirty
    }

    fn take_close_request(&mut self) -> bool {
        core::mem::take(&mut self.close_request)
    }

    fn take_key_outcome(&mut self) -> KeyOutcome {
        core::mem::take(&mut self.key_outcome)
    }

    fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
        let mut vm = self.vm.lock().unwrap_or_else(|e| e.into_inner());
        if vm.is_trapped() {
            return;
        }
        let bytes = vm.drain_captures();
        if bytes.is_empty() {
            return;
        }
        let _ = nativeview_abi::decode_pointer_captures_with(bytes, |raw| {
            if let Some(req) = PointerCaptureRequest::from_abi(raw) {
                sink(req);
            }
        });
    }

    fn install_tick_hooks(&mut self, registrar: &NvTickHookRegistrar) {
        // SAFETY: `SurfaceRuntime` passes its registrar for this synchronous call only.
        let mut hooks = unsafe { TickHookRegistrar::from_raw(registrar) };
        let _ = hooks.add(Box::new(DeclarativeMotionTickHook::new()));
        let _ = hooks.add(Box::new(GuestOverridesTickHook::new(
            Arc::clone(&self.vm),
            Arc::clone(&self.override_sync),
        )));
    }

    fn tick(&mut self, now_ms: u64) -> bool {
        self.last_now_ms = Some(now_ms);
        let mut vm = self.vm.lock().unwrap_or_else(|e| e.into_inner());
        if vm.is_trapped() {
            self.cached_demand = CachedTickDemand::Idle;
            return false;
        }
        let Some(res) = vm.tick(now_ms, NV_GUEST_TICK_PHASE_FRAME) else {
            self.cached_demand = CachedTickDemand::Idle;
            return false;
        };
        self.emitted_dirty = self.has_drain_emitted;
        self.demand_initialized = true;
        self.cached_demand = CachedTickDemand::from_guest(res.demand, Some(now_ms));
        if res.dirty {
            Self::mark_primed_followup(&self.primed_render_wire, &mut self.primed_followup_dirty);
        }
        let followup =
            self.primed_render_wire.is_empty() && core::mem::take(&mut self.primed_followup_dirty);
        res.dirty || followup
    }

    #[inline]
    fn tick_demand(&self, now_ms: u64) -> TickDemand {
        if self.primed_followup_dirty {
            return TickDemand::NextFrame;
        }
        self.cached_demand.demand_at(now_ms)
    }

    fn poll_async_work(&mut self) -> bool {
        let has_queue = self.queues.has_pending.swap(false, Ordering::AcqRel);
        let woke = self.queues.wake_pending.swap(false, Ordering::AcqRel);
        if !has_queue && !woke && !self.needs_poll_async {
            return false;
        }
        self.needs_poll_async = false;

        let mut vm = self.vm.lock().unwrap_or_else(|e| e.into_inner());
        if vm.is_trapped() {
            return false;
        }
        let mut dirty = false;

        if has_queue {
            loop {
                let item = self
                    .queues
                    .completions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .pop_front();
                let Some(c) = item else { break };
                dirty |= vm.direct_msg(
                    NV_GUEST_DIRECT_MSG_COMPLETION,
                    c.req_id,
                    c.status,
                    0,
                    &c.payload,
                );
                if vm.is_trapped() {
                    return false;
                }
            }
            loop {
                let item = self
                    .queues
                    .events
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .pop_front();
                let Some(ev) = item else { break };
                dirty |= vm.direct_msg(
                    NV_GUEST_DIRECT_MSG_EVENT,
                    u64::from(ev.service_id.0),
                    ev.event_id as i32,
                    ev.flags,
                    &ev.payload,
                );
                if vm.is_trapped() {
                    return false;
                }
            }
        }

        let now_ms = self.last_now_ms;
        if let Some(res) = vm.tick(now_ms.unwrap_or(0), NV_GUEST_TICK_PHASE_POLL_ASYNC) {
            self.emitted_dirty = self.has_drain_emitted;
            self.demand_initialized = true;
            self.cached_demand = CachedTickDemand::from_guest(res.demand, now_ms);
            dirty |= res.dirty;
        } else {
            self.cached_demand = CachedTickDemand::Idle;
        }
        if dirty {
            Self::mark_primed_followup(&self.primed_render_wire, &mut self.primed_followup_dirty);
        }
        let followup =
            self.primed_render_wire.is_empty() && core::mem::take(&mut self.primed_followup_dirty);
        dirty || followup
    }

    fn install_wake_bridge(&mut self, wake: Arc<WakeBridge>) -> bool {
        *self
            .queues
            .wake_bridge
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(wake);
        self.queues.wake_pending.load(Ordering::Acquire)
            || self.queues.has_pending.load(Ordering::Acquire)
    }

    fn set_props(&mut self, props: NvPropsRef<'_>) -> Result<bool, CapabilityUnsupported> {
        let mut bw = BinWriter::new();
        bw.map(|m| {
            for (k, v) in props.iter() {
                encode_bin_value(v, m.key(k));
            }
        });
        let encoded = bw.finish().map_err(|_| CapabilityUnsupported)?;
        let mut vm = self.vm.lock().unwrap_or_else(|e| e.into_inner());
        let dirty = vm.set_props(NV_GUEST_PROPS_BIN_MAP, 0, &encoded);
        if dirty {
            Self::mark_primed_followup(&self.primed_render_wire, &mut self.primed_followup_dirty);
        }
        self.emitted_dirty = self.has_drain_emitted;
        if !vm.is_trapped() {
            self.demand_initialized = true;
            Self::refresh_demand(&mut self.cached_demand, self.last_now_ms, &mut vm);
        }
        Ok(dirty)
    }

    fn drain_emitted_events(&mut self) -> Result<ValidatedEvents<'_>, CapabilityUnsupported> {
        if !self.has_drain_emitted {
            return Err(CapabilityUnsupported);
        }
        if !self.emitted_dirty {
            return Ok(ValidatedEvents::EMPTY);
        }
        self.emitted_dirty = false;
        let mut vm = self.vm.lock().unwrap_or_else(|e| e.into_inner());
        let Some(bytes) = vm.drain_emitted() else {
            return Err(CapabilityUnsupported);
        };
        if bytes.is_empty() {
            self.last_emitted_batch.clear();
            return Ok(ValidatedEvents::EMPTY);
        }
        match EventBatchBuf::decode_wire(bytes) {
            Ok(batch) => {
                self.last_emitted_batch = batch;
                Ok(self.last_emitted_batch.as_validated())
            }
            Err(_) => {
                self.last_emitted_batch.clear();
                Ok(ValidatedEvents::EMPTY)
            }
        }
    }

    fn supports_state(&self) -> bool {
        true
    }

    fn snapshot_state(&mut self) -> Result<&[u8], CapabilityUnsupported> {
        self.last_snapshot.clear();
        let mut vm = self.vm.lock().unwrap_or_else(|e| e.into_inner());
        let has_snapshot = !vm.snapshot().is_empty();
        if has_snapshot {
            core::mem::swap(&mut self.last_snapshot, &mut vm.snapshot_buf);
        }
        Ok(&self.last_snapshot)
    }

    fn restore_state(&mut self, state: &[u8]) -> Result<(), CapabilityUnsupported> {
        Self::mark_primed_followup(&self.primed_render_wire, &mut self.primed_followup_dirty);
        let mut vm = self.vm.lock().unwrap_or_else(|e| e.into_inner());
        let _ = vm.set_props(NV_GUEST_PROPS_RESTORE_STATE, 0, state);
        self.emitted_dirty = self.has_drain_emitted;
        if !vm.is_trapped() {
            self.demand_initialized = true;
            Self::refresh_demand(&mut self.cached_demand, self.last_now_ms, &mut vm);
        }
        Ok(())
    }

    fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        let mut vm = self.vm.lock().unwrap_or_else(|e| e.into_inner());
        vm.set_host_callbacks(callbacks);
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        if batch.is_empty() {
            return false;
        }
        let mut vm = self.vm.lock().unwrap_or_else(|e| e.into_inner());
        let dirty = vm.direct_msg(NV_GUEST_DIRECT_MSG_HOST_BATCH, 0, 0, 0, batch);
        if dirty {
            Self::mark_primed_followup(&self.primed_render_wire, &mut self.primed_followup_dirty);
        }
        self.emitted_dirty = self.has_drain_emitted;
        if !vm.is_trapped() {
            self.demand_initialized = true;
            Self::refresh_demand(&mut self.cached_demand, self.last_now_ms, &mut vm);
        }
        dirty
    }

    fn bind_direct_host(&mut self, _env: Option<NvDirectHostEnv>) {}

    fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        let mut vm = self.vm.lock().unwrap_or_else(|e| e.into_inner());
        let dirty = vm.direct_msg(
            NV_GUEST_DIRECT_MSG_COMPLETION,
            local_req_id,
            status,
            0,
            payload,
        );
        if dirty {
            Self::mark_primed_followup(&self.primed_render_wire, &mut self.primed_followup_dirty);
        }
        self.emitted_dirty = self.has_drain_emitted;
        if !vm.is_trapped() {
            self.demand_initialized = true;
            Self::refresh_demand(&mut self.cached_demand, self.last_now_ms, &mut vm);
        }
        dirty
    }

    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        let Some(filtered) = self
            .proxy
            .filter_event(service_id, event_id, flags, payload)
        else {
            return false;
        };
        let mut vm = self.vm.lock().unwrap_or_else(|e| e.into_inner());
        let dirty = vm.direct_msg(
            NV_GUEST_DIRECT_MSG_EVENT,
            u64::from(service_id.0),
            event_id as i32,
            flags,
            &filtered,
        );
        if dirty {
            Self::mark_primed_followup(&self.primed_render_wire, &mut self.primed_followup_dirty);
        }
        self.emitted_dirty = self.has_drain_emitted;
        if !vm.is_trapped() {
            self.demand_initialized = true;
            Self::refresh_demand(&mut self.cached_demand, self.last_now_ms, &mut vm);
        }
        dirty
    }

    fn set_color_scheme(&mut self, scheme: ColorScheme) -> bool {
        let mut vm = self.vm.lock().unwrap_or_else(|e| e.into_inner());
        let dirty = vm.set_props(
            NV_GUEST_PROPS_COLOR_SCHEME,
            u32::from(scheme as u8),
            &[],
        );
        if dirty {
            Self::mark_primed_followup(&self.primed_render_wire, &mut self.primed_followup_dirty);
        }
        self.emitted_dirty = self.has_drain_emitted;
        if !vm.is_trapped() {
            self.demand_initialized = true;
            Self::refresh_demand(&mut self.cached_demand, self.last_now_ms, &mut vm);
        }
        dirty
    }
}
