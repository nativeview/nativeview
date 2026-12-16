//! Host-side [`GuestOverridesTickHook`] reading non-blocking double-buffered publish overrides
//! populated by `GuestVm` whenever `has_overrides == 1` (0-alloc idle steady-state, 0 WASM calls
//! and 0 blocking on the UI thread) alongside host `DeclarativeMotionTickHook`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, TryLockError};

use nativeview_abi::{ColorRgba, GuestTickDemand, NodeId, NvLayoutRect, NvPublishOverride};
use nativeview_engine::{
    AppTickHook, NodePublishOverride, PublishOverrideSink, TickDemand, TickHookWaker, TickPriority,
};
use nativeview_tables::Transform2D;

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
    pub(crate) fn from_guest(demand: GuestTickDemand, now_ms: Option<u64>) -> Self {
        match demand.normalize() {
            GuestTickDemand::Idle => Self::Idle,
            GuestTickDemand::NextFrame => Self::NextFrame,
            GuestTickDemand::AfterMs(ms) => match now_ms {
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
    overrides: Vec<NodePublishOverride>,
    settled: Vec<(NodeId, u32)>,
}

/// Shared non-blocking override coordination state read by [`GuestOverridesTickHook`]
/// with zero allocations and zero mutex locks when idle, and never blocking on `GuestVm`.
pub(crate) struct OverrideSyncState {
    pub(crate) has_overrides: AtomicBool,
    pub(crate) publish_dirty: AtomicBool,
    snapshot: Mutex<OverrideSnapshot>,
    waker: Mutex<Option<TickHookWaker>>,
}

impl OverrideSyncState {
    pub(crate) fn new() -> Self {
        Self {
            has_overrides: AtomicBool::new(false),
            publish_dirty: AtomicBool::new(false),
            snapshot: Mutex::new(OverrideSnapshot::default()),
            waker: Mutex::new(None),
        }
    }

    pub(crate) fn bind_waker(&self, waker: TickHookWaker) {
        *self.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(waker);
    }

    #[inline]
    fn wake_tick_hook(&self) {
        if let Some(w) = self.waker.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            w.wake();
        }
    }

    pub(crate) fn publish(&self, raw_overrides: &[NvPublishOverride], settled: &[(NodeId, u32)]) {
        let mut guard = self.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        guard.overrides.clear();
        guard
            .overrides
            .extend(raw_overrides.iter().copied().map(node_override_from_abi));
        guard.settled.extend_from_slice(settled);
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
        drop(guard);
        self.publish_dirty.store(true, Ordering::Release);
        self.wake_tick_hook();
    }

    pub(crate) fn try_read_into(
        &self,
        out_overrides: &mut Vec<NodePublishOverride>,
        out_settled: &mut Vec<(NodeId, u32)>,
    ) -> bool {
        let mut guard = match self.snapshot.try_lock() {
            Ok(g) => g,
            Err(TryLockError::WouldBlock) => return false,
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
        };
        out_overrides.clear();
        out_overrides.extend_from_slice(&guard.overrides);
        out_settled.clear();
        out_settled.append(&mut guard.settled);
        true
    }
}

#[inline]
fn node_override_from_abi(raw: NvPublishOverride) -> NodePublishOverride {
    NodePublishOverride {
        node: raw.node_id,
        mask: raw.mask,
        background: ColorRgba::from_u32(raw.background),
        border_color: ColorRgba::from_u32(raw.border_color),
        border_radius: raw.border_radius,
        opacity: raw.opacity,
        text_color: ColorRgba::from_u32(raw.text_color),
        transform: Transform2D {
            translate_x: raw.translate_x,
            translate_y: raw.translate_y,
            scale_x: raw.scale_x,
            scale_y: raw.scale_y,
            rotate_deg: raw.rotate_deg,
            origin_x: raw.origin_x,
            origin_y: raw.origin_y,
        },
        rect: NvLayoutRect {
            x: raw.rect_x,
            y: raw.rect_y,
            width: raw.rect_width,
            height: raw.rect_height,
        },
        clip_rect: NvLayoutRect {
            x: raw.clip_x,
            y: raw.clip_y,
            width: raw.clip_width,
            height: raw.clip_height,
        },
        clip_radius: raw.clip_radius,
    }
}

/// [`AppTickHook`] registered automatically by [`super::WasmGuestApp::install_tick_hooks`].
///
/// When `has_overrides == false` (idle steady state), every method performs at most one atomic
/// load with zero heap allocations, zero mutex acquisitions, and zero WASM invocations.
/// When `has_overrides == true`, it reads the latest snapshot published by `GuestVm` via a
/// non-blocking `try_lock`, never blocking the UI thread on guest WASM execution.
pub(crate) struct GuestOverridesTickHook {
    sync: Arc<OverrideSyncState>,
    waker: Option<TickHookWaker>,
    cached_overrides: Vec<NodePublishOverride>,
    settled_scratch: Vec<(NodeId, u32)>,
}

impl GuestOverridesTickHook {
    pub(crate) fn new(sync: Arc<OverrideSyncState>) -> Self {
        Self {
            sync,
            waker: None,
            cached_overrides: Vec::new(),
            settled_scratch: Vec::new(),
        }
    }
}

impl AppTickHook for GuestOverridesTickHook {
    const PRIORITY: TickPriority = TickPriority::MOTION;

    #[inline]
    fn demand(&self) -> TickDemand {
        if self.sync.has_overrides.load(Ordering::Acquire) {
            TickDemand::NextFrame
        } else {
            TickDemand::Idle
        }
    }

    #[inline]
    fn tick(&mut self, _dt_s: f32, _now_ms: u64) -> TickDemand {
        if !self.sync.has_overrides.load(Ordering::Acquire) {
            return TickDemand::Idle;
        }
        TickDemand::NextFrame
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
            return;
        }
        self.settled_scratch.clear();
        let _ = self
            .sync
            .try_read_into(&mut self.cached_overrides, &mut self.settled_scratch);
        for ov in &self.cached_overrides {
            out.emit(ov);
        }
        for &(node, mask) in &self.settled_scratch {
            out.settled(node, mask);
        }
    }

    fn on_scene_reset(&mut self) {
        self.sync.clear_if_active();
        self.cached_overrides.clear();
        self.settled_scratch.clear();
    }

    fn bind_waker(&mut self, waker: TickHookWaker) {
        self.sync.bind_waker(waker.clone());
        self.waker = Some(waker);
    }
}
