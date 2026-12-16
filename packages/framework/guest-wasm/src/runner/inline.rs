//! Synchronous in-thread [`InlineGuestRunner`] used when [`super::GuestExecutionMode::Inline`]
//! is selected (e.g. deterministic unit tests).

use std::sync::atomic::Ordering;

use nativeview_abi::{
    encode_bin_value, BinWriter, ColorScheme, EventBatchBuf, FrameId, HostServiceId,
    InteractionEvent, KeyOutcome, NvHostCallbacks, NvPropsRef, ValidatedEvents,
    NV_GUEST_DIRECT_MSG_COMPLETION, NV_GUEST_DIRECT_MSG_EVENT, NV_GUEST_DIRECT_MSG_HOST_BATCH,
    NV_GUEST_PROPS_BIN_MAP, NV_GUEST_PROPS_COLOR_SCHEME, NV_GUEST_PROPS_RESTORE_STATE,
    NV_GUEST_TICK_PHASE_FRAME, NV_GUEST_TICK_PHASE_POLL_ASYNC,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::tracker::PointerCaptureRequest;
use nativeview_engine::CapabilityUnsupported;

use crate::policy::OriginPolicyProxy;

use super::calls::GuestVm;
use super::hooks::CachedTickDemand;
use super::queues::GuestAsyncQueues;

pub(crate) struct InlineGuestRunner {
    pub(crate) vm: GuestVm,
    primed_render_wire: Vec<u8>,
    primed_followup_dirty: bool,
    cached_demand: CachedTickDemand,
    last_now_ms: Option<u64>,
    close_request: bool,
    key_outcome: KeyOutcome,
    needs_poll_async: bool,
    emitted_dirty: bool,
    demand_initialized: bool,
}

impl InlineGuestRunner {
    pub(crate) fn new(vm: GuestVm, has_drain_emitted: bool) -> Self {
        Self {
            vm,
            primed_render_wire: Vec::new(),
            primed_followup_dirty: false,
            cached_demand: CachedTickDemand::Idle,
            last_now_ms: None,
            close_request: false,
            key_outcome: KeyOutcome::Consumed,
            needs_poll_async: true,
            emitted_dirty: has_drain_emitted,
            demand_initialized: false,
        }
    }

    #[inline]
    fn mark_primed_followup(&mut self) {
        if !self.primed_render_wire.is_empty() {
            self.primed_followup_dirty = true;
        }
    }

    fn refresh_demand(&mut self) {
        if let Some(res) = self.vm.tick(self.last_now_ms.unwrap_or(0), 0) {
            self.cached_demand = CachedTickDemand::from_guest(res.demand, self.last_now_ms);
        } else {
            self.cached_demand = CachedTickDemand::Idle;
        }
    }

    pub(crate) fn prime_initial_frame(
        &mut self,
        props: Option<NvPropsRef<'_>>,
        has_drain_emitted: bool,
    ) {
        if let Some(p) = props {
            let _ = self.set_props(p, has_drain_emitted);
        }
        if self.vm.is_trapped() {
            return;
        }
        let has_frame = self.vm.render(FrameId(1));
        if has_frame {
            self.primed_render_wire.clear();
            self.primed_followup_dirty = false;
            core::mem::swap(&mut self.primed_render_wire, &mut self.vm.render_buf);
        }
        self.emitted_dirty = has_drain_emitted;
        if !self.vm.is_trapped() {
            self.demand_initialized = true;
            self.refresh_demand();
        }
    }

    pub(crate) fn render_frame(
        &mut self,
        frame_id: FrameId,
        out_wire: &mut Vec<u8>,
        has_drain_emitted: bool,
    ) -> bool {
        if !self.primed_render_wire.is_empty() {
            core::mem::swap(out_wire, &mut self.primed_render_wire);
            if self.primed_followup_dirty {
                self.cached_demand = CachedTickDemand::NextFrame;
            }
            return true;
        }
        self.primed_followup_dirty = false;
        if self.vm.is_trapped() {
            return false;
        }
        let has_frame = self.vm.render(frame_id);
        if has_frame {
            core::mem::swap(out_wire, &mut self.vm.render_buf);
        }
        self.emitted_dirty = has_drain_emitted;
        if !self.vm.is_trapped() && (has_frame || !self.demand_initialized) {
            self.demand_initialized = true;
            self.refresh_demand();
        }
        !out_wire.is_empty()
    }

    pub(crate) fn dispatch_events(
        &mut self,
        events: ValidatedEvents<'_>,
        proxy: &OriginPolicyProxy,
        has_drain_emitted: bool,
    ) -> bool {
        if events.is_empty() {
            self.close_request = false;
            self.key_outcome = KeyOutcome::Unconsumed;
            return false;
        }
        if self.vm.is_trapped() {
            return false;
        }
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
            proxy.set_user_gesture(true);
        }
        let res = self.vm.dispatch_events(events);
        if has_user_activation {
            proxy.set_user_gesture(false);
        }
        self.emitted_dirty = has_drain_emitted;
        self.close_request = res.is_close_request();
        self.key_outcome = res.key_outcome();
        let dirty = res.is_dirty();
        if dirty {
            self.mark_primed_followup();
        }
        if !self.vm.is_trapped() {
            self.demand_initialized = true;
            self.refresh_demand();
        }
        dirty
    }

    #[inline]
    pub(crate) fn take_close_request(&mut self) -> bool {
        core::mem::take(&mut self.close_request)
    }

    #[inline]
    pub(crate) fn take_key_outcome(&mut self) -> KeyOutcome {
        core::mem::take(&mut self.key_outcome)
    }

    pub(crate) fn drain_pointer_capture_requests(
        &mut self,
        sink: &mut dyn FnMut(PointerCaptureRequest),
    ) {
        if self.vm.is_trapped() {
            return;
        }
        let bytes = self.vm.drain_captures();
        if bytes.is_empty() {
            return;
        }
        let _ = nativeview_abi::decode_pointer_captures_with(bytes, |raw| {
            if let Some(req) = PointerCaptureRequest::from_abi(raw) {
                sink(req);
            }
        });
    }

    pub(crate) fn tick(&mut self, now_ms: u64, has_drain_emitted: bool) -> bool {
        self.last_now_ms = Some(now_ms);
        if self.vm.is_trapped() {
            self.cached_demand = CachedTickDemand::Idle;
            return false;
        }
        let Some(res) = self.vm.tick(now_ms, NV_GUEST_TICK_PHASE_FRAME) else {
            self.cached_demand = CachedTickDemand::Idle;
            return false;
        };
        self.emitted_dirty = has_drain_emitted;
        self.demand_initialized = true;
        self.cached_demand = CachedTickDemand::from_guest(res.demand, Some(now_ms));
        if res.dirty {
            self.mark_primed_followup();
        }
        let followup =
            self.primed_render_wire.is_empty() && core::mem::take(&mut self.primed_followup_dirty);
        res.dirty || followup
    }

    #[inline]
    pub(crate) fn tick_demand(&self, now_ms: u64) -> TickDemand {
        if self.primed_followup_dirty {
            return TickDemand::NextFrame;
        }
        self.cached_demand.demand_at(now_ms)
    }

    pub(crate) fn poll_async_work(
        &mut self,
        queues: &GuestAsyncQueues,
        has_drain_emitted: bool,
    ) -> bool {
        let has_queue = queues.has_pending.swap(false, Ordering::AcqRel);
        let woke = queues.wake_pending.swap(false, Ordering::AcqRel);
        if !has_queue && !woke && !self.needs_poll_async {
            return false;
        }
        self.needs_poll_async = false;
        if self.vm.is_trapped() {
            return false;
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
                dirty |= self.vm.direct_msg(
                    NV_GUEST_DIRECT_MSG_COMPLETION,
                    c.req_id,
                    c.status,
                    0,
                    &c.payload,
                );
                if self.vm.is_trapped() {
                    return false;
                }
            }
            loop {
                let item = queues
                    .events
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .pop_front();
                let Some(ev) = item else { break };
                dirty |= self.vm.direct_msg(
                    NV_GUEST_DIRECT_MSG_EVENT,
                    u64::from(ev.service_id.0),
                    ev.event_id as i32,
                    ev.flags,
                    &ev.payload,
                );
                if self.vm.is_trapped() {
                    return false;
                }
            }
        }

        let now_ms = self.last_now_ms;
        if let Some(res) = self
            .vm
            .tick(now_ms.unwrap_or(0), NV_GUEST_TICK_PHASE_POLL_ASYNC)
        {
            self.emitted_dirty = has_drain_emitted;
            self.demand_initialized = true;
            self.cached_demand = CachedTickDemand::from_guest(res.demand, now_ms);
            dirty |= res.dirty;
        } else {
            self.cached_demand = CachedTickDemand::Idle;
        }
        if dirty {
            self.mark_primed_followup();
        }
        let followup =
            self.primed_render_wire.is_empty() && core::mem::take(&mut self.primed_followup_dirty);
        dirty || followup
    }

    pub(crate) fn set_props(
        &mut self,
        props: NvPropsRef<'_>,
        has_drain_emitted: bool,
    ) -> Result<bool, CapabilityUnsupported> {
        let mut bw = BinWriter::new();
        bw.map(|m| {
            for (k, v) in props.iter() {
                encode_bin_value(v, m.key(k));
            }
        });
        let encoded = bw.finish().map_err(|_| CapabilityUnsupported)?;
        let dirty = self.vm.set_props(NV_GUEST_PROPS_BIN_MAP, 0, &encoded);
        if dirty {
            self.mark_primed_followup();
        }
        self.emitted_dirty = has_drain_emitted;
        if !self.vm.is_trapped() {
            self.demand_initialized = true;
            self.refresh_demand();
        }
        Ok(dirty)
    }

    pub(crate) fn drain_emitted_events(
        &mut self,
        batch_out: &mut EventBatchBuf,
    ) -> Result<bool, CapabilityUnsupported> {
        if !self.emitted_dirty {
            return Ok(false);
        }
        self.emitted_dirty = false;
        let Some(bytes) = self.vm.drain_emitted() else {
            return Err(CapabilityUnsupported);
        };
        if bytes.is_empty() {
            batch_out.clear();
            return Ok(false);
        }
        match EventBatchBuf::decode_wire(bytes) {
            Ok(batch) => {
                *batch_out = batch;
                Ok(true)
            }
            Err(_) => {
                batch_out.clear();
                Ok(false)
            }
        }
    }

    pub(crate) fn snapshot_state(&mut self, out: &mut Vec<u8>) {
        let has_snapshot = !self.vm.snapshot().is_empty();
        if has_snapshot {
            core::mem::swap(out, &mut self.vm.snapshot_buf);
        }
    }

    pub(crate) fn restore_state(&mut self, state: &[u8], has_drain_emitted: bool) {
        self.mark_primed_followup();
        let _ = self.vm.set_props(NV_GUEST_PROPS_RESTORE_STATE, 0, state);
        self.emitted_dirty = has_drain_emitted;
        if !self.vm.is_trapped() {
            self.demand_initialized = true;
            self.refresh_demand();
        }
    }

    pub(crate) fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        self.vm.set_host_callbacks(callbacks);
    }

    pub(crate) fn dispatch_host_events(&mut self, batch: &[u8], has_drain_emitted: bool) -> bool {
        if batch.is_empty() {
            return false;
        }
        let dirty = self
            .vm
            .direct_msg(NV_GUEST_DIRECT_MSG_HOST_BATCH, 0, 0, 0, batch);
        if dirty {
            self.mark_primed_followup();
        }
        self.emitted_dirty = has_drain_emitted;
        if !self.vm.is_trapped() {
            self.demand_initialized = true;
            self.refresh_demand();
        }
        dirty
    }

    pub(crate) fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
        has_drain_emitted: bool,
    ) -> bool {
        let dirty = self.vm.direct_msg(
            NV_GUEST_DIRECT_MSG_COMPLETION,
            local_req_id,
            status,
            0,
            payload,
        );
        if dirty {
            self.mark_primed_followup();
        }
        self.emitted_dirty = has_drain_emitted;
        if !self.vm.is_trapped() {
            self.demand_initialized = true;
            self.refresh_demand();
        }
        dirty
    }

    pub(crate) fn dispatch_direct_event(
        &mut self,
        proxy: &OriginPolicyProxy,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
        has_drain_emitted: bool,
    ) -> bool {
        let Some(filtered) = proxy.filter_event(service_id, event_id, flags, payload) else {
            return false;
        };
        let dirty = self.vm.direct_msg(
            NV_GUEST_DIRECT_MSG_EVENT,
            u64::from(service_id.0),
            event_id as i32,
            flags,
            &filtered,
        );
        if dirty {
            self.mark_primed_followup();
        }
        self.emitted_dirty = has_drain_emitted;
        if !self.vm.is_trapped() {
            self.demand_initialized = true;
            self.refresh_demand();
        }
        dirty
    }

    pub(crate) fn set_color_scheme(&mut self, scheme: ColorScheme, has_drain_emitted: bool) -> bool {
        let dirty = self
            .vm
            .set_props(NV_GUEST_PROPS_COLOR_SCHEME, u32::from(scheme as u8), &[]);
        if dirty {
            self.mark_primed_followup();
        }
        self.emitted_dirty = has_drain_emitted;
        if !self.vm.is_trapped() {
            self.demand_initialized = true;
            self.refresh_demand();
        }
        dirty
    }
}
