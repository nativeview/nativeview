//! Dedicated OS worker thread (`nv-guest-worker`) owning `GuestVm` outright for
//! [`super::GuestExecutionMode::DedicatedThread`], so WASM execution, `Nv02Sanitizer`, and
//! `collect_overrides` never block the UI / `SurfaceRuntime` owner thread.

mod actor;
mod mailbox;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, TryLockError};
use std::thread::JoinHandle;
use std::time::Duration;

use nativeview_abi::{
    encode_bin_value, BinWriter, ColorScheme, EventBatchBuf, HostServiceId, InteractionEvent,
    KeyOutcome, NvBufferSlice, NvHostCallbacks, NvPropsRef, ValidatedEvents,
    METHOD_WINDOW_SET_INSPECTOR, SERVICE_WINDOW,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::tracker::PointerCaptureRequest;
use nativeview_engine::{CapabilityUnsupported, WakeBridge};

use crate::error::{GuestLoadError, GuestLogBuffer};
use crate::policy::OriginPolicyProxy;
use crate::sanitize::Nv02Sanitizer;

use super::backend::GuestEngineKind;
use super::hooks::OverrideSyncState;
use super::queues::GuestAsyncQueues;
use super::telemetry::GuestTelemetryState;
use super::WasmGuestLimits;
use mailbox::{CoalesceKind, WorkerCmd, WorkerShared};

const KEYDOWN_SYNC_WAIT: Duration = Duration::from_millis(3);
const SNAPSHOT_TIMEOUT: Duration = Duration::from_millis(500);

pub(crate) struct WorkerInitParams {
    pub(crate) engine: GuestEngineKind,
    pub(crate) wasm_bytes: Vec<u8>,
    pub(crate) surface_id: nativeview_abi::SurfaceId,
    pub(crate) platform_os: u32,
    pub(crate) platform_kind: u32,
    pub(crate) color_scheme: u32,
    pub(crate) dpr: f32,
    pub(crate) limits: WasmGuestLimits,
    pub(crate) sanitizer: Nv02Sanitizer,
    pub(crate) proxy: Arc<OriginPolicyProxy>,
    pub(crate) queues: Arc<GuestAsyncQueues>,
    pub(crate) logs: Arc<Mutex<GuestLogBuffer>>,
    pub(crate) override_sync: Arc<OverrideSyncState>,
    pub(crate) telemetry: Arc<GuestTelemetryState>,
    pub(crate) cache_dir: Option<PathBuf>,
}

/// UI-thread handle to the dedicated `nv-guest-worker` OS thread.
pub(crate) struct DedicatedGuestWorker {
    shared: Arc<WorkerShared>,
    queues: Arc<GuestAsyncQueues>,
    proxy: Arc<OriginPolicyProxy>,
    handle: Option<JoinHandle<()>>,
    host_callbacks: Option<NvHostCallbacks>,
    initial_render_requested: bool,
    close_request: bool,
    key_outcome: KeyOutcome,
    ev_wire_scratch: Vec<u8>,
    ev_batch_scratch: EventBatchBuf,
}

impl DedicatedGuestWorker {
    pub(crate) fn spawn(params: WorkerInitParams) -> Result<(Self, bool), GuestLoadError> {
        let shared = Arc::new(WorkerShared::new());
        let queues = Arc::clone(&params.queues);
        let proxy = Arc::clone(&params.proxy);

        // Route `GuestAsyncQueues` wakes directly to the worker thread instead of waking the UI
        // thread before the worker has drained completions and rendered the next NV02 frame.
        let shared_for_waker = Arc::clone(&shared);
        queues.set_worker_waker(Some(Arc::new(move || {
            shared_for_waker.signal_poll_async();
        })));

        let (init_tx, init_rx) = mpsc::sync_channel::<Result<bool, GuestLoadError>>(1);
        let shared_for_thread = Arc::clone(&shared);

        let handle = std::thread::Builder::new()
            .name("nv-guest-worker".into())
            .spawn(move || {
                actor::run_worker_thread(params, shared_for_thread, init_tx);
            })
            .map_err(|e| {
                queues.set_worker_waker(None);
                GuestLoadError::InvalidConfig(format!("failed to spawn nv-guest-worker: {e}"))
            })?;

        let init_res = init_rx.recv().unwrap_or_else(|_| {
            Err(GuestLoadError::InvalidConfig(
                "nv-guest-worker terminated during instantiation".into(),
            ))
        });

        match init_res {
            Ok(has_drain_emitted) => Ok((
                Self {
                    shared,
                    queues,
                    proxy,
                    handle: Some(handle),
                    host_callbacks: None,
                    initial_render_requested: false,
                    close_request: false,
                    key_outcome: KeyOutcome::Consumed,
                    ev_wire_scratch: Vec::new(),
                    ev_batch_scratch: EventBatchBuf::new(),
                },
                has_drain_emitted,
            )),
            Err(err) => {
                queues.set_worker_waker(None);
                let _ = handle.join();
                Err(err)
            }
        }
    }

    pub(crate) fn prime_initial_frame(&mut self, props: Option<NvPropsRef<'_>>) {
        let props_bin = props.and_then(|p| {
            let mut bw = BinWriter::new();
            bw.map(|m| {
                for (k, v) in p.iter() {
                    encode_bin_value(v, m.key(k));
                }
            });
            bw.finish().ok()
        });
        self.initial_render_requested = true;
        let (tx, rx) = mpsc::sync_channel(1);
        self.shared.enqueue(WorkerCmd::PrimeInitialFrame {
            props_bin,
            done: tx,
        });
        let _ = rx.recv();
    }

    pub(crate) fn render_frame(&mut self, out_wire: &mut Vec<u8>) -> bool {
        self.drain_deferred_inspector_calls();
        if !self.initial_render_requested {
            self.initial_render_requested = true;
            self.shared.enqueue(WorkerCmd::RenderInitial);
        }
        let mut out = self.shared.output.lock().unwrap_or_else(|e| e.into_inner());
        let frame = out.ready_frames.pop_front();
        self.shared
            .has_ready_output
            .store(out.has_pending_ui_work(), Ordering::Release);
        drop(out);
        if let Some(wire) = frame {
            *out_wire = wire;
            true
        } else {
            false
        }
    }

    pub(crate) fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        if events.is_empty() {
            self.close_request = false;
            self.key_outcome = KeyOutcome::Unconsumed;
            return false;
        }
        let mut has_user_activation = false;
        let mut has_key_down = false;
        let mut all_pointer_move = true;
        let mut scroll_target: Option<nativeview_abi::NodeId> = None;
        let mut all_scroll = true;
        for ev in events.iter() {
            match ev.interaction() {
                Some(
                    InteractionEvent::Press
                    | InteractionEvent::PointerDown
                    | InteractionEvent::KeyDown,
                ) => {
                    has_user_activation = true;
                    all_pointer_move = false;
                    all_scroll = false;
                    if matches!(ev.interaction(), Some(InteractionEvent::KeyDown)) {
                        has_key_down = true;
                    }
                }
                Some(InteractionEvent::PointerMove) => all_scroll = false,
                _ if matches!(ev.scroll_event(), Some(nativeview_abi::ScrollEvent::Scroll)) => {
                    all_pointer_move = false;
                    let target = ev.node();
                    match scroll_target {
                        None => scroll_target = Some(target),
                        Some(prev) if prev == target => {}
                        Some(_) => all_scroll = false,
                    }
                }
                _ => {
                    all_pointer_move = false;
                    all_scroll = false;
                }
            }
        }
        let coalesce_kind = if has_key_down {
            CoalesceKind::None
        } else if all_pointer_move {
            CoalesceKind::PointerMove
        } else if all_scroll {
            scroll_target.map_or(CoalesceKind::None, CoalesceKind::Scroll)
        } else {
            CoalesceKind::None
        };

        self.ev_wire_scratch.clear();
        self.ev_batch_scratch.clear();
        self.ev_batch_scratch.extend_from_validated(events);
        if self
            .ev_batch_scratch
            .try_encode_wire(&mut self.ev_wire_scratch)
            .is_err()
        {
            self.close_request = false;
            self.key_outcome = KeyOutcome::Unconsumed;
            return false;
        }
        let wire_bytes = self.ev_wire_scratch.clone();

        if has_key_down {
            let (tx, rx) = mpsc::sync_channel(1);
            let timed_out = Arc::new(AtomicBool::new(false));
            self.shared.enqueue(WorkerCmd::Dispatch {
                wire_bytes,
                has_user_activation,
                coalesce_kind: CoalesceKind::None,
                reply: Some((tx, Arc::clone(&timed_out))),
            });
            match rx.recv_timeout(KEYDOWN_SYNC_WAIT) {
                Ok(reply) => {
                    self.close_request = reply.close_request;
                    self.key_outcome = reply.key_outcome;
                    reply.dirty || self.shared.has_ready_output.load(Ordering::Acquire)
                }
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                    timed_out.store(true, Ordering::Release);
                    if let Ok(reply) = rx.try_recv() {
                        self.close_request = reply.close_request;
                        self.key_outcome = reply.key_outcome;
                        return reply.dirty || self.shared.has_ready_output.load(Ordering::Acquire);
                    }
                    self.close_request = false;
                    self.key_outcome = KeyOutcome::Unconsumed;
                    self.shared.has_ready_output.load(Ordering::Acquire)
                }
            }
        } else {
            self.close_request = false;
            self.key_outcome = KeyOutcome::Unconsumed;
            self.shared.enqueue(WorkerCmd::Dispatch {
                wire_bytes,
                has_user_activation,
                coalesce_kind,
                reply: None,
            });
            self.shared.has_ready_output.load(Ordering::Acquire)
        }
    }

    pub(crate) fn take_close_request(&mut self) -> bool {
        let local = core::mem::take(&mut self.close_request);
        let mut out = self.shared.output.lock().unwrap_or_else(|e| e.into_inner());
        let async_req = core::mem::take(&mut out.pending_close_request);
        self.shared
            .has_ready_output
            .store(out.has_pending_ui_work(), Ordering::Release);
        local || async_req
    }

    pub(crate) fn take_key_outcome(&mut self) -> KeyOutcome {
        core::mem::take(&mut self.key_outcome)
    }

    pub(crate) fn drain_pointer_capture_requests(
        &mut self,
        sink: &mut dyn FnMut(PointerCaptureRequest),
    ) {
        let mut out = self.shared.output.lock().unwrap_or_else(|e| e.into_inner());
        if out.pending_captures.is_empty() {
            return;
        }
        let drained = core::mem::take(&mut out.pending_captures);
        self.shared
            .has_ready_output
            .store(out.has_pending_ui_work(), Ordering::Release);
        drop(out);
        for req in drained {
            sink(req);
        }
    }

    pub(crate) fn tick(&mut self, now_ms: u64) -> bool {
        self.shared.enqueue_tick(now_ms);
        self.shared.has_ready_output.load(Ordering::Acquire)
    }

    pub(crate) fn tick_demand(&self, now_ms: u64) -> TickDemand {
        if self.shared.has_ready_output.load(Ordering::Acquire) {
            return TickDemand::NextFrame;
        }
        match self.shared.output.try_lock() {
            Ok(out) => out.cached_demand.demand_at(now_ms),
            Err(TryLockError::WouldBlock) => TickDemand::NextFrame,
            Err(TryLockError::Poisoned(p)) => p.into_inner().cached_demand.demand_at(now_ms),
        }
    }

    pub(crate) fn poll_async_work(&mut self) -> bool {
        self.drain_deferred_inspector_calls();
        self.shared.has_ready_output.load(Ordering::Acquire)
    }

    pub(crate) fn install_wake_bridge(&mut self, wake: Arc<WakeBridge>) -> bool {
        *self
            .shared
            .wake_bridge
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(wake);
        self.shared.has_ready_output.load(Ordering::Acquire)
    }

    pub(crate) fn set_props(&mut self, props: NvPropsRef<'_>) -> Result<bool, CapabilityUnsupported> {
        let mut bw = BinWriter::new();
        bw.map(|m| {
            for (k, v) in props.iter() {
                encode_bin_value(v, m.key(k));
            }
        });
        let encoded = bw.finish().map_err(|_| CapabilityUnsupported)?;
        self.shared.enqueue(WorkerCmd::SetProps { encoded });
        Ok(self.shared.has_ready_output.load(Ordering::Acquire))
    }

    pub(crate) fn drain_emitted_events(&mut self, batch_out: &mut EventBatchBuf) -> bool {
        let bytes = self
            .shared
            .output
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending_emitted
            .pop_front();
        let Some(bytes) = bytes else {
            batch_out.clear();
            return false;
        };
        if bytes.is_empty() {
            batch_out.clear();
            return false;
        }
        match EventBatchBuf::decode_wire(&bytes) {
            Ok(batch) => {
                *batch_out = batch;
                true
            }
            Err(_) => {
                batch_out.clear();
                false
            }
        }
    }

    pub(crate) fn snapshot_state(&mut self, out: &mut Vec<u8>) {
        out.clear();
        let (tx, rx) = mpsc::sync_channel(1);
        self.shared.enqueue(WorkerCmd::Snapshot { reply: tx });
        if let Ok(bytes) = rx.recv_timeout(SNAPSHOT_TIMEOUT) {
            *out = bytes;
        }
    }

    pub(crate) fn restore_state(&mut self, state: &[u8]) {
        self.shared.enqueue(WorkerCmd::RestoreState {
            state: state.to_vec(),
        });
    }

    pub(crate) fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        self.host_callbacks = callbacks;
    }

    pub(crate) fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        if batch.is_empty() {
            return false;
        }
        self.shared.enqueue(WorkerCmd::DispatchHostEvents {
            batch: batch.to_vec(),
        });
        self.shared.has_ready_output.load(Ordering::Acquire)
    }

    pub(crate) fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        self.shared.enqueue(WorkerCmd::DispatchDirectCompletion {
            local_req_id,
            status,
            payload: payload.to_vec(),
        });
        self.shared.has_ready_output.load(Ordering::Acquire)
    }

    pub(crate) fn dispatch_direct_event(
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
        self.shared.enqueue(WorkerCmd::DispatchDirectEvent {
            service_id,
            event_id,
            flags,
            payload: filtered.into_owned(),
        });
        self.shared.has_ready_output.load(Ordering::Acquire)
    }

    pub(crate) fn set_color_scheme(&mut self, scheme: ColorScheme) -> bool {
        self.shared.enqueue(WorkerCmd::SetColorScheme { scheme });
        self.shared.has_ready_output.load(Ordering::Acquire)
    }

    fn drain_deferred_inspector_calls(&mut self) {
        let mut q = self
            .shared
            .deferred_inspector_calls
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if q.is_empty() {
            return;
        }
        let pending: Vec<(u64, Vec<u8>)> = q.drain(..).collect();
        drop(q);
        let Some(cb) = self.host_callbacks else {
            return;
        };
        let Some(invoke) = cb.invoke else {
            return;
        };
        for (request_id, req) in pending {
            let mut out_len: usize = 0;
            // SAFETY: `cb` was bound by `SurfaceRuntime` for the lifetime of this app on the owner thread.
            let _ = unsafe {
                invoke(
                    cb.host_ctx,
                    SERVICE_WINDOW,
                    METHOD_WINDOW_SET_INSPECTOR,
                    request_id,
                    NvBufferSlice::from_slice(&req),
                    core::ptr::null_mut(),
                    0,
                    &raw mut out_len,
                )
            };
        }
    }
}

impl Drop for DedicatedGuestWorker {
    fn drop(&mut self) {
        self.queues.set_worker_waker(None);
        self.host_callbacks = None;
        self.shared
            .wake_bridge
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        {
            let mut mb = self
                .shared
                .mailbox
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            mb.shutdown = true;
            mb.queue.clear();
            mb.pending_tick = None;
            mb.poll_async = false;
        }
        self.shared.condvar.notify_all();
        // Detach the worker thread instead of blocking the UI thread on `join()`.
        // All state shared with the worker is `'static + Arc`-owned; once any in-flight
        // guest call finishes, the worker observes `mb.shutdown`, runs `destroy_and_teardown`,
        // and exits cleanly with OS-reclaimed thread resources.
        drop(self.handle.take());
    }
}
