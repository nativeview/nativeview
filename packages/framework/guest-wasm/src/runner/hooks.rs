//! Host-side [`GuestOverridesTickHook`] reading non-blocking double-buffered publish overrides
//! populated by `GuestVm` whenever `has_overrides == 1` (0-alloc idle steady-state, 0 WASM calls
//! and 0 blocking on the UI thread) alongside host `DeclarativeMotionTickHook`.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use nativeview_abi::NodeId;
use nativeview_engine::{
    AppTickHook, NodePublishOverride, PublishOverrideSink, TickDemand, TickHookWaker, TickPriority,
};

use super::calls::OverrideSyncState;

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
        self.waker = Some(waker);
    }
}
