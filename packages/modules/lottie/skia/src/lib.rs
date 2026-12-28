//! Skia [`SkiaTableSystem`] adapter for `nativeview-lottie` (`nv.lottie`).
//!
//! Steps each node's [`LottiePlaybackState`] on VSync via [`CoalescedWake`], evaluates frames into
//! a reusable per-node [`LottieEvalScratch`] (zero steady-state heap allocations) with property
//! slots, inherited text color, RTL mirroring, gradients, dashes, and track mattes, paints
//! directly onto `skia_safe::Canvas`, and idles at **0 Hz** when paused, scrubbed, finished, or
//! under reduced motion.

#![warn(missing_docs)]

mod paint;

use std::sync::Arc;
use std::time::{Duration, Instant};

use nativeview_backend_skia::{PluginCanvas, SkiaTableSystem};
use nativeview_lottie::{
    read_lottie_node, read_lottie_node_with_slots, Lottie, LottieEvalOptions, LottieEvalScratch,
    LottiePlaybackState, TickDemand,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{is_node_rtl, Layout, Typography};

pub use self::paint::paint_scratch_onto_canvas;

struct NodeLottieState {
    playback: LottiePlaybackState,
    scratch: LottieEvalScratch,
    last_tick: Option<Instant>,
    active_cache: bool,
    last_frame: f32,
}

impl Default for NodeLottieState {
    fn default() -> Self {
        Self {
            playback: LottiePlaybackState::new(),
            scratch: LottieEvalScratch::with_capacity(64, 512),
            last_tick: None,
            active_cache: false,
            last_frame: 0.0,
        }
    }
}

#[derive(Default)]
struct LottieSkiaState {
    inner: nativeview_resources::TimedNodeStates<NodeLottieState>,
}

impl LottieSkiaState {
    fn is_node_active(&self, store: &NodeStore, node: NodeId) -> bool {
        let Some((cfg, asset)) = read_lottie_node(store, node) else {
            return false;
        };
        let h = asset.header();
        if !self.inner.has_nodes() {
            return LottiePlaybackState::new().wants_tick(
                &cfg,
                h.in_frame,
                h.out_frame,
                h.content_hash,
            );
        }
        let guard = self.inner.lock_nodes();
        match guard.get(&node) {
            Some(st) => st
                .playback
                .wants_tick(&cfg, h.in_frame, h.out_frame, h.content_hash),
            None => LottiePlaybackState::new().wants_tick(
                &cfg,
                h.in_frame,
                h.out_frame,
                h.content_hash,
            ),
        }
    }
}

use nativeview_tables::resolve_inherited_text_color;

/// [`SkiaTableSystem`] rendering [`Lottie`] (`nv.lottie`) directly onto Skia canvases.
#[derive(Clone, Default)]
pub struct LottieSkiaSystem {
    state: Arc<LottieSkiaState>,
}

impl LottieSkiaSystem {
    /// Creates a new [`LottieSkiaSystem`].
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the last evaluated frame number for `node`, if painted.
    #[must_use]
    pub fn last_frame(&self, node: NodeId) -> Option<f32> {
        if !self.state.inner.has_nodes() {
            return None;
        }
        self.state
            .inner
            .lock_nodes()
            .get(&node)
            .map(|st| st.last_frame)
    }

    #[doc(hidden)]
    pub fn advance_test_clock(&self, delta: Duration) {
        self.state.inner.advance_test_clock(delta);
    }
}

impl nativeview_backend_skia::CompositorTableSystem for LottieSkiaSystem {
    fn slot(&self) -> TableSlot {
        Lottie::slot()
    }

    fn watched_slots(&self) -> TableSet {
        TableSet(Layout::slot().bit() | Typography::slot().bit())
    }

    fn prepare_batch(&self, store: &NodeStore, dirty: &[NodeId], detached: &[NodeId]) {
        for &node in detached {
            self.state.inner.remove_node(node);
        }
        let mut any_wake = false;
        for &node in dirty {
            if let Some((cfg, asset)) = read_lottie_node(store, node) {
                let h = asset.header();
                if self.state.is_node_active(store, node)
                    || LottiePlaybackState::new().wants_tick(
                        &cfg,
                        h.in_frame,
                        h.out_frame,
                        h.content_hash,
                    )
                {
                    any_wake = true;
                }
            } else {
                self.state.inner.remove_node(node);
            }
        }
        if any_wake {
            self.state.inner.wake().notify();
        }
    }

    fn may_handle_remove_node(&self) -> bool {
        true
    }

    fn remove_node(&self, node: NodeId) {
        self.state.inner.remove_node(node);
    }

    fn reset(&self) {
        self.state.inner.clear();
    }
}

impl SkiaTableSystem for LottieSkiaSystem {
    fn may_be_time_varying(&self) -> bool {
        true
    }

    fn is_time_varying(&self, store: &NodeStore, node: NodeId) -> bool {
        self.state.is_node_active(store, node)
    }

    fn set_wake_sink(&self, sink: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.state.inner.wake().set(sink);
    }

    fn clear_wake_pending(&self) {
        self.state.inner.wake().clear_pending();
    }

    fn composites_src_over(&self) -> bool {
        true
    }

    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        let Some((cfg, asset, slots)) = read_lottie_node_with_slots(store, node) else {
            return false;
        };
        let (w, h) = (target.width(), target.height());
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return false;
        }
        let hdr = asset.header();
        let now = self.state.inner.now();

        let primary_color = cfg.tint_color().or_else(|| {
            if cfg.inherit_text_color() {
                Some(resolve_inherited_text_color(store, node))
            } else {
                None
            }
        });
        let mirror_x = cfg.mirror_directional() && is_node_rtl(store, node);
        let opts = LottieEvalOptions {
            slots,
            primary_color,
            mirror_x,
        };

        let mut guard = self.state.inner.lock_nodes();
        let entry = guard.entry(node).or_default();
        self.state.inner.mark_has_nodes();

        let dt_s = match entry.last_tick {
            Some(prev) => now.saturating_duration_since(prev).as_secs_f32(),
            None => 0.0,
        };
        let step = entry.playback.step(
            &cfg,
            hdr.fps,
            hdr.in_frame,
            hdr.out_frame,
            hdr.content_hash,
            dt_s,
        );
        let still_active = matches!(step.demand, TickDemand::NextFrame);
        entry.active_cache = still_active;
        entry.last_frame = step.frame;
        entry.last_tick = if still_active { Some(now) } else { None };

        entry
            .scratch
            .evaluate_frame_with_options(asset, step.frame, opts);
        let drew = paint_scratch_onto_canvas(
            target.canvas(),
            &entry.scratch,
            hdr.width,
            hdr.height,
            w,
            h,
            cfg.fit,
        );
        drop(guard);

        if still_active {
            self.state.inner.wake().notify();
        }
        drew
    }
}
