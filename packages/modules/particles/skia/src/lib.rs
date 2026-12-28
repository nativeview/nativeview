//! Skia [`SkiaTableSystem`] adapter for `nativeview-particles` (`nv.particles`).
//!
//! Steps each emitter node's zero-allocation [`ParticlePool`] on VSync via [`CoalescedWake`],
//! paints Confetti (with 3D tumble foreshortening), Circle, Star, Sparkle, and Ring shapes in
//! `SkiaPaintPhase::Foreground`, and returns to **0 Hz at rest** (`is_time_varying == false`
//! and no further wakes once all active particles expire and streaming is off).

#![warn(missing_docs)]

use std::sync::Arc;
use std::time::Duration;

use nativeview_backend_skia::{PluginCanvas, SkiaTableSystem};
use nativeview_particles::{
    read_particle_config, EmissionMode, Particle, ParticleConfig, ParticlePool, ParticleShape,
    Particles,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::Layout;
use skia_safe::{Color, Paint, PaintStyle, PathBuilder, Rect};

use nativeview_particles::TimedNodeEmitter as NodeEmitterState;

#[derive(Default)]
struct ParticlesSkiaState {
    inner: nativeview_resources::TimedNodeStates<NodeEmitterState>,
}

impl ParticlesSkiaState {
    fn is_node_active(&self, store: &NodeStore, node: NodeId) -> bool {
        let Some(cfg) = read_particle_config(store, node) else {
            return false;
        };
        if cfg.paused() {
            return false;
        }
        if cfg.mode == EmissionMode::Stream && cfg.birth_rate > 0.0 {
            return true;
        }
        if !self.inner.has_nodes() {
            return cfg.burst_seq > 0;
        }
        let guard = self.inner.lock_nodes();
        match guard.get(&node) {
            Some(st) => st.active_cache || cfg.burst_seq > st.pool.last_burst_seq(),
            None => cfg.burst_seq > 0,
        }
    }
}

/// [`SkiaTableSystem`] rendering [`Particles`] (`nv.particles`) directly onto Skia canvases.
#[derive(Clone, Default)]
pub struct ParticlesSkiaSystem {
    state: Arc<ParticlesSkiaState>,
}

impl ParticlesSkiaSystem {
    /// Creates a new [`ParticlesSkiaSystem`].
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the number of currently active particles for `node` (0 if idle or unknown).
    #[must_use]
    pub fn active_count(&self, node: NodeId) -> usize {
        if !self.state.inner.has_nodes() {
            return 0;
        }
        self.state
            .inner
            .lock_nodes()
            .get(&node)
            .map_or(0, |st| st.pool.active_count())
    }

    #[doc(hidden)]
    pub fn advance_test_clock(&self, delta: Duration) {
        self.state.inner.advance_test_clock(delta);
    }
}

fn draw_particle(canvas: &skia_safe::Canvas, p: &Particle, paint: &mut Paint) {
    let alpha = (p.alpha() * f32::from(p.color.a())).round().clamp(0.0, 255.0) as u8;
    if alpha == 0 {
        return;
    }
    let scale = p.life_scale();
    let sz = p.size * scale;
    if sz <= 0.25 {
        return;
    }

    canvas.save();
    canvas.translate((p.x, p.y));
    canvas.rotate(p.rotation.to_degrees(), None);

    match p.shape {
        ParticleShape::Confetti => {
            let tumble = p.tumble_scale_x();
            // Subtle backface shading as the ribbon tumbles edge-on.
            let shade = 0.72 + 0.28 * tumble;
            let r = (f32::from(p.color.r()) * shade).round() as u8;
            let g = (f32::from(p.color.g()) * shade).round() as u8;
            let b = (f32::from(p.color.b()) * shade).round() as u8;
            paint.set_style(PaintStyle::Fill);
            paint.set_color(Color::from_argb(alpha, r, g, b));
            let hw = sz * 0.34 * tumble;
            let hh = sz * 0.62;
            canvas.draw_rect(Rect::from_ltrb(-hw, -hh, hw, hh), paint);
        }
        ParticleShape::Circle => {
            paint.set_style(PaintStyle::Fill);
            paint.set_color(Color::from_argb(alpha, p.color.r(), p.color.g(), p.color.b()));
            let radius = sz * 0.50;
            canvas.draw_circle((0.0, 0.0), radius, paint);
            if radius >= 3.0 {
                // Specular highlight glint for coin/bubble depth.
                let glint_a = ((f32::from(alpha) * 0.45).round() as u8).max(1);
                paint.set_color(Color::from_argb(glint_a, 255, 255, 255));
                canvas.draw_circle((-radius * 0.28, -radius * 0.28), radius * 0.26, paint);
            }
        }
        ParticleShape::Star => {
            paint.set_style(PaintStyle::Fill);
            paint.set_color(Color::from_argb(alpha, p.color.r(), p.color.g(), p.color.b()));
            let outer = sz * 0.62;
            let inner = outer * 0.42;
            let mut pb = PathBuilder::new();
            for i in 0..10 {
                let rad = if i % 2 == 0 { outer } else { inner };
                let theta = -core::f32::consts::FRAC_PI_2
                    + (i as f32) * (core::f32::consts::PI / 5.0);
                let pt = (theta.cos() * rad, theta.sin() * rad);
                if i == 0 {
                    pb.move_to(pt);
                } else {
                    pb.line_to(pt);
                }
            }
            pb.close();
            let path = pb.detach();
            canvas.draw_path(&path, paint);
        }
        ParticleShape::Sparkle => {
            paint.set_style(PaintStyle::Fill);
            paint.set_color(Color::from_argb(alpha, p.color.r(), p.color.g(), p.color.b()));
            let outer = sz * 0.68;
            let inner = outer * 0.22;
            let mut pb = PathBuilder::new();
            for i in 0..8 {
                let rad = if i % 2 == 0 { outer } else { inner };
                let theta = (i as f32) * core::f32::consts::FRAC_PI_4;
                let pt = (theta.cos() * rad, theta.sin() * rad);
                if i == 0 {
                    pb.move_to(pt);
                } else {
                    pb.line_to(pt);
                }
            }
            pb.close();
            let path = pb.detach();
            canvas.draw_path(&path, paint);
            // Luminous center point.
            let core_a = ((f32::from(alpha) * 0.7).round() as u8).max(1);
            paint.set_color(Color::from_argb(core_a, 255, 255, 255));
            canvas.draw_circle((0.0, 0.0), inner * 0.85, paint);
        }
        ParticleShape::Ring => {
            paint.set_style(PaintStyle::Stroke);
            paint.set_stroke_width((sz * 0.18).max(1.5));
            paint.set_color(Color::from_argb(alpha, p.color.r(), p.color.g(), p.color.b()));
            canvas.draw_circle((0.0, 0.0), sz * 0.52, paint);
        }
    }

    canvas.restore();
}

impl nativeview_backend_skia::CompositorTableSystem for ParticlesSkiaSystem {
    fn slot(&self) -> TableSlot {
        Particles::slot()
    }

    fn watched_slots(&self) -> TableSet {
        TableSet(Layout::slot().bit())
    }

    fn prepare_batch(&self, store: &NodeStore, dirty: &[NodeId], detached: &[NodeId]) {
        for &node in detached {
            self.state.inner.remove_node(node);
        }
        let mut any_wake = false;
        for &node in dirty {
            if let Some(cfg) = read_particle_config(store, node) {
                if !cfg.paused()
                    && ((cfg.mode == EmissionMode::Stream && cfg.birth_rate > 0.0)
                        || cfg.burst_seq > 0)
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

impl SkiaTableSystem for ParticlesSkiaSystem {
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
        let Some(cfg) = read_particle_config(store, node) else {
            return false;
        };
        let (w, h) = (target.width(), target.height());
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return false;
        }

        let now = self.state.inner.now();
        let mut guard = self.state.inner.lock_nodes();
        let entry = guard.entry(node).or_insert_with(|| NodeEmitterState::new(node));
        self.state.inner.mark_has_nodes();

        let bursted = entry.pool.sync_config(&cfg, w, h);
        let dt_s = if bursted && entry.last_tick.is_none() {
            // Fresh burst: advance by a tiny initial tick so particles appear immediately on frame 1.
            0.016
        } else if let Some(prev) = entry.last_tick {
            now.saturating_duration_since(prev).as_secs_f32()
        } else {
            0.016
        };
        entry.last_tick = Some(now);
        let demand = entry.pool.step(&cfg, dt_s, w, h);
        let still_active = matches!(demand, nativeview_particles::TickDemand::NextFrame);
        entry.active_cache = still_active;

        if !still_active {
            entry.last_tick = None;
        }

        let particles = entry.pool.particles();
        let drew = !particles.is_empty();
        if drew {
            let canvas = target.canvas();
            let clip = cfg.clip_to_bounds();
            if clip {
                canvas.save();
                canvas.clip_rect(Rect::from_xywh(0.0, 0.0, w, h), None, Some(true));
            }
            let mut paint = Paint::default();
            paint.set_anti_alias(true);
            for p in particles {
                draw_particle(canvas, p, &mut paint);
            }
            if clip {
                canvas.restore();
            }
        }
        drop(guard);

        if still_active {
            self.state.inner.wake().notify();
        }
        drew
    }
}

/// Convenience helper for stepping a standalone [`ParticleConfig`] inside tests or headless previews.
#[inline]
pub fn paint_pool_onto_canvas(
    canvas: &skia_safe::Canvas,
    pool: &ParticlePool,
    cfg: &ParticleConfig,
    width: f32,
    height: f32,
) {
    if pool.active_count() == 0 {
        return;
    }
    if cfg.clip_to_bounds() {
        canvas.save();
        canvas.clip_rect(Rect::from_xywh(0.0, 0.0, width, height), None, Some(true));
    }
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    for p in pool.particles() {
        draw_particle(canvas, p, &mut paint);
    }
    if cfg.clip_to_bounds() {
        canvas.restore();
    }
}
