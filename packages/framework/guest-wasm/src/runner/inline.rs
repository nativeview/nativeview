//! Synchronous in-thread [`InlineGuestRunner`] used when [`super::GuestExecutionMode::Inline`]
//! is selected (e.g. deterministic unit tests).

use nativeview_abi::{
    encode_bin_value, BinWriter, ColorScheme, DispatchResult, EventBatchBuf, FrameId, HostServiceId,
    InteractionEvent, KeyOutcome, NvHostCallbacks, NvPropsRef, ValidatedEvents,
    NV_GUEST_PROPS_BIN_MAP, NV_GUEST_PROPS_COLOR_SCHEME, NV_GUEST_PROPS_RESTORE_STATE,
    NV_GUEST_TICK_PHASE_FRAME,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::tracker::PointerCaptureRequest;
use nativeview_engine::CapabilityUnsupported;

use crate::policy::OriginPolicyProxy;

use super::calls::GuestVm;
use super::hooks::CachedTickDemand;
use super::ops::GuestStep;
use super::queues::GuestAsyncQueues;

pub(crate) struct InlineGuestRunner {
    pub(crate) vm: GuestVm,
    primed_render_wire: Vec<u8>,
    primed_followup_dirty: bool,
    cached_demand: CachedTickDemand,
    last_now_ms: Option<u64>,
    /// What the guest answered to the last batch, until taken.
    answer: DispatchResult,
    needs_poll_async: bool,
    emitted_dirty: bool,
    demand_initialized: bool,
}

impl InlineGuestRunner {
    pub(crate) fn new_boxed(vm: GuestVm, has_drain_emitted: bool) -> Box<Self> {
        Box::new(Self {
            vm,
            primed_render_wire: Vec::new(),
            primed_followup_dirty: false,
            cached_demand: CachedTickDemand::Idle,
            last_now_ms: None,
            answer: DispatchResult::empty(),
            needs_poll_async: true,
            emitted_dirty: has_drain_emitted,
            demand_initialized: false,
        })
    }

    #[inline]
    fn mark_primed_followup(&mut self) {
        if !self.primed_render_wire.is_empty() {
            self.primed_followup_dirty = true;
        }
    }

    /// Re-reads tick demand after a call into the guest.
    fn refresh_demand(&mut self) {
        match self.vm.step(self.last_now_ms, 0) {
            Some(step) => {
                self.demand_initialized = true;
                self.cached_demand = step.demand;
            }
            None => self.park(),
        }
    }

    /// A trapped guest asks for no more frames.
    fn park(&mut self) {
        self.cached_demand = CachedTickDemand::Idle;
        self.primed_followup_dirty = false;
    }

    /// Records the effects every state-changing guest call can have; returns `dirty`.
    fn finish_mutation(&mut self, dirty: bool, has_drain_emitted: bool) -> bool {
        if dirty {
            self.mark_primed_followup();
        }
        self.emitted_dirty = has_drain_emitted;
        self.refresh_demand();
        dirty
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
        self.refresh_demand();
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
        if has_frame || !self.demand_initialized {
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
            self.answer = DispatchResult::UNCONSUMED_KEY;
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
        self.answer = self.vm.dispatch_events(events);
        if has_user_activation {
            proxy.set_user_gesture(false);
        }
        self.finish_mutation(self.answer.is_dirty(), has_drain_emitted)
    }

    #[inline]
    pub(crate) fn take_close_request(&mut self) -> bool {
        self.answer.take_close_request()
    }

    #[inline]
    pub(crate) fn take_key_outcome(&mut self) -> KeyOutcome {
        self.answer.take_key_outcome()
    }

    #[inline]
    pub(crate) fn take_default_prevented(&mut self) -> bool {
        self.answer.take_default_prevented()
    }

    pub(crate) fn drain_pointer_capture_requests(
        &mut self,
        sink: &mut dyn FnMut(PointerCaptureRequest),
    ) {
        self.vm.drain_capture_requests(sink);
    }

    pub(crate) fn tick(&mut self, now_ms: u64, has_drain_emitted: bool) -> bool {
        self.last_now_ms = Some(now_ms);
        let Some(step) = self.vm.step(self.last_now_ms, NV_GUEST_TICK_PHASE_FRAME) else {
            self.park();
            return false;
        };
        self.finish_step(step, has_drain_emitted)
    }

    /// Stores a tick's demand; returns whether a frame is due (its own, or one owed since the
    /// primed initial frame).
    fn finish_step(&mut self, step: GuestStep, has_drain_emitted: bool) -> bool {
        self.emitted_dirty = has_drain_emitted;
        self.demand_initialized = true;
        self.cached_demand = step.demand;
        if step.dirty {
            self.mark_primed_followup();
        }
        let followup =
            self.primed_render_wire.is_empty() && core::mem::take(&mut self.primed_followup_dirty);
        step.dirty || followup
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
        let (has_queue, woke) = queues.take_pending();
        if !has_queue && !woke && !self.needs_poll_async {
            return false;
        }
        self.needs_poll_async = false;
        match self.vm.poll_async(queues, has_queue, self.last_now_ms) {
            Some(step) => self.finish_step(step, has_drain_emitted),
            None => {
                self.park();
                false
            }
        }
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
        Ok(self.finish_mutation(dirty, has_drain_emitted))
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
        self.refresh_demand();
    }

    pub(crate) fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        self.vm.set_host_callbacks(callbacks);
    }

    pub(crate) fn dispatch_host_events(&mut self, batch: &[u8], has_drain_emitted: bool) -> bool {
        if batch.is_empty() {
            return false;
        }
        let dirty = self.vm.host_batch(batch);
        self.finish_mutation(dirty, has_drain_emitted)
    }

    pub(crate) fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
        has_drain_emitted: bool,
    ) -> bool {
        let dirty = self.vm.direct_completion(local_req_id, status, payload);
        self.finish_mutation(dirty, has_drain_emitted)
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
        let dirty = self.vm.direct_event(service_id, event_id, flags, &filtered);
        self.finish_mutation(dirty, has_drain_emitted)
    }

    pub(crate) fn set_color_scheme(&mut self, scheme: ColorScheme, has_drain_emitted: bool) -> bool {
        let dirty = self
            .vm
            .set_props(NV_GUEST_PROPS_COLOR_SCHEME, u32::from(scheme as u8), &[]);
        self.finish_mutation(dirty, has_drain_emitted)
    }
}
