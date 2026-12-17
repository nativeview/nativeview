//! Worker thread event loop owning [`GuestVm`] from instantiation through `destroy_and_teardown`.

use std::sync::atomic::Ordering;
use std::sync::mpsc::SyncSender;
use std::sync::Arc;

use nativeview_abi::{
    FrameId, KeyOutcome, NV_GUEST_DIRECT_MSG_COMPLETION, NV_GUEST_DIRECT_MSG_EVENT,
    NV_GUEST_DIRECT_MSG_HOST_BATCH, NV_GUEST_PROPS_BIN_MAP, NV_GUEST_PROPS_COLOR_SCHEME,
    NV_GUEST_PROPS_RESTORE_STATE, NV_GUEST_TICK_PHASE_FRAME, NV_GUEST_TICK_PHASE_POLL_ASYNC,
};
use nativeview_engine::tracker::PointerCaptureRequest;

use crate::error::GuestLoadError;
use crate::policy::OriginPolicyProxy;

use super::super::backend::GuestBackend;
use super::super::calls::GuestVm;
use super::super::hooks::CachedTickDemand;
use super::super::queues::GuestAsyncQueues;
use super::mailbox::{DispatchReply, WorkerCmd, WorkerShared};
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

    let mut vm = match vm_res {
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
    let mut next_frame_id = FrameId(1);
    let mut last_now_ms: Option<u64> = None;
    let mut was_trapped = vm.is_trapped();

    loop {
        let work = {
            let mut mb = shared.mailbox.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if mb.shutdown {
                    break NextWork::Shutdown;
                }
                if let Some(cmd) = mb.queue.pop_front() {
                    break NextWork::Cmd(cmd);
                }
                if mb.poll_async {
                    mb.poll_async = false;
                    break NextWork::PollAsync;
                }
                if let Some(now_ms) = mb.pending_tick.take() {
                    break NextWork::Tick(now_ms);
                }
                mb = shared
                    .condvar
                    .wait(mb)
                    .unwrap_or_else(|e| e.into_inner());
            }
        };

        match work {
            NextWork::Shutdown => break,
            NextWork::Cmd(cmd) => {
                handle_worker_cmd(
                    cmd,
                    &mut vm,
                    &proxy,
                    &shared,
                    has_drain_emitted,
                    &mut next_frame_id,
                    last_now_ms,
                );
            }
            NextWork::PollAsync => {
                handle_worker_poll_async(
                    &mut vm,
                    &queues,
                    &shared,
                    has_drain_emitted,
                    &mut next_frame_id,
                    last_now_ms,
                );
            }
            NextWork::Tick(now_ms) => {
                last_now_ms = Some(now_ms);
                if vm.is_trapped() {
                    publish_worker_step(
                        &shared,
                        None,
                        Vec::new(),
                        false,
                        None,
                        CachedTickDemand::Idle,
                        false,
                    );
                } else if let Some(res) = vm.tick(now_ms, NV_GUEST_TICK_PHASE_FRAME) {
                    let demand = CachedTickDemand::from_guest(res.demand, Some(now_ms));
                    let rendered = if res.dirty {
                        render_next_frame(&mut vm, &mut next_frame_id)
                    } else {
                        None
                    };
                    let captures = collect_captures(&mut vm);
                    let emitted = collect_emitted(&mut vm, has_drain_emitted);
                    publish_worker_step(
                        &shared,
                        rendered,
                        captures,
                        false,
                        emitted,
                        demand,
                        res.has_overrides,
                    );
                } else {
                    publish_worker_step(
                        &shared,
                        None,
                        Vec::new(),
                        false,
                        None,
                        CachedTickDemand::Idle,
                        false,
                    );
                }
            }
        }
        if !was_trapped && vm.is_trapped() {
            was_trapped = true;
            shared.wake_host();
        }
    }

    queues.set_worker_waker(None);
    override_sync.clear_if_active();
    vm.destroy_and_teardown();
}

fn handle_worker_cmd(
    cmd: WorkerCmd,
    vm: &mut GuestVm,
    proxy: &OriginPolicyProxy,
    shared: &WorkerShared,
    has_drain_emitted: bool,
    next_frame_id: &mut FrameId,
    last_now_ms: Option<u64>,
) {
    match cmd {
        WorkerCmd::PrimeInitialFrame { props_bin, done } => {
            if let Some(encoded) = props_bin {
                let _ = vm.set_props(NV_GUEST_PROPS_BIN_MAP, 0, &encoded);
            }
            let rendered = render_next_frame(vm, next_frame_id);
            let captures = collect_captures(vm);
            let emitted = collect_emitted(vm, has_drain_emitted);
            let (demand, overrides_dirty) = refresh_worker_demand(vm, last_now_ms);
            publish_worker_step(
                shared,
                rendered,
                captures,
                false,
                emitted,
                demand,
                overrides_dirty,
            );
            let _ = done.send(());
        }
        WorkerCmd::RenderInitial => {
            if *next_frame_id == FrameId(1) {
                let rendered = render_next_frame(vm, next_frame_id);
                let captures = collect_captures(vm);
                let emitted = collect_emitted(vm, has_drain_emitted);
                let (demand, overrides_dirty) = refresh_worker_demand(vm, last_now_ms);
                publish_worker_step(
                    shared,
                    rendered,
                    captures,
                    false,
                    emitted,
                    demand,
                    overrides_dirty,
                );
            }
        }
        WorkerCmd::Dispatch {
            wire_bytes,
            has_user_activation,
            reply,
            ..
        } => {
            if vm.is_trapped() {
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
                proxy.set_user_gesture(true);
            }
            let res = vm.dispatch_wire_bytes(&wire_bytes);
            if has_user_activation {
                proxy.set_user_gesture(false);
            }
            let dirty = res.is_dirty();
            let close_request = res.is_close_request();
            let key_outcome = res.key_outcome();
            // Send synchronous KeyDown reply BEFORE rendering so a slow render never stalls AppKit.
            let reply_delivered = if let Some((tx, timed_out)) = reply {
                !timed_out.load(std::sync::atomic::Ordering::Acquire)
                    && tx
                        .send(DispatchReply {
                            dirty,
                            close_request,
                            key_outcome,
                        })
                        .is_ok()
            } else {
                false
            };
            let async_close = close_request && !reply_delivered;
            let rendered = if dirty {
                render_next_frame(vm, next_frame_id)
            } else {
                None
            };
            let captures = collect_captures(vm);
            let emitted = collect_emitted(vm, has_drain_emitted);
            let (demand, overrides_dirty) = refresh_worker_demand(vm, last_now_ms);
            publish_worker_step(
                shared,
                rendered,
                captures,
                async_close,
                emitted,
                demand,
                overrides_dirty,
            );
        }
        WorkerCmd::SetProps { encoded } => {
            let dirty = vm.set_props(NV_GUEST_PROPS_BIN_MAP, 0, &encoded);
            finish_mutation(vm, shared, dirty, has_drain_emitted, next_frame_id, last_now_ms);
        }
        WorkerCmd::SetColorScheme { scheme } => {
            let dirty = vm.set_props(NV_GUEST_PROPS_COLOR_SCHEME, u32::from(scheme as u8), &[]);
            finish_mutation(vm, shared, dirty, has_drain_emitted, next_frame_id, last_now_ms);
        }
        WorkerCmd::RestoreState { state } => {
            let _ = vm.set_props(NV_GUEST_PROPS_RESTORE_STATE, 0, &state);
            finish_mutation(vm, shared, true, has_drain_emitted, next_frame_id, last_now_ms);
        }
        WorkerCmd::DispatchHostEvents { batch } => {
            let dirty = vm.direct_msg(NV_GUEST_DIRECT_MSG_HOST_BATCH, 0, 0, 0, &batch);
            finish_mutation(vm, shared, dirty, has_drain_emitted, next_frame_id, last_now_ms);
        }
        WorkerCmd::DispatchDirectCompletion {
            local_req_id,
            status,
            payload,
        } => {
            let dirty = vm.direct_msg(
                NV_GUEST_DIRECT_MSG_COMPLETION,
                local_req_id,
                status,
                0,
                &payload,
            );
            finish_mutation(vm, shared, dirty, has_drain_emitted, next_frame_id, last_now_ms);
        }
        WorkerCmd::DispatchDirectEvent {
            service_id,
            event_id,
            flags,
            payload,
        } => {
            let dirty = vm.direct_msg(
                NV_GUEST_DIRECT_MSG_EVENT,
                u64::from(service_id.0),
                event_id as i32,
                flags,
                &payload,
            );
            finish_mutation(vm, shared, dirty, has_drain_emitted, next_frame_id, last_now_ms);
        }
        WorkerCmd::Snapshot { reply } => {
            let bytes = vm.snapshot().to_vec();
            let _ = reply.send(bytes);
        }
    }
}

fn finish_mutation(
    vm: &mut GuestVm,
    shared: &WorkerShared,
    dirty: bool,
    has_drain_emitted: bool,
    next_frame_id: &mut FrameId,
    last_now_ms: Option<u64>,
) {
    let rendered = if dirty {
        render_next_frame(vm, next_frame_id)
    } else {
        None
    };
    let captures = collect_captures(vm);
    let emitted = collect_emitted(vm, has_drain_emitted);
    let (demand, overrides_dirty) = refresh_worker_demand(vm, last_now_ms);
    publish_worker_step(
        shared,
        rendered,
        captures,
        false,
        emitted,
        demand,
        overrides_dirty,
    );
}

fn handle_worker_poll_async(
    vm: &mut GuestVm,
    queues: &GuestAsyncQueues,
    shared: &WorkerShared,
    has_drain_emitted: bool,
    next_frame_id: &mut FrameId,
    last_now_ms: Option<u64>,
) {
    let has_queue = queues.has_pending.swap(false, Ordering::AcqRel);
    let _ = queues.wake_pending.swap(false, Ordering::AcqRel);
    if vm.is_trapped() {
        return;
    }
    let mut dirty = false;
    if has_queue {
        loop {
            let item = queues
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
                publish_worker_step(
                    shared,
                    None,
                    Vec::new(),
                    false,
                    None,
                    CachedTickDemand::Idle,
                    false,
                );
                return;
            }
        }
        loop {
            let item = queues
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
                publish_worker_step(
                    shared,
                    None,
                    Vec::new(),
                    false,
                    None,
                    CachedTickDemand::Idle,
                    false,
                );
                return;
            }
        }
    }
    let (demand, overrides_dirty) =
        if let Some(res) = vm.tick(last_now_ms.unwrap_or(0), NV_GUEST_TICK_PHASE_POLL_ASYNC) {
            dirty |= res.dirty;
            (
                CachedTickDemand::from_guest(res.demand, last_now_ms),
                res.has_overrides,
            )
        } else {
            (CachedTickDemand::Idle, false)
        };
    let rendered = if dirty {
        render_next_frame(vm, next_frame_id)
    } else {
        None
    };
    let captures = collect_captures(vm);
    let emitted = collect_emitted(vm, has_drain_emitted);
    publish_worker_step(
        shared,
        rendered,
        captures,
        false,
        emitted,
        demand,
        overrides_dirty,
    );
}

fn render_next_frame(vm: &mut GuestVm, next_frame_id: &mut FrameId) -> Option<Vec<u8>> {
    if vm.is_trapped() {
        return None;
    }
    let fid = *next_frame_id;
    let has_frame = vm.render(fid);
    if has_frame {
        *next_frame_id = fid.next();
        let mut wire = Vec::new();
        core::mem::swap(&mut wire, &mut vm.render_buf);
        Some(wire)
    } else {
        None
    }
}

fn collect_captures(vm: &mut GuestVm) -> Vec<PointerCaptureRequest> {
    if vm.is_trapped() {
        return Vec::new();
    }
    let bytes = vm.drain_captures();
    if bytes.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let _ = nativeview_abi::decode_pointer_captures_with(bytes, |raw| {
        if let Some(req) = PointerCaptureRequest::from_abi(raw) {
            out.push(req);
        }
    });
    out
}

fn collect_emitted(vm: &mut GuestVm, has_drain_emitted: bool) -> Option<Vec<u8>> {
    if !has_drain_emitted || vm.is_trapped() {
        return None;
    }
    let bytes = vm.drain_emitted()?;
    if bytes.is_empty() {
        None
    } else {
        Some(bytes.to_vec())
    }
}

fn refresh_worker_demand(vm: &mut GuestVm, now_ms: Option<u64>) -> (CachedTickDemand, bool) {
    if vm.is_trapped() {
        return (CachedTickDemand::Idle, false);
    }
    if let Some(res) = vm.tick(now_ms.unwrap_or(0), 0) {
        (
            CachedTickDemand::from_guest(res.demand, now_ms),
            res.has_overrides,
        )
    } else {
        (CachedTickDemand::Idle, false)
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
