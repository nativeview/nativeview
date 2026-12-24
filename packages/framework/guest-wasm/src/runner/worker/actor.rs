//! Worker thread event loop owning [`GuestVm`] from instantiation through `destroy_and_teardown`.

use std::sync::atomic::Ordering;
use std::sync::mpsc::SyncSender;
use std::sync::Arc;

use nativeview_abi::{
    FrameId, KeyOutcome, NV_GUEST_PROPS_BIN_MAP, NV_GUEST_PROPS_COLOR_SCHEME,
    NV_GUEST_PROPS_RESTORE_STATE, NV_GUEST_TICK_PHASE_FRAME,
};
use nativeview_engine::tracker::PointerCaptureRequest;

use crate::error::GuestLoadError;
use crate::policy::OriginPolicyProxy;

use super::super::backend::GuestBackend;
use super::super::calls::GuestVm;
use super::super::hooks::CachedTickDemand;
use super::super::ops::GuestStep;
use super::super::queues::GuestAsyncQueues;
use super::mailbox::{DispatchReply, DispatchReplyTx, WorkerCmd, WorkerShared};
use super::WorkerInitParams;

enum NextWork {
    Cmd(WorkerCmd),
    PollAsync,
    Tick(u64),
    Shutdown,
}

pub(super) fn run_worker_thread(
    params: WorkerInitParams,
    shared: Arc<WorkerShared>,
    init_tx: SyncSender<Result<bool, GuestLoadError>>,
) {
    let queues = Arc::clone(&params.queues);
    let proxy = Arc::clone(&params.proxy);
    let override_sync = Arc::clone(&params.override_sync);
    let deferred_inspector = Arc::clone(&shared.deferred_inspector_calls);

    let vm_res = GuestVm::instantiate(
        params.engine,
        &params.wasm_bytes,
        params.surface_id,
        params.platform_os,
        params.platform_kind,
        params.color_scheme,
        params.dpr,
        params.limits,
        params.sanitizer,
        Arc::clone(&proxy),
        Arc::clone(&queues),
        params.logs,
        Arc::clone(&override_sync),
        params.telemetry,
        Some(deferred_inspector),
        params.cache_dir.as_deref(),
    );
    drop(params.wasm_bytes);

    let vm = match vm_res {
        Ok(vm) => {
            let has_drain_emitted = vm.backend.has_drain_emitted();
            if init_tx.send(Ok(has_drain_emitted)).is_err() {
                return;
            }
            vm
        }
        Err(err) => {
            let _ = init_tx.send(Err(err));
            return;
        }
    };

    let has_drain_emitted = vm.backend.has_drain_emitted();
    let mut worker = Worker {
        was_trapped: vm.is_trapped(),
        vm,
        shared,
        queues,
        proxy,
        has_drain_emitted,
        next_frame_id: FrameId(1),
        last_now_ms: None,
    };
    while worker.run_next() {}

    worker.queues.set_worker_waker(None);
    override_sync.clear_if_active();
    worker.vm.destroy_and_teardown();
}

/// The guest and everything one unit of work needs, owned by the worker thread.
struct Worker {
    vm: GuestVm,
    shared: Arc<WorkerShared>,
    queues: Arc<GuestAsyncQueues>,
    proxy: Arc<OriginPolicyProxy>,
    has_drain_emitted: bool,
    next_frame_id: FrameId,
    last_now_ms: Option<u64>,
    was_trapped: bool,
}

impl Worker {
    /// Waits for and runs one unit of work; `false` on shutdown.
    fn run_next(&mut self) -> bool {
        match self.next_work() {
            NextWork::Shutdown => return false,
            NextWork::Cmd(cmd) => self.handle_cmd(cmd),
            NextWork::PollAsync => self.poll_async(),
            NextWork::Tick(now_ms) => {
                self.last_now_ms = Some(now_ms);
                let step = self.vm.step(self.last_now_ms, NV_GUEST_TICK_PHASE_FRAME);
                self.publish_step(step);
            }
        }
        if !self.was_trapped && self.vm.is_trapped() {
            self.was_trapped = true;
            self.shared.wake_host();
        }
        true
    }

    fn next_work(&self) -> NextWork {
        let mut mb = self.shared.mailbox.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if mb.shutdown {
                return NextWork::Shutdown;
            }
            if let Some(cmd) = mb.queue.pop_front() {
                return NextWork::Cmd(cmd);
            }
            if mb.poll_async {
                mb.poll_async = false;
                return NextWork::PollAsync;
            }
            if let Some(now_ms) = mb.pending_tick.take() {
                return NextWork::Tick(now_ms);
            }
            mb = self.shared.condvar.wait(mb).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn handle_cmd(&mut self, cmd: WorkerCmd) {
        match cmd {
            WorkerCmd::PrimeInitialFrame { props_bin, done } => {
                if let Some(encoded) = props_bin {
                    let _ = self.vm.set_props(NV_GUEST_PROPS_BIN_MAP, 0, &encoded);
                }
                self.finish_mutation(true, false);
                let _ = done.send(());
            }
            WorkerCmd::RenderInitial => {
                if self.next_frame_id == FrameId(1) {
                    self.finish_mutation(true, false);
                }
            }
            WorkerCmd::Dispatch { wire_bytes, has_user_activation, reply, .. } => {
                self.dispatch(&wire_bytes, has_user_activation, reply);
            }
            WorkerCmd::SetProps { encoded } => {
                let dirty = self.vm.set_props(NV_GUEST_PROPS_BIN_MAP, 0, &encoded);
                self.finish_mutation(dirty, false);
            }
            WorkerCmd::SetColorScheme { scheme } => {
                let scheme = u32::from(scheme as u8);
                let dirty = self.vm.set_props(NV_GUEST_PROPS_COLOR_SCHEME, scheme, &[]);
                self.finish_mutation(dirty, false);
            }
            WorkerCmd::RestoreState { state } => {
                let _ = self.vm.set_props(NV_GUEST_PROPS_RESTORE_STATE, 0, &state);
                self.finish_mutation(true, false);
            }
            WorkerCmd::DispatchHostEvents { batch } => {
                let dirty = self.vm.host_batch(&batch);
                self.finish_mutation(dirty, false);
            }
            WorkerCmd::DispatchDirectCompletion { local_req_id, status, payload } => {
                let dirty = self.vm.direct_completion(local_req_id, status, &payload);
                self.finish_mutation(dirty, false);
            }
            WorkerCmd::DispatchDirectEvent { service_id, event_id, flags, payload } => {
                let dirty = self.vm.direct_event(service_id, event_id, flags, &payload);
                self.finish_mutation(dirty, false);
            }
            WorkerCmd::Snapshot { reply } => {
                let bytes = self.vm.snapshot().to_vec();
                let _ = reply.send(bytes);
            }
        }
    }

    fn dispatch(&mut self, wire_bytes: &[u8], has_user_activation: bool, reply: Option<DispatchReplyTx>) {
        if self.vm.is_trapped() {
            if let Some((tx, _)) = reply {
                let _ = tx.send(DispatchReply {
                    dirty: false,
                    close_request: false,
                    key_outcome: KeyOutcome::Unconsumed,
                });
            }
            return;
        }
        if has_user_activation {
            self.proxy.set_user_gesture(true);
        }
        let res = self.vm.dispatch_wire_bytes(wire_bytes);
        if has_user_activation {
            self.proxy.set_user_gesture(false);
        }
        let (dirty, close_request) = (res.is_dirty(), res.is_close_request());
        // Send synchronous KeyDown reply BEFORE rendering so a slow render never stalls AppKit.
        let reply_delivered = reply.is_some_and(|(tx, timed_out)| {
            !timed_out.load(Ordering::Acquire)
                && tx.send(DispatchReply { dirty, close_request, key_outcome: res.key_outcome() }).is_ok()
        });
        self.finish_mutation(dirty, close_request && !reply_delivered);
    }

    fn poll_async(&mut self) {
        let (has_queue, _) = self.queues.take_pending();
        if self.vm.is_trapped() {
            return;
        }
        let step = self.vm.poll_async(&self.queues, has_queue, self.last_now_ms);
        self.publish_step(step);
    }

    /// Renders after a state-changing call when it left the guest `dirty`, then publishes every
    /// effect with freshly read demand.
    fn finish_mutation(&mut self, dirty: bool, close_request: bool) {
        let rendered = self.render_if(dirty);
        let (captures, emitted) = self.collect_output();
        let step = self.vm.step(self.last_now_ms, 0).unwrap_or_default();
        publish_worker_step(
            &self.shared, rendered, captures, close_request, emitted, step.demand, step.has_overrides,
        );
    }

    /// Publishes a finished tick phase; a trapped guest (`None`) publishes idle demand.
    fn publish_step(&mut self, step: Option<GuestStep>) {
        let step = step.unwrap_or_default();
        let rendered = self.render_if(step.dirty);
        let (captures, emitted) = self.collect_output();
        publish_worker_step(
            &self.shared, rendered, captures, false, emitted, step.demand, step.has_overrides,
        );
    }

    fn render_if(&mut self, dirty: bool) -> Option<Vec<u8>> {
        if !dirty || self.vm.is_trapped() || !self.vm.render(self.next_frame_id) {
            return None;
        }
        self.next_frame_id = self.next_frame_id.next();
        Some(core::mem::take(&mut self.vm.render_buf))
    }

    /// Pointer-capture requests and emitted events since the last call.
    fn collect_output(&mut self) -> (Vec<PointerCaptureRequest>, Option<Vec<u8>>) {
        let mut captures = Vec::new();
        self.vm.drain_capture_requests(|req| captures.push(req));
        let emitted = (self.has_drain_emitted && !self.vm.is_trapped())
            .then(|| self.vm.drain_emitted())
            .flatten()
            .filter(|bytes| !bytes.is_empty())
            .map(<[u8]>::to_vec);
        (captures, emitted)
    }
}

fn publish_worker_step(
    shared: &WorkerShared,
    rendered_wire: Option<Vec<u8>>,
    captures: Vec<PointerCaptureRequest>,
    close_request: bool,
    emitted_wire: Option<Vec<u8>>,
    cached_demand: CachedTickDemand,
    overrides_dirty: bool,
) {
    let mut should_wake = overrides_dirty
        || matches!(cached_demand, CachedTickDemand::NextFrame)
        || !shared
            .deferred_inspector_calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty();
    {
        let mut out = shared.output.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(wire) = rendered_wire
            && !wire.is_empty()
        {
            out.ready_frames.push_back(wire);
            should_wake = true;
        }
        if !captures.is_empty() {
            out.pending_captures.extend(captures);
            should_wake = true;
        }
        if close_request {
            out.pending_close_request = true;
            should_wake = true;
        }
        if let Some(emitted) = emitted_wire
            && !emitted.is_empty()
        {
            if out.pending_emitted.len() >= super::mailbox::MAX_PENDING_EMITTED {
                let _ = out.pending_emitted.pop_front();
            }
            out.pending_emitted.push_back(emitted);
            should_wake = true;
        }
        out.cached_demand = cached_demand;
        shared
            .has_ready_output
            .store(out.has_pending_ui_work(), Ordering::Release);
    }
    if should_wake {
        shared.wake_host();
    }
}
