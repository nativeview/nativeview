//! Sandboxed [`WasmGuestApp`] implementing [`RuntimeApp`] over `wasmi` 2.0.x / Apple JSC with
//! fuel metering, `StoreLimits` memory/table caps, `OriginPolicyProxy`, `NV02` sanitization,
//! host `DeclarativeMotionTickHook` + non-blocking `GuestOverridesTickHook`, optional dedicated
//! guest worker thread (`nv-guest-worker`), and unconditional trap teardown.

mod backend;
mod calls;
mod config;
mod hooks;
mod host_core;
mod inline;
mod loader;
#[cfg(any(
    feature = "engine-wasmi",
    feature = "engine-wasmtime",
    all(
        feature = "engine-jsc",
        target_vendor = "apple",
        not(target_os = "watchos")
    )
))]
mod module_cache;
mod ops;
mod queues;
mod sandbox;
#[cfg(any(feature = "engine-wasmi", feature = "engine-wasmtime"))]
mod store_backend;
mod telemetry;
mod worker;
#[cfg(all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos")))]
pub(crate) mod jsc;
#[cfg(feature = "engine-wasmi")]
mod wasmi;
#[cfg(feature = "engine-wasmtime")]
mod wasmtime;

pub use backend::GuestEngineKind;
pub use config::{GuestExecutionMode, WasmGuestConfig};
pub use sandbox::{
    validate_guest_artifact, WasmGuestLimits, DEFAULT_CALL_FUEL, DEFAULT_CREATE_FUEL,
    DEFAULT_MAX_MEMORY_BYTES, DEFAULT_MAX_TABLE_ELEMENTS, MAX_CONFIGURABLE_MEMORY_BYTES,
};
pub use telemetry::WasmGuestTelemetry;

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    ColorScheme, EventBatchBuf, FrameId, HostServiceId, KeyOutcome, NvDirectHostEnv,
    NvHostCallbacks, NvPropsRef, NvTickHookRegistrar, ValidatedEvents,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::tracker::PointerCaptureRequest;
use nativeview_engine::{AppFrame, CapabilityUnsupported, RuntimeApp, TickHookRegistrar, WakeBridge};
use nativeview_motion::DeclarativeMotionTickHook;

use crate::error::{GuestLoadError, GuestLogBuffer, GuestLogRecord, GuestTrapState};
use crate::policy::{OriginId, OriginPolicyProxy};
use crate::sanitize::Nv02Sanitizer;

use backend::GuestBackend;
use calls::GuestVm;
use hooks::{GuestOverridesTickHook, OverrideSyncState};
use inline::InlineGuestRunner;
use queues::GuestAsyncQueues;
use telemetry::GuestTelemetryState;
use worker::{DedicatedGuestWorker, WorkerInitParams};

enum GuestRunnerInner {
    Inline(Box<InlineGuestRunner>),
    Dedicated(DedicatedGuestWorker),
}

/// Sandboxed `wasmi` 2.0.x / Apple JSC guest application implementing [`RuntimeApp`] for `SurfaceRuntime`.
pub struct WasmGuestApp {
    inner: GuestRunnerInner,
    proxy: Arc<OriginPolicyProxy>,
    queues: Arc<GuestAsyncQueues>,
    logs: Arc<Mutex<GuestLogBuffer>>,
    override_sync: Arc<OverrideSyncState>,
    telemetry: Arc<GuestTelemetryState>,
    last_render_wire: Vec<u8>,
    last_snapshot: Vec<u8>,
    last_emitted_batch: EventBatchBuf,
    has_drain_emitted: bool,
}

impl WasmGuestApp {
    /// Compiles, validates `nv_guest_abi_info`, and instantiates `wasm_bytes` inside a
    /// fuel- and memory-bounded `wasmi` / JSC sandbox.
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

        let platform_os = u32::from(config.platform_os as u8);
        let platform_kind = u32::from(config.platform_kind as u8);
        let color_scheme = u32::from(ColorScheme::opt_to_u8(Some(config.color_scheme)));

        let (inner, has_drain_emitted) = match config.execution_mode {
            GuestExecutionMode::Inline => {
                let vm = GuestVm::instantiate(
                    config.engine,
                    wasm_bytes,
                    config.surface_id,
                    platform_os,
                    platform_kind,
                    color_scheme,
                    config.dpr,
                    config.limits,
                    sanitizer,
                    Arc::clone(&proxy),
                    Arc::clone(&queues),
                    Arc::clone(&logs),
                    Arc::clone(&override_sync),
                    Arc::clone(&telemetry),
                    None,
                    config.cache_dir.as_deref(),
                )?;
                let has_drain_emitted = vm.backend.has_drain_emitted();
                (
                    GuestRunnerInner::Inline(InlineGuestRunner::new_boxed(
                        vm,
                        has_drain_emitted,
                    )),
                    has_drain_emitted,
                )
            }
            GuestExecutionMode::DedicatedThread => {
                let (worker, has_drain_emitted) = DedicatedGuestWorker::spawn(WorkerInitParams {
                    engine: config.engine,
                    wasm_bytes: wasm_bytes.to_vec(),
                    surface_id: config.surface_id,
                    platform_os,
                    platform_kind,
                    color_scheme,
                    dpr: config.dpr,
                    limits: config.limits,
                    sanitizer,
                    proxy: Arc::clone(&proxy),
                    queues: Arc::clone(&queues),
                    logs: Arc::clone(&logs),
                    override_sync: Arc::clone(&override_sync),
                    telemetry: Arc::clone(&telemetry),
                    cache_dir: config.cache_dir,
                })?;
                (GuestRunnerInner::Dedicated(worker), has_drain_emitted)
            }
        };

        Ok(Self {
            inner,
            proxy,
            queues,
            logs,
            override_sync,
            telemetry,
            last_render_wire: Vec::new(),
            last_snapshot: Vec::new(),
            last_emitted_batch: EventBatchBuf::new(),
            has_drain_emitted,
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
        match &self.inner {
            GuestRunnerInner::Inline(r) => r.vm.trapped.clone(),
            GuestRunnerInner::Dedicated(_) => self
                .telemetry
                .trapped
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        }
    }

    /// Returns `true` if the guest has trapped and been torn down.
    #[must_use]
    pub fn is_trapped(&self) -> bool {
        match &self.inner {
            GuestRunnerInner::Inline(r) => r.vm.is_trapped(),
            GuestRunnerInner::Dedicated(_) => self
                .telemetry
                .trapped
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some(),
        }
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
        match &self.inner {
            GuestRunnerInner::Inline(r) => r.vm.memory_bytes(),
            GuestRunnerInner::Dedicated(_) => self.telemetry.memory_bytes.load(Ordering::Acquire),
        }
    }

    /// Remaining `wasmi` fuel from the most recent guest call.
    #[must_use]
    pub fn fuel_remaining(&self) -> u64 {
        match &self.inner {
            GuestRunnerInner::Inline(r) => r.vm.fuel_remaining(),
            GuestRunnerInner::Dedicated(_) => self.telemetry.fuel_remaining.load(Ordering::Acquire),
        }
    }

    /// Borrows the most recently rendered `NV02` wire buffer (zero-copy).
    #[inline]
    pub(crate) fn last_render_wire(&self) -> &[u8] {
        &self.last_render_wire
    }

    /// Delivers optional initial props (e.g. `route`) and eagerly renders + sanitizes the first
    /// `NV02` keyframe (`FrameId(1)`) off the UI thread so the first [`RuntimeApp::render_frame`]
    /// on the UI thread returns in O(1) with zero WASM crossings.
    pub fn prime_initial_frame(&mut self, props: Option<NvPropsRef<'_>>) {
        match &mut self.inner {
            GuestRunnerInner::Dedicated(worker) => worker.prime_initial_frame(props),
            GuestRunnerInner::Inline(r) => r.prime_initial_frame(props, self.has_drain_emitted),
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
        self.override_sync.clear_if_active();
        if let GuestRunnerInner::Inline(r) = &mut self.inner {
            r.vm.destroy_and_teardown();
        }
    }
}

impl RuntimeApp for WasmGuestApp {
    fn render_frame(&mut self, frame_id: FrameId) -> AppFrame<'_> {
        self.last_render_wire.clear();
        let has_frame = match &mut self.inner {
            GuestRunnerInner::Dedicated(worker) => worker.render_frame(&mut self.last_render_wire),
            GuestRunnerInner::Inline(r) => {
                r.render_frame(frame_id, &mut self.last_render_wire, self.has_drain_emitted)
            }
        };
        if has_frame {
            AppFrame::Wire(&self.last_render_wire)
        } else {
            AppFrame::Clean
        }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        match &mut self.inner {
            GuestRunnerInner::Dedicated(worker) => worker.dispatch_events(events),
            GuestRunnerInner::Inline(r) => {
                r.dispatch_events(events, &self.proxy, self.has_drain_emitted)
            }
        }
    }

    fn take_close_request(&mut self) -> bool {
        match &mut self.inner {
            GuestRunnerInner::Dedicated(worker) => worker.take_close_request(),
            GuestRunnerInner::Inline(r) => r.take_close_request(),
        }
    }

    fn take_key_outcome(&mut self) -> KeyOutcome {
        match &mut self.inner {
            GuestRunnerInner::Dedicated(worker) => worker.take_key_outcome(),
            GuestRunnerInner::Inline(r) => r.take_key_outcome(),
        }
    }

    fn take_default_prevented(&mut self) -> bool {
        match &mut self.inner {
            GuestRunnerInner::Dedicated(worker) => worker.take_default_prevented(),
            GuestRunnerInner::Inline(r) => r.take_default_prevented(),
        }
    }

    fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
        match &mut self.inner {
            GuestRunnerInner::Dedicated(worker) => worker.drain_pointer_capture_requests(sink),
            GuestRunnerInner::Inline(r) => r.drain_pointer_capture_requests(sink),
        }
    }

    fn install_tick_hooks(&mut self, registrar: &NvTickHookRegistrar) {
        // SAFETY: `SurfaceRuntime` passes its registrar for this synchronous call only.
        let mut hooks = unsafe { TickHookRegistrar::from_raw(registrar) };
        let _ = hooks.add(Box::new(DeclarativeMotionTickHook::new()));
        let _ = hooks.add(Box::new(GuestOverridesTickHook::new(Arc::clone(
            &self.override_sync,
        ))));
    }

    fn tick(&mut self, now_ms: u64) -> bool {
        match &mut self.inner {
            GuestRunnerInner::Dedicated(worker) => worker.tick(now_ms),
            GuestRunnerInner::Inline(r) => r.tick(now_ms, self.has_drain_emitted),
        }
    }

    #[inline]
    fn tick_demand(&self, now_ms: u64) -> TickDemand {
        match &self.inner {
            GuestRunnerInner::Dedicated(worker) => worker.tick_demand(now_ms),
            GuestRunnerInner::Inline(r) => r.tick_demand(now_ms),
        }
    }

    fn poll_async_work(&mut self) -> bool {
        match &mut self.inner {
            GuestRunnerInner::Dedicated(worker) => worker.poll_async_work(),
            GuestRunnerInner::Inline(r) => r.poll_async_work(&self.queues, self.has_drain_emitted),
        }
    }

    fn install_wake_bridge(&mut self, wake: Arc<WakeBridge>) -> bool {
        match &mut self.inner {
            GuestRunnerInner::Dedicated(worker) => worker.install_wake_bridge(wake),
            GuestRunnerInner::Inline(_) => {
                *self
                    .queues
                    .wake_bridge
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = Some(wake);
                self.queues.wake_pending.load(Ordering::Acquire)
                    || self.queues.has_pending.load(Ordering::Acquire)
            }
        }
    }

    fn set_props(&mut self, props: NvPropsRef<'_>) -> Result<bool, CapabilityUnsupported> {
        match &mut self.inner {
            GuestRunnerInner::Dedicated(worker) => worker.set_props(props),
            GuestRunnerInner::Inline(r) => r.set_props(props, self.has_drain_emitted),
        }
    }

    fn drain_emitted_events(&mut self) -> Result<ValidatedEvents<'_>, CapabilityUnsupported> {
        if !self.has_drain_emitted {
            return Err(CapabilityUnsupported);
        }
        let has_events = match &mut self.inner {
            GuestRunnerInner::Dedicated(worker) => {
                worker.drain_emitted_events(&mut self.last_emitted_batch)
            }
            GuestRunnerInner::Inline(r) => r.drain_emitted_events(&mut self.last_emitted_batch)?,
        };
        if has_events {
            Ok(self.last_emitted_batch.as_validated())
        } else {
            Ok(ValidatedEvents::EMPTY)
        }
    }

    fn supports_state(&self) -> bool {
        true
    }

    fn snapshot_state(&mut self) -> Result<&[u8], CapabilityUnsupported> {
        self.last_snapshot.clear();
        match &mut self.inner {
            GuestRunnerInner::Dedicated(worker) => worker.snapshot_state(&mut self.last_snapshot),
            GuestRunnerInner::Inline(r) => r.snapshot_state(&mut self.last_snapshot),
        }
        Ok(&self.last_snapshot)
    }

    fn restore_state(&mut self, state: &[u8]) -> Result<(), CapabilityUnsupported> {
        match &mut self.inner {
            GuestRunnerInner::Dedicated(worker) => worker.restore_state(state),
            GuestRunnerInner::Inline(r) => r.restore_state(state, self.has_drain_emitted),
        }
        Ok(())
    }

    fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        match &mut self.inner {
            GuestRunnerInner::Dedicated(worker) => worker.bind_host(callbacks),
            GuestRunnerInner::Inline(r) => r.bind_host(callbacks),
        }
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        match &mut self.inner {
            GuestRunnerInner::Dedicated(worker) => worker.dispatch_host_events(batch),
            GuestRunnerInner::Inline(r) => r.dispatch_host_events(batch, self.has_drain_emitted),
        }
    }

    fn bind_direct_host(&mut self, _env: Option<NvDirectHostEnv>) {}

    fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        match &mut self.inner {
            GuestRunnerInner::Dedicated(worker) => {
                worker.dispatch_direct_completion(local_req_id, status, payload)
            }
            GuestRunnerInner::Inline(r) => {
                r.dispatch_direct_completion(local_req_id, status, payload, self.has_drain_emitted)
            }
        }
    }

    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        match &mut self.inner {
            GuestRunnerInner::Dedicated(worker) => {
                worker.dispatch_direct_event(service_id, event_id, flags, payload)
            }
            GuestRunnerInner::Inline(r) => r.dispatch_direct_event(
                &self.proxy,
                service_id,
                event_id,
                flags,
                payload,
                self.has_drain_emitted,
            ),
        }
    }

    fn set_color_scheme(&mut self, scheme: ColorScheme) -> bool {
        match &mut self.inner {
            GuestRunnerInner::Dedicated(worker) => worker.set_color_scheme(scheme),
            GuestRunnerInner::Inline(r) => r.set_color_scheme(scheme, self.has_drain_emitted),
        }
    }
}
