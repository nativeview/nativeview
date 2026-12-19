//! Skia [`SkiaTableSystem`] adapter for `nativeview-lottie` (`nv.lottie`).
//!
//! Steps each node's [`LottiePlaybackState`] on VSync via [`CoalescedWake`], evaluates frames into
//! a reusable per-node [`LottieEvalScratch`] (zero steady-state heap allocations), paints directly
//! onto `skia_safe::Canvas`, and idles at **0 Hz** when paused, scrubbed, finished, or under
//! reduced motion.

#![warn(missing_docs)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(test)]
use std::time::Duration;
use std::time::Instant;

use nativeview_backend_skia::{PluginCanvas, SkiaPaintPhase, SkiaTableSystem};
use nativeview_lottie::{
    compute_fit_transform, read_lottie_node, DrawPaint, Lottie, LottieEvalScratch, LottieFillRule,
    LottieFit, LottiePlaybackState, LottieStrokeCap, LottieStrokeJoin, PathCmd, TickDemand,
};
use nativeview_resources::CoalescedWake;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::Layout;
use skia_safe::paint::{Cap, Join};
use skia_safe::{Color, Matrix, Paint, PaintStyle, PathBuilder, PathFillType, Rect};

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
    #[cfg(test)]
    test_offset_ns: std::sync::atomic::AtomicU64,
}

impl Default for LottieSkiaState {
    fn default() -> Self {
        Self {
            nodes: Mutex::new(HashMap::new()),
            has_nodes: AtomicBool::new(false),
            wake: CoalescedWake::default(),
            #[cfg(test)]
            test_offset_ns: std::sync::atomic::AtomicU64::new(0),
        }
    }
}

impl LottieSkiaState {
    #[inline]
    fn now(&self) -> Instant {
        #[cfg(test)]
        {
            let extra = self.test_offset_ns.load(Ordering::Relaxed);
            Instant::now() + Duration::from_nanos(extra)
        }
        #[cfg(not(test))]
        {
            Instant::now()
        }
    }

    #[cfg(test)]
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
            return LottiePlaybackState::new().wants_tick(&cfg, h.in_frame, h.out_frame, h.content_hash);
        }
        let guard = self.nodes.lock().unwrap_or_else(|e| e.into_inner());
        match guard.get(&node) {
            Some(st) => st
                .playback
                .wants_tick(&cfg, h.in_frame, h.out_frame, h.content_hash),
            None => LottiePlaybackState::new().wants_tick(&cfg, h.in_frame, h.out_frame, h.content_hash),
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

    #[cfg(test)]
    pub(crate) fn advance_test_clock(&self, delta: Duration) {
        self.state.advance_test_clock(delta);
    }
}

/// Paints evaluated [`LottieEvalScratch`] commands onto `canvas` inside `[0, 0, w, h]`.
pub fn paint_scratch_onto_canvas(
    canvas: &skia_safe::Canvas,
    scratch: &LottieEvalScratch,
    comp_w: f32,
    comp_h: f32,
    dst_w: f32,
    dst_h: f32,
    fit: LottieFit,
) -> bool {
    if scratch.commands().is_empty() {
        return false;
    }
    let xf = compute_fit_transform(comp_w, comp_h, dst_w, dst_h, fit);
    canvas.save();
    canvas.clip_rect(Rect::from_xywh(0.0, 0.0, dst_w, dst_h), None, Some(true));
    let mat = Matrix::new_all(xf.a, xf.c, xf.tx, xf.b, xf.d, xf.ty, 0.0, 0.0, 1.0);
    canvas.concat(&mat);

    let mut paint = Paint::default();
    paint.set_anti_alias(true);

    for cmd in scratch.commands() {
        let mut pb = PathBuilder::new();
        for &pc in scratch.path_cmds_for(cmd) {
            match pc {
                PathCmd::MoveTo(x, y) => {
                    pb.move_to((x, y));
                }
                PathCmd::LineTo(x, y) => {
                    pb.line_to((x, y));
                }
                PathCmd::CubicTo(x1, y1, x2, y2, x3, y3) => {
                    pb.cubic_to((x1, y1), (x2, y2), (x3, y3));
                }
                PathCmd::Close => {
                    pb.close();
                }
            }
        }
        let mut path = pb.detach();
        match cmd.paint {
            DrawPaint::Fill { color, rule } => {
                path.set_fill_type(match rule {
                    LottieFillRule::NonZero => PathFillType::Winding,
                    LottieFillRule::EvenOdd => PathFillType::EvenOdd,
                });
                paint.set_style(PaintStyle::Fill);
                paint.set_color(Color::from_argb(color.a, color.r, color.g, color.b));
                canvas.draw_path(&path, &paint);
            }
            DrawPaint::Stroke {
                color,
                width,
                cap,
                join,
                miter_limit,
            } => {
                paint.set_style(PaintStyle::Stroke);
                paint.set_stroke_width(width);
                paint.set_stroke_cap(match cap {
                    LottieStrokeCap::Butt => Cap::Butt,
                    LottieStrokeCap::Round => Cap::Round,
                    LottieStrokeCap::Square => Cap::Square,
                });
                paint.set_stroke_join(match join {
                    LottieStrokeJoin::Miter => Join::Miter,
                    LottieStrokeJoin::Round => Join::Round,
                    LottieStrokeJoin::Bevel => Join::Bevel,
                });
                paint.set_stroke_miter(miter_limit);
                paint.set_color(Color::from_argb(color.a, color.r, color.g, color.b));
                canvas.draw_path(&path, &paint);
            }
        }
    }

    canvas.restore();
    true
}

impl SkiaTableSystem for LottieSkiaSystem {
    fn slot(&self) -> TableSlot {
        Lottie::slot()
    }

    fn paint_phase(&self) -> SkiaPaintPhase {
        SkiaPaintPhase::Foreground
    }

    fn watched_slots(&self) -> TableSet {
        TableSet(Layout::slot().bit())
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
                    || LottiePlaybackState::new()
                        .wants_tick(&cfg, h.in_frame, h.out_frame, h.content_hash)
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
        let Some((cfg, asset)) = read_lottie_node(store, node) else {
            return false;
        };
        let (w, h) = (target.width(), target.height());
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return false;
        }
        let hdr = asset.header();
        let now = self.state.now();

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

        entry.scratch.evaluate_frame(asset, step.frame);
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

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::{ColorRgba, SurfaceId};
    use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_lottie::{LottieAsset, LottieLoopMode, LottieSpec};
    use nativeview_store::{ChangeSet, Length};
    use nativeview_tables::tables::{register_core_tables, Layout};

    const CHECKMARK_JSON: &str = r#"{
      "v": "5.9.0", "fr": 60, "ip": 0, "op": 60, "w": 120, "h": 120,
      "layers": [{
        "ty": 4, "ind": 1, "ip": 0, "op": 60, "st": 0,
        "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[60,60]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
        "shapes": [{
          "ty": "gr",
          "it": [
            {"ty":"sh","ks":{"a":0,"k":{"v":[[-32,4],[-8,28],[36,-24]],"i":[[0,0],[0,0],[0,0]],"o":[[0,0],[0,0],[0,0]],"c":false}}},
            {"ty":"st","c":{"a":0,"k":[0.13,0.77,0.37,1]},"o":{"a":0,"k":100},"w":{"a":0,"k":12},"lc":2,"lj":2,"ml":4},
            {"ty":"tm","s":{"a":0,"k":0},"e":{"a":1,"k":[{"t":0,"s":[0]},{"t":60,"s":[100]}]},"o":{"a":0,"k":0},"m":1},
            {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
          ]
        }]
      }]
    }"#;

    fn count_bright_pixels(buf: &PixelBuffer, w: u32, h: u32) -> usize {
        let mut n = 0usize;
        for y in 0..h {
            for x in 0..w {
                if let Some((r, g, b)) = buf.get_rgb(x, y)
                    && (r > 15 || g > 15 || b > 15)
                {
                    n += 1;
                }
            }
        }
        n
    }

    #[test]
    fn skia_scrub_renders_distinct_frames_and_idles_at_rest() {
        register_core_tables();
        let asset = LottieAsset::from_json(CHECKMARK_JSON).expect("parse checkmark");
        let sys = LottieSkiaSystem::new();
        let mut backend = SkiaBackend::new();
        backend.register_table_system(sys.clone());
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 160.0,
                height: 160.0,
                scale_factor: 1.0,
            },
        );

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(160.0))
            .height(Length::points(160.0));
        let node = tx.create();
        tx.edit::<Layout>(node)
            .width(Length::points(160.0))
            .height(Length::points(160.0));
        LottieSpec::new(asset.clone())
            .progress(Some(0.0))
            .apply_to(&mut tx, node);
        tx.set_children(NodeId::ROOT, &[node]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("commit 0%");

        let mut surface = CpuSkiaSurface::new_with_scale(160, 160, 1.0).expect("cpu surface");
        let mut buf = PixelBuffer::new(160, 160);

        let render = |backend: &SkiaBackend, store: &NodeStore, surface: &mut CpuSkiaSurface, buf: &mut PixelBuffer| -> usize {
            let (scene, reg) = backend.scene_paint_parts();
            surface
                .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((store, reg)))
                .expect("render");
            surface.copy_to_pixel_buffer(buf).expect("readback");
            count_bright_pixels(buf, 160, 160)
        };

        let px0 = render(&backend, &store, &mut surface, &mut buf);
        assert!(!sys.is_time_varying(&store, node), "scrubbed node must be 0 Hz idle");

        // Scrub to 50%
        {
            let mut tx = store.tx();
            LottieSpec::new(asset.clone())
                .progress(Some(0.5))
                .apply_to(&mut tx, node);
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("commit 50%");
        }
        let px50 = render(&backend, &store, &mut surface, &mut buf);

        // Scrub to 100%
        {
            let mut tx = store.tx();
            LottieSpec::new(asset.clone())
                .progress(Some(1.0))
                .apply_to(&mut tx, node);
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("commit 100%");
        }
        let px100 = render(&backend, &store, &mut surface, &mut buf);

        assert!(px50 > px0 + 150, "50% trim ({px50}) must paint much more than 0% ({px0})");
        assert!(px100 > px50 + 150, "100% trim ({px100}) must paint much more than 50% ({px50})");

        // Switch to Once playback and advance past end -> returns to 0 Hz idle.
        {
            let mut tx = store.tx();
            LottieSpec::new(asset)
                .playing(true)
                .loop_mode(LottieLoopMode::Once)
                .progress(None)
                .play_seq(1)
                .apply_to(&mut tx, node);
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("commit once");
        }
        assert!(sys.is_time_varying(&store, node));
        for _ in 0..30 {
            sys.advance_test_clock(Duration::from_millis(50));
            let _ = render(&backend, &store, &mut surface, &mut buf);
        }
        assert!(!sys.is_time_varying(&store, node), "Once playback must return to 0 Hz idle");
    }
}
