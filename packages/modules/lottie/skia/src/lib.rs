//! Skia [`SkiaTableSystem`] adapter for `nativeview-lottie` (`nv.lottie`).
//!
//! Steps each node's [`LottiePlaybackState`] on VSync via [`CoalescedWake`], evaluates frames into
//! a reusable per-node [`LottieEvalScratch`] (zero steady-state heap allocations) with property
//! slots, inherited text color, RTL mirroring, gradients, dashes, and track mattes, paints
//! directly onto `skia_safe::Canvas`, and idles at **0 Hz** when paused, scrubbed, finished, or
//! under reduced motion.

#![warn(missing_docs)]

mod paint;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{PluginCanvas, SkiaPaintPhase, SkiaTableSystem};
use nativeview_lottie::{
    read_lottie_node, read_lottie_node_with_slots, Lottie, LottieEvalOptions, LottieEvalScratch,
    LottiePlaybackState, TickDemand,
};
use nativeview_resources::CoalescedWake;
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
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

struct LottieSkiaState {
    nodes: Mutex<HashMap<NodeId, NodeLottieState>>,
    has_nodes: AtomicBool,
    wake: CoalescedWake,
    test_offset_ns: std::sync::atomic::AtomicU64,
}

impl Default for LottieSkiaState {
    fn default() -> Self {
        Self {
            nodes: Mutex::new(HashMap::new()),
            has_nodes: AtomicBool::new(false),
            wake: CoalescedWake::default(),
            test_offset_ns: std::sync::atomic::AtomicU64::new(0),
        }
    }
}

impl LottieSkiaState {
    #[inline]
    fn now(&self) -> Instant {
        let extra = self.test_offset_ns.load(Ordering::Relaxed);
        if extra == 0 {
            Instant::now()
        } else {
            Instant::now() + Duration::from_nanos(extra)
        }
    }

    fn advance_test_clock(&self, delta: Duration) {
        self.test_offset_ns
            .fetch_add(delta.as_nanos() as u64, Ordering::Relaxed);
    }

    fn is_node_active(&self, store: &NodeStore, node: NodeId) -> bool {
        let Some((cfg, asset)) = read_lottie_node(store, node) else {
            return false;
        };
        let h = asset.header();
        if !self.has_nodes.load(Ordering::Acquire) {
            return LottiePlaybackState::new().wants_tick(
                &cfg,
                h.in_frame,
                h.out_frame,
                h.content_hash,
            );
        }
        let guard = self.nodes.lock().unwrap_or_else(|e| e.into_inner());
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

    fn remove_node(&self, node: NodeId) {
        if !self.has_nodes.load(Ordering::Acquire) {
            return;
        }
        let mut guard = self.nodes.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(&node);
        if guard.is_empty() {
            self.has_nodes.store(false, Ordering::Release);
        }
    }

    fn clear(&self) {
        if self.has_nodes.swap(false, Ordering::AcqRel) {
            self.nodes.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
        self.wake.clear_pending();
    }
}

#[inline]
fn resolve_inherited_text_color(store: &NodeStore, node: NodeId) -> ColorRgba {
    let mut cur = Some(node);
    for _ in 0..nativeview_store::MAX_TREE_DEPTH {
        let Some(n) = cur else {
            break;
        };
        if let Some(row) = store.try_row::<Typography>(n)
            && row.is_color_explicit()
        {
            return ColorRgba::from(row.color());
        }
        cur = store.parent(n).filter(|&p| p != n);
    }
    ColorRgba::from(Rgba::BLACK)
}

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
        if !self.state.has_nodes.load(Ordering::Acquire) {
            return None;
        }
        self.state
            .nodes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&node)
            .map(|st| st.last_frame)
    }

    #[doc(hidden)]
    pub fn advance_test_clock(&self, delta: Duration) {
        self.state.advance_test_clock(delta);
    }
}

impl SkiaTableSystem for LottieSkiaSystem {
    fn slot(&self) -> TableSlot {
        Lottie::slot()
    }

    fn paint_phase(&self) -> SkiaPaintPhase {
        SkiaPaintPhase::Foreground
    }

    fn watched_slots(&self) -> TableSet {
        TableSet(Layout::slot().bit() | Typography::slot().bit())
    }

    fn may_be_time_varying(&self) -> bool {
        true
    }

    fn is_time_varying(&self, store: &NodeStore, node: NodeId) -> bool {
        self.state.is_node_active(store, node)
    }

    fn prepare_batch(&self, store: &NodeStore, dirty: &[NodeId], detached: &[NodeId]) {
        for &node in detached {
            self.state.remove_node(node);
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
                self.state.remove_node(node);
            }
        }
        if any_wake {
            self.state.wake.notify();
        }
    }

    fn may_handle_remove_node(&self) -> bool {
        true
    }

    fn remove_node(&self, node: NodeId) {
        self.state.remove_node(node);
    }

    fn reset(&self) {
        self.state.clear();
    }

    fn set_wake_sink(&self, sink: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.state.wake.set(sink);
    }

    fn clear_wake_pending(&self) {
        self.state.wake.clear_pending();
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
        let now = self.state.now();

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

        let mut guard = self.state.nodes.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.entry(node).or_default();
        self.state.has_nodes.store(true, Ordering::Release);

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
            self.state.wake.notify();
        }
        drew
    }
}
