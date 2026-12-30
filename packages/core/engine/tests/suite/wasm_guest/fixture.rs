//! Shared mock [`NvApp`], [`AppTickHook`], and [`WasmHostSyscalls`] fixtures for `wasm_guest` tests.

use core::task::Waker;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    ColorRgba, ColorScheme, EventBatchBuf, FrameId, HostServiceId, InteractionEvent, KeyOutcome, NodeId,
    NvDirectHostEnv, NvHostCallbacks, NvHostEventBatchRef, NvHostEventKind, NvLayoutRect,
    NvPropsRef, SurfaceId, TimestampUs, ValidatedEvents, WasmHostSyscalls,
    NV_EVENT_WINDOW_KEYBOARD_INSETS, NV_EVENT_WINDOW_SAFE_AREA_INSETS, NV_SETTLED_TRANSFORM,
    NV_SETTLED_VISUAL, SERVICE_WINDOW,
};
use nativeview_engine::ext::frame::{
    NodePublishOverride, TickDemand, TickPriority, OVERRIDE_OPACITY, OVERRIDE_TRANSLATE_X,
};
use nativeview_engine::tracker::{PointerCaptureRequest, PointerKey, PointerType};
use nativeview_engine::{AppTickHook, NvApp, PublishOverrideSink, TickHookRegistrar, TickHookWaker};

pub(super) struct TestSyscalls {
    pub(super) wakes: AtomicU32,
}

impl TestSyscalls {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            wakes: AtomicU32::new(0),
        })
    }
}

impl WasmHostSyscalls for TestSyscalls {
    fn host_call(
        &self,
        _service_id: u32,
        _schema_hash: u64,
        _method_id: u32,
        _req: &[u8],
        _resp: &mut [u8],
        resp_len_out: &mut u32,
        _async_req_id: u64,
    ) -> i32 {
        *resp_len_out = 0;
        0
    }
    fn take_reply(&self, _resp: &mut [u8]) -> i32 {
        0
    }
    fn wake(&self) {
        self.wakes.fetch_add(1, Ordering::Relaxed);
    }
    fn clock_ms(&self, _kind: u32) -> u64 {
        0
    }
    fn log(&self, _level: u32, _msg: &str) {}
}

struct MockMotionHook {
    active: bool,
    opacity: f32,
    tx: f32,
    ticks: Arc<AtomicU32>,
    last_dt_ms: Arc<AtomicU32>,
    settled_once: bool,
    waker: Option<TickHookWaker>,
    events_log: Arc<Mutex<Vec<&'static str>>>,
}

impl AppTickHook for MockMotionHook {
    const PRIORITY: TickPriority = TickPriority::MOTION;

    fn demand(&self) -> TickDemand {
        if self.active {
            TickDemand::NextFrame
        } else {
            TickDemand::Idle
        }
    }

    fn tick(&mut self, dt_s: f32, _now_ms: u64) -> TickDemand {
        self.ticks.fetch_add(1, Ordering::Relaxed);
        self.last_dt_ms
            .store((dt_s * 1000.0).round() as u32, Ordering::Relaxed);
        if self.active {
            self.opacity = (self.opacity - dt_s).max(0.25);
            self.tx += dt_s * 100.0;
        }
        self.demand()
    }

    fn has_publish_overrides(&self) -> bool {
        self.active || self.settled_once
    }

    fn collect_publish_overrides(&mut self, out: &mut PublishOverrideSink<'_>) {
        if self.active {
            let mut ov = NodePublishOverride::new(NodeId::new(42, 1));
            ov.mask = OVERRIDE_OPACITY | OVERRIDE_TRANSLATE_X;
            ov.opacity = self.opacity;
            ov.transform.translate_x = self.tx;
            ov.background = ColorRgba::TRANSPARENT;
            ov.rect = NvLayoutRect::default();
            out.emit(&ov);
        }
        if self.settled_once {
            self.settled_once = false;
            out.settled(
                NodeId::new(99, 1),
                NV_SETTLED_VISUAL | NV_SETTLED_TRANSFORM,
            );
        }
    }

    fn bind_waker(&mut self, waker: TickHookWaker) {
        self.waker = Some(waker);
    }
}

impl Drop for MockMotionHook {
    fn drop(&mut self) {
        self.events_log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push("hook_drop");
    }
}

pub(super) struct FullGuestTestApp {
    pub(super) surface_id: SurfaceId,
    render_payload: Vec<u8>,
    dirty_render: bool,
    pub(super) color_scheme: Option<ColorScheme>,
    pub(super) scale_factor: Option<f32>,
    pub(super) route_prop: Option<String>,
    pub(super) count_prop: Option<i64>,
    close_req: bool,
    key_outcome: KeyOutcome,
    default_prevented: bool,
    captures: Vec<PointerCaptureRequest>,
    emitted: EventBatchBuf,
    snapshot_bytes: Vec<u8>,
    pub(super) restored_bytes: Vec<u8>,
    pub(super) host_cbs: Option<NvHostCallbacks>,
    pub(super) direct_env: Option<NvDirectHostEnv>,
    pub(super) completions: Vec<(u64, i32, Vec<u8>)>,
    pub(super) push_events: Vec<(u32, u32, u32, Vec<u8>)>,
    pub(super) safe_area_insets: [f32; 4],
    pub(super) keyboard_height: f32,
    pub(super) keyboard_flags: u16,
    pub(super) poll_count: u32,
    pub(super) tick_count: u32,
    pub(super) hook_ticks: Arc<AtomicU32>,
    pub(super) hook_last_dt_ms: Arc<AtomicU32>,
    pub(super) lifecycle_log: Arc<Mutex<Vec<&'static str>>>,
}

impl NvApp for FullGuestTestApp {
    fn create(surface_id: SurfaceId) -> Self {
        Self {
            surface_id,
            render_payload: b"NV02-FRAME".to_vec(),
            dirty_render: true,
            color_scheme: None,
            scale_factor: None,
            route_prop: None,
            count_prop: None,
            close_req: false,
            key_outcome: KeyOutcome::Consumed,
            default_prevented: false,
            captures: Vec::new(),
            emitted: EventBatchBuf::new(),
            snapshot_bytes: b"SNAP-V1".to_vec(),
            restored_bytes: Vec::new(),
            host_cbs: None,
            direct_env: None,
            completions: Vec::new(),
            push_events: Vec::new(),
            safe_area_insets: [0.0; 4],
            keyboard_height: 0.0,
            keyboard_flags: 0,
            poll_count: 0,
            tick_count: 0,
            hook_ticks: Arc::new(AtomicU32::new(0)),
            hook_last_dt_ms: Arc::new(AtomicU32::new(0)),
            lifecycle_log: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn render(&mut self, frame_id: FrameId) -> &[u8] {
        if !self.dirty_render {
            return &[];
        }
        self.dirty_render = false;
        self.render_payload = format!("NV02:{}", frame_id.0).into_bytes();
        &self.render_payload
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut dirty = false;
        for ev in events.iter() {
            if ev.key() == "Escape" {
                self.close_req = true;
                self.key_outcome = KeyOutcome::Unconsumed;
                dirty = true;
            } else if ev.interaction() == Some(InteractionEvent::Paste) {
                self.default_prevented = true;
            } else if ev.node() == NodeId::new(5, 1) {
                self.captures.push(PointerCaptureRequest {
                    key: PointerKey::new(PointerType::Touch, 2),
                    node: NodeId::new(5, 1),
                    capture: true,
                    after_down: false,
                });
                self.emitted.push_custom(
                    self.surface_id,
                    NodeId::NULL,
                    TimestampUs(50),
                    "clicked",
                    b"ok",
                );
                dirty = true;
            }
        }
        dirty
    }

    fn take_close_request(&mut self) -> bool {
        core::mem::take(&mut self.close_req)
    }

    fn take_key_outcome(&mut self) -> KeyOutcome {
        core::mem::replace(&mut self.key_outcome, KeyOutcome::Consumed)
    }

    fn take_default_prevented(&mut self) -> bool {
        core::mem::take(&mut self.default_prevented)
    }

    fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
        for req in self.captures.drain(..) {
            sink(req);
        }
    }

    fn tick(&mut self, _now_ms: u64) -> bool {
        self.tick_count += 1;
        true
    }

    fn tick_demand(&self, _now_ms: u64) -> TickDemand {
        TickDemand::AfterMs(250)
    }

    fn install_tick_hooks(&mut self, hooks: &mut TickHookRegistrar<'_>) {
        let _ = hooks.add(Box::new(MockMotionHook {
            active: true,
            opacity: 1.0,
            tx: 0.0,
            ticks: Arc::clone(&self.hook_ticks),
            last_dt_ms: Arc::clone(&self.hook_last_dt_ms),
            settled_once: true,
            waker: None,
            events_log: Arc::clone(&self.lifecycle_log),
        }));
    }

    fn poll_work(&mut self, _waker: &Waker) -> bool {
        self.poll_count += 1;
        true
    }

    fn set_props(&mut self, props: NvPropsRef<'_>) -> bool {
        self.route_prop = props.get("route").and_then(|v| v.as_str()).map(String::from);
        self.count_prop = props.get("count").and_then(|v| v.as_i64());
        true
    }

    fn drain_emitted_events(&mut self) -> ValidatedEvents<'_> {
        self.emitted.as_validated()
    }

    fn snapshot_state(&mut self) -> &[u8] {
        &self.snapshot_bytes
    }

    fn restore_state(&mut self, state: &[u8]) {
        self.restored_bytes = state.to_vec();
    }

    fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        if callbacks.is_none() {
            self.lifecycle_log
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push("unbind_host");
        }
        self.host_cbs = callbacks;
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        let Ok(parsed) = NvHostEventBatchRef::parse(batch) else {
            return false;
        };
        let mut changed = false;
        for rec in parsed.iter() {
            if rec.kind != NvHostEventKind::Push || rec.service_id != HostServiceId(SERVICE_WINDOW)
            {
                continue;
            }
            if rec.method_or_event_or_channel == NV_EVENT_WINDOW_SAFE_AREA_INSETS
                && rec.payload.len() == 16
            {
                for i in 0..4 {
                    self.safe_area_insets[i] = f32::from_le_bytes([
                        rec.payload[i * 4],
                        rec.payload[i * 4 + 1],
                        rec.payload[i * 4 + 2],
                        rec.payload[i * 4 + 3],
                    ]);
                }
                changed = true;
            } else if rec.method_or_event_or_channel == NV_EVENT_WINDOW_KEYBOARD_INSETS
                && rec.payload.len() == 8
            {
                self.keyboard_height = f32::from_le_bytes([
                    rec.payload[0],
                    rec.payload[1],
                    rec.payload[2],
                    rec.payload[3],
                ]);
                self.keyboard_flags = u16::from_le_bytes([rec.payload[6], rec.payload[7]]);
                changed = true;
            }
        }
        changed
    }

    fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) {
        if env.is_none() {
            self.lifecycle_log
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push("unbind_direct_host");
        }
        self.direct_env = env;
    }

    fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        self.completions
            .push((local_req_id, status, payload.to_vec()));
        true
    }

    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        self.push_events
            .push((service_id.0, event_id, flags, payload.to_vec()));
        true
    }

    fn set_color_scheme(&mut self, scheme: ColorScheme) -> bool {
        let changed = self.color_scheme != Some(scheme);
        self.color_scheme = Some(scheme);
        changed
    }

    fn set_scale_factor(&mut self, dpr: f32) -> bool {
        let changed = self.scale_factor != Some(dpr);
        self.scale_factor = Some(dpr);
        changed
    }
}

impl Drop for FullGuestTestApp {
    fn drop(&mut self) {
        self.lifecycle_log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push("app_drop");
    }
}

/// Shared state for a `MotionValue`-style hook whose `demand()` stays `NextFrame` until
/// `take_publish_dirty()` clears `publish_dirty` after `collect_publish_overrides`.
pub(super) struct MotionValueSettleState {
    pub(super) frames_remaining: u32,
    pub(super) publish_dirty: bool,
    pub(super) dt_log: Vec<f32>,
}

struct MotionValueStyleHook {
    state: Arc<Mutex<MotionValueSettleState>>,
}

impl AppTickHook for MotionValueStyleHook {
    const PRIORITY: TickPriority = TickPriority::MOTION;

    fn demand(&self) -> TickDemand {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.frames_remaining > 0 || st.publish_dirty {
            TickDemand::NextFrame
        } else {
            TickDemand::Idle
        }
    }

    fn tick(&mut self, dt_s: f32, _now_ms: u64) -> TickDemand {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.dt_log.push(dt_s);
        if st.frames_remaining > 0 {
            st.frames_remaining -= 1;
            st.publish_dirty = true;
        }
        if st.frames_remaining > 0 || st.publish_dirty {
            TickDemand::NextFrame
        } else {
            TickDemand::Idle
        }
    }

    fn has_publish_overrides(&self) -> bool {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.frames_remaining > 0 || st.publish_dirty
    }

    fn take_publish_dirty(&mut self) -> bool {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        core::mem::take(&mut st.publish_dirty)
    }

    fn collect_publish_overrides(&mut self, out: &mut PublishOverrideSink<'_>) {
        let mut ov = NodePublishOverride::new(NodeId::new(7, 1));
        ov.mask = OVERRIDE_OPACITY;
        ov.opacity = 0.5;
        ov.background = ColorRgba::TRANSPARENT;
        ov.rect = NvLayoutRect::default();
        out.emit(&ov);
    }
}

pub(super) struct MotionValueSettleTestApp {
    pub(super) state: Arc<Mutex<MotionValueSettleState>>,
    pub(super) captured_waker: Arc<Mutex<Option<Waker>>>,
}

impl NvApp for MotionValueSettleTestApp {
    fn create(_surface_id: SurfaceId) -> Self {
        Self {
            state: Arc::new(Mutex::new(MotionValueSettleState {
                frames_remaining: 1,
                publish_dirty: true,
                dt_log: Vec::new(),
            })),
            captured_waker: Arc::new(Mutex::new(None)),
        }
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        &[]
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }

    fn install_tick_hooks(&mut self, hooks: &mut TickHookRegistrar<'_>) {
        let _ = hooks.add(Box::new(MotionValueStyleHook {
            state: Arc::clone(&self.state),
        }));
    }

    fn poll_work(&mut self, waker: &Waker) -> bool {
        *self.captured_waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(waker.clone());
        false
    }
}
