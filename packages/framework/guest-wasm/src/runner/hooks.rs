//! Host-side [`GuestOverridesTickHook`] reading non-blocking double-buffered publish overrides
//! populated by `GuestVm` whenever `has_overrides == 1` (0-alloc idle steady-state, 0 WASM calls
//! and 0 blocking on the UI thread) alongside host `DeclarativeMotionTickHook`.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, TryLockError};

use nativeview_abi::ResourceOverrideRecord;
use nativeview_abi::{NodeId, NvParamOverride, NvPublishOverride};
use nativeview_engine::{
    AppTickHook, NodePublishOverride, ParamOverrideSink, PublishOverrideSink, TickDemand,
    TickHookWaker, TickPriority,
};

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
    pub(crate) fn from_guest(demand: TickDemand, now_ms: Option<u64>) -> Self {
        match demand.normalize() {
            TickDemand::Idle => Self::Idle,
            TickDemand::NextFrame => Self::NextFrame,
            TickDemand::AfterMs(ms) => match now_ms {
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

/// Double-buffered publish-override snapshot shared between guest execution and the UI-thread
/// [`GuestOverridesTickHook`].
#[derive(Default)]
struct OverrideSnapshot {
    generation: u64,
    overrides: Vec<NodePublishOverride>,
    settled: Vec<(NodeId, u32)>,
    resources: GuestResources,
    params: Vec<NvParamOverride>,
}

/// Resource override records and their payload words, copied between the VM and the tick hook.
#[derive(Default)]
pub(crate) struct GuestResources {
    pub(crate) records: Vec<ResourceOverrideRecord>,
    pub(crate) words: Vec<u32>,
}

impl GuestResources {
    pub(crate) fn clear(&mut self) {
        self.records.clear();
        self.words.clear();
    }

    fn copy_from(&mut self, other: &Self) {
        self.records.clone_from(&other.records);
        self.words.clone_from(&other.words);
    }
}

/// Shared non-blocking override coordination state read by [`GuestOverridesTickHook`]
/// with zero allocations and zero mutex locks when idle, and never blocking on `GuestVm`.
pub(crate) struct OverrideSyncState {
    pub(crate) has_overrides: AtomicBool,
    pub(crate) publish_dirty: AtomicBool,
    snapshot_gen: AtomicU64,
    snapshot: Mutex<OverrideSnapshot>,
    waker: Mutex<Option<TickHookWaker>>,
}

impl OverrideSyncState {
    pub(crate) fn new() -> Self {
        Self {
            has_overrides: AtomicBool::new(false),
            publish_dirty: AtomicBool::new(false),
            snapshot_gen: AtomicU64::new(0),
            snapshot: Mutex::new(OverrideSnapshot::default()),
            waker: Mutex::new(None),
        }
    }

    pub(crate) fn bind_waker(&self, waker: TickHookWaker) {
        *self.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(waker);
    }

    /// Forgets the hook's waker. A [`TickHookWaker`] is valid only until its hook is destroyed,
    /// while `GuestVm` keeps publishing (and clearing on drop) after the runtime destroyed its
    /// hooks; the lock orders this after any wake in flight.
    fn unbind_waker(&self) {
        *self.waker.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    #[inline]
    fn wake_tick_hook(&self) {
        nativeview_abi::with_locked_option(&self.waker, TickHookWaker::wake);
    }

    pub(crate) fn publish(
        &self,
        raw_overrides: &[NvPublishOverride],
        settled: &[(NodeId, u32)],
        resources: &GuestResources,
        params: &[NvParamOverride],
    ) {
        let mut guard = self.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        guard.resources.copy_from(resources);
        guard.overrides.clear();
        guard
            .overrides
            .extend(raw_overrides.iter().filter_map(NodePublishOverride::from_abi));
        guard.settled.extend_from_slice(settled);
        guard.params.clear();
        guard.params.extend_from_slice(params);
        guard.generation = guard.generation.wrapping_add(1).max(1);
        self.snapshot_gen.store(guard.generation, Ordering::Release);
        drop(guard);
        self.has_overrides.store(true, Ordering::Release);
        self.publish_dirty.store(true, Ordering::Release);
        self.wake_tick_hook();
    }

    #[inline]
    pub(crate) fn clear_if_active(&self) {
        if !self.has_overrides.swap(false, Ordering::AcqRel) {
            return;
        }
        let mut guard = self.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        guard.overrides.clear();
        guard.settled.clear();
        guard.resources.clear();
        guard.params.clear();
        guard.generation = guard.generation.wrapping_add(1).max(1);
        self.snapshot_gen.store(guard.generation, Ordering::Release);
        drop(guard);
        self.publish_dirty.store(true, Ordering::Release);
        self.wake_tick_hook();
    }

    pub(crate) fn try_read_into(
        &self,
        out_overrides: &mut Vec<NodePublishOverride>,
        out_settled: &mut Vec<(NodeId, u32)>,
        out_resources: &mut GuestResources,
        out_params: &mut Vec<NvParamOverride>,
    ) -> Option<u64> {
        let mut guard = match self.snapshot.try_lock() {
            Ok(g) => g,
            Err(TryLockError::WouldBlock) => return None,
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
        };
        out_overrides.clear();
        out_overrides.extend_from_slice(&guard.overrides);
        out_settled.clear();
        out_settled.append(&mut guard.settled);
        out_resources.copy_from(&guard.resources);
        out_params.clear();
        out_params.extend_from_slice(&guard.params);
        Some(guard.generation)
    }

    pub(crate) fn try_read_params_into(&self, out_params: &mut Vec<NvParamOverride>) -> Option<u64> {
        let guard = match self.snapshot.try_lock() {
            Ok(g) => g,
            Err(TryLockError::WouldBlock) => return None,
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
        };
        out_params.clear();
        out_params.extend_from_slice(&guard.params);
        Some(guard.generation)
    }
}

/// [`AppTickHook`] registered automatically by [`super::WasmGuestApp::install_tick_hooks`].
///
/// When `has_overrides == false` (idle steady state), every method performs at most one atomic
/// load with zero heap allocations, zero mutex acquisitions, and zero WASM invocations. Held
/// overrides of settled animations cost no frames: demand follows `publish_dirty` only.
/// When `has_overrides == true`, it reads the latest snapshot published by `GuestVm` via a
/// non-blocking `try_lock`, never blocking the UI thread on guest WASM execution.
pub(crate) struct GuestOverridesTickHook {
    sync: Arc<OverrideSyncState>,
    waker: Option<TickHookWaker>,
    cached_overrides: Vec<NodePublishOverride>,
    settled_scratch: Vec<(NodeId, u32)>,
    cached_resources: GuestResources,
    cached_params: Vec<NvParamOverride>,
    params_gen: u64,
}

impl GuestOverridesTickHook {
    pub(crate) fn new(sync: Arc<OverrideSyncState>) -> Self {
        Self {
            sync,
            waker: None,
            cached_overrides: Vec::new(),
            settled_scratch: Vec::new(),
            cached_resources: GuestResources::default(),
            cached_params: Vec::new(),
            params_gen: 0,
        }
    }
}

impl Drop for GuestOverridesTickHook {
    fn drop(&mut self) {
        self.sync.unbind_waker();
    }
}

impl AppTickHook for GuestOverridesTickHook {
    const PRIORITY: TickPriority = TickPriority::MOTION;

    /// A frame only while a snapshot the guest published waits for its publish: the guest's own
    /// tick demand drives running animations, and the overrides a settled animation holds are
    /// re-emitted on every later publish without asking for frames.
    #[inline]
    fn demand(&self) -> TickDemand {
        if self.sync.publish_dirty.load(Ordering::Acquire) {
            TickDemand::NextFrame
        } else {
            TickDemand::Idle
        }
    }

    #[inline]
    fn tick(&mut self, _dt_s: f32, _now_ms: u64) -> TickDemand {
        self.demand()
    }

    #[inline]
    fn has_publish_overrides(&self) -> bool {
        self.sync.has_overrides.load(Ordering::Acquire)
    }

    #[inline]
    fn take_publish_dirty(&mut self) -> bool {
        self.sync.publish_dirty.swap(false, Ordering::AcqRel)
    }

    fn collect_publish_overrides(&mut self, out: &mut PublishOverrideSink<'_>) {
        if !self.sync.has_overrides.load(Ordering::Acquire) {
            self.cached_overrides.clear();
            self.settled_scratch.clear();
            self.cached_params.clear();
            self.params_gen = 0;
            return;
        }
        self.settled_scratch.clear();
        if let Some(snap_gen) = self.sync.try_read_into(
            &mut self.cached_overrides,
            &mut self.settled_scratch,
            &mut self.cached_resources,
            &mut self.cached_params,
        ) {
            self.params_gen = snap_gen;
        }
        for ov in &self.cached_overrides {
            out.emit(ov);
        }
        let res = &self.cached_resources;
        for rec in &res.records {
            let start = rec.start as usize;
            if let Some(words) = res.words.get(start..start + rec.len as usize) {
                out.emit_resource(rec.node, rec.field, rec.kind, words);
            }
        }
        for &(node, mask) in &self.settled_scratch {
            out.settled(node, mask);
        }
    }

    fn collect_param_overrides(&mut self, out: &mut ParamOverrideSink<'_>) {
        if !self.sync.has_overrides.load(Ordering::Acquire) {
            self.cached_params.clear();
            self.params_gen = 0;
            return;
        }
        let latest = self.sync.snapshot_gen.load(Ordering::Acquire);
        if self.params_gen != latest
            && let Some(snap_gen) = self.sync.try_read_params_into(&mut self.cached_params)
        {
            self.params_gen = snap_gen;
        }
        for &ov in &self.cached_params {
            out.push(ov);
        }
    }

    fn on_scene_reset(&mut self) {
        self.sync.clear_if_active();
        self.cached_overrides.clear();
        self.settled_scratch.clear();
        self.cached_resources.clear();
        self.cached_params.clear();
        self.params_gen = 0;
    }

    fn bind_waker(&mut self, waker: TickHookWaker) {
        self.sync.bind_waker(waker);
        self.waker = Some(waker);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use nativeview_abi::{FrameId, NvTickHookRegistrar, SurfaceId, ValidatedEvents};
    use nativeview_engine::{AppFrame, RuntimeApp, TickHookRegistrar, Viewport};
    use nv_runtime::SurfaceRuntime;

    use super::{GuestOverridesTickHook, GuestResources, OverrideSyncState};

    /// Registers only the overrides hook, the way `WasmGuestApp::install_tick_hooks` does.
    struct HookApp(Arc<OverrideSyncState>);

    impl RuntimeApp for HookApp {
        fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
            AppFrame::Clean
        }

        fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
            false
        }

        fn install_tick_hooks(&mut self, registrar: &NvTickHookRegistrar) {
            // SAFETY: `SurfaceRuntime` passes its registrar for this synchronous call only.
            let mut hooks = unsafe { TickHookRegistrar::from_raw(registrar) };
            hooks
                .add(Box::new(GuestOverridesTickHook::new(Arc::clone(&self.0))))
                .expect("add overrides hook");
        }
    }

    fn runtime(sync: &Arc<OverrideSyncState>) -> SurfaceRuntime {
        let mut rt = SurfaceRuntime::new(
            SurfaceId::ROOT,
            Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 },
        );
        rt.attach_app(Box::new(HookApp(Arc::clone(sync)))).expect("attach");
        rt
    }

    /// Frames until the runtime reports idle, `None` past `limit`.
    fn frames_to_idle(rt: &mut SurfaceRuntime, now_ms: &mut u64, limit: usize) -> Option<usize> {
        (1..=limit).find(|_| {
            *now_ms += 16;
            rt.tick_ex(1.0 / 60.0, *now_ms).expect("tick_ex").demand.is_idle()
        })
    }

    #[test]
    fn held_overrides_publish_once_then_cost_no_frames() {
        let sync = Arc::new(OverrideSyncState::new());
        let mut rt = runtime(&sync);
        let mut now_ms = 0;
        assert!(frames_to_idle(&mut rt, &mut now_ms, 8).is_some());

        // A settled guest animation keeps its end value as an override (`has_overrides` stays set).
        sync.publish(&[], &[], &GuestResources::default(), &[]);
        assert!(!rt.tick_ex(1.0 / 60.0, now_ms + 16).expect("tick").demand.is_idle());
        now_ms += 16;
        let frames = frames_to_idle(&mut rt, &mut now_ms, 8).expect("held overrides must settle");
        assert!(frames <= 2, "held overrides took {frames} frames to settle");
        assert!(sync.has_overrides.load(std::sync::atomic::Ordering::Acquire));

        // A later snapshot wakes the runtime again, then settles again.
        sync.publish(&[], &[], &GuestResources::default(), &[]);
        assert!(frames_to_idle(&mut rt, &mut now_ms, 8).is_some());
        sync.clear_if_active();
        assert!(frames_to_idle(&mut rt, &mut now_ms, 8).is_some());
    }

    #[test]
    fn guest_publishes_after_the_runtime_dropped_its_hooks_are_safe() {
        let sync = Arc::new(OverrideSyncState::new());
        let mut rt = runtime(&sync);
        let mut now_ms = 0;
        sync.publish(&[], &[], &GuestResources::default(), &[]);
        assert!(frames_to_idle(&mut rt, &mut now_ms, 8).is_some());
        drop(rt);
        // `GuestVm` outlives the hook (it clears overrides in its own `Drop`): neither call may
        // reach the destroyed hook's waker.
        sync.publish(&[], &[], &GuestResources::default(), &[]);
        sync.clear_if_active();
        assert!(sync.waker.lock().unwrap().is_none());
    }

    #[test]
    fn collect_param_overrides_is_order_independent_and_preserves_settled() {
        use nativeview_abi::{NodeId, NvParamOverride};
        use nativeview_engine::{AppTickHook, ParamOverrideSink, ScenePublishOverrides};

        let sync = Arc::new(OverrideSyncState::new());
        let mut hook = GuestOverridesTickHook::new(Arc::clone(&sync));
        let n = NodeId::new(2, 0);
        let p1 = NvParamOverride::f32(n, 0xAA, 1.5);
        sync.publish(&[], &[(n, 0b11)], &GuestResources::default(), &[p1]);

        // Calling collect_param_overrides BEFORE collect_publish_overrides must still read p1.
        let mut frame_ovs = ScenePublishOverrides::default();
        let mut psink = ParamOverrideSink::from_overrides(&mut frame_ovs);
        hook.collect_param_overrides(&mut psink);
        assert_eq!(frame_ovs.param_overrides.as_slice(), &[p1]);

        // Settled notifications must remain intact in the shared snapshot until publish reads them.
        let (mut ovs, mut settled, mut res, mut params) =
            (Vec::new(), Vec::new(), GuestResources::default(), Vec::new());
        assert!(sync.try_read_into(&mut ovs, &mut settled, &mut res, &mut params).is_some());
        assert_eq!(settled.as_slice(), &[(n, 0b11)]);

        // A newer publish must also refresh cached_params without requiring collect_publish_overrides.
        let p2 = NvParamOverride::f32(n, 0xAA, 2.75);
        sync.publish(&[], &[], &GuestResources::default(), &[p2]);
        frame_ovs.clear();
        let mut psink2 = ParamOverrideSink::from_overrides(&mut frame_ovs);
        hook.collect_param_overrides(&mut psink2);
        assert_eq!(frame_ovs.param_overrides.as_slice(), &[p2]);

        // Clearing overrides empties collect_param_overrides immediately.
        sync.clear_if_active();
        frame_ovs.clear();
        let mut psink3 = ParamOverrideSink::from_overrides(&mut frame_ovs);
        hook.collect_param_overrides(&mut psink3);
        assert!(frame_ovs.param_overrides.is_empty());
    }
}
