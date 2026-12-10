//! Surface-local frame-clock work ([`ViewFrameTick`]): a capability module that schedules its own
//! deadlines (the Stage 3 gesture engine's long press and double-tap windows) registers once per
//! surface; `ReactiveSurface::tick` / `tick_demand` run and report it. A surface without any
//! does no work.

use nativeview_abi::SurfaceId;
use nativeview_engine::ext::frame::TickDemand;
use nativeview_store::NodeStore;
use smallvec::SmallVec;

use super::EventRegistry;

/// Frame-clock work registered on a surface (see the module docs).
pub trait ViewFrameTick {
    /// Runs what is due at frame-clock `now_ms`; returns `true` when it ran app callbacks.
    fn tick(&mut self, store: &NodeStore, surface: SurfaceId, now_ms: u64) -> bool;

    /// The frame it needs next at frame-clock `now_ms`, running nothing.
    fn demand(&self, now_ms: u64) -> TickDemand;
}

/// The registered [`ViewFrameTick`]s by key.
#[derive(Default)]
pub(crate) struct FrameTicks(SmallVec<[(u64, Box<dyn ViewFrameTick>); 1]>);

impl EventRegistry {
    /// Registers the [`ViewFrameTick`] `make` builds under `key` once per surface (later calls
    /// with the same `key` are no-ops returning `false`).
    pub fn ensure_frame_tick(&mut self, key: u64, make: impl FnOnce() -> Box<dyn ViewFrameTick>) -> bool {
        if self.frame_ticks.0.iter().any(|(k, _)| *k == key) {
            return false;
        }
        self.frame_ticks.0.push((key, make()));
        true
    }

    /// Whether any [`ViewFrameTick`] is registered.
    #[inline]
    pub(crate) fn has_frame_ticks(&self) -> bool {
        !self.frame_ticks.0.is_empty()
    }

    /// Runs every [`ViewFrameTick`] at `now_ms`; `true` when one ran app callbacks.
    pub(crate) fn tick_frame(&mut self, store: &NodeStore, surface: SurfaceId, now_ms: u64) -> bool {
        self.frame_ticks
            .0
            .iter_mut()
            .fold(false, |ran, (_, t)| t.tick(store, surface, now_ms) | ran)
    }

    /// The merged demand of every [`ViewFrameTick`] at `now_ms`.
    pub(crate) fn frame_demand(&self, now_ms: u64) -> TickDemand {
        self.frame_ticks
            .0
            .iter()
            .fold(TickDemand::Idle, |d, (_, t)| d.merge(t.demand(now_ms)))
    }
}
