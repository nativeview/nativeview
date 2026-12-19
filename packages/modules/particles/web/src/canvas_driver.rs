//! `wasm32` Canvas2D particle renderer + shared `requestAnimationFrame` driver (0 Hz at rest).

use std::cell::RefCell;
use std::collections::HashMap;

use nativeview_particles::{
    EmissionMode, Particle, ParticleConfig, ParticlePool, ParticleShape,
    PARTICLE_FLAG_REDUCED_MOTION,
};
use nativeview_store::NodeId;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, Element, HtmlCanvasElement};

#[wasm_bindgen(inline_js = "
let rafId = 0;
let rafCb = null;

export function nv_web_particles_arm_raf(onFrame) {
  if (typeof window === 'undefined' || typeof window.requestAnimationFrame !== 'function') return;
  rafCb = onFrame;
  if (rafId !== 0) return;
  const step = (ts) => {
    rafId = 0;
    const cb = rafCb;
    if (!cb) return;
    let keep = false;
    try { keep = !!cb(ts); } catch (_) { keep = false; }
    if (keep && rafCb === cb && rafId === 0) {
      rafId = window.requestAnimationFrame(step);
    }
  };
  rafId = window.requestAnimationFrame(step);
}

export function nv_web_particles_disarm_raf() {
  rafCb = null;
  if (rafId !== 0) {
    if (typeof window !== 'undefined' && typeof window.cancelAnimationFrame === 'function') {
      try { window.cancelAnimationFrame(rafId); } catch (_) {}
    }
    rafId = 0;
  }
}

export function nv_web_particles_prefers_reduced_motion() {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return false;
  try {
    return !!window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  } catch (_) {
    return false;
  }
}
")]
extern "C" {
    fn nv_web_particles_arm_raf(on_frame: &js_sys::Function);
    fn nv_web_particles_disarm_raf();
    fn nv_web_particles_prefers_reduced_motion() -> bool;
}

struct MountedEmitter {
    canvas: HtmlCanvasElement,
    ctx2d: Option<CanvasRenderingContext2d>,
    config: ParticleConfig,
    pool: ParticlePool,
    last_ts_ms: Option<f64>,
    backing_w: u32,
    backing_h: u32,
    last_reported_active: Option<bool>,
}

struct DriverState {
    emitters: HashMap<(u64, NodeId), MountedEmitter>,
    raf_closure: Option<Closure<dyn FnMut(f64) -> bool>>,
    raf_armed: bool,
}

impl Default for DriverState {
    fn default() -> Self {
        Self {
            emitters: HashMap::new(),
            raf_closure: None,
            raf_armed: false,
        }
    }
}

thread_local! {
    static DRIVER: RefCell<DriverState> = RefCell::new(DriverState::default());
}

pub(crate) fn ensure_canvas(existing: Option<Element>) -> Option<HtmlCanvasElement> {
    if let Some(el) = existing
        && let Ok(canvas) = el.dyn_into::<HtmlCanvasElement>()
    {
        return Some(canvas);
    }
    let doc = web_sys::window()?.document()?;
    let el = doc.create_element("canvas").ok()?;
    let canvas: HtmlCanvasElement = el.dyn_into().ok()?;
    let _ = canvas.set_attribute(
        "style",
        "position:absolute;inset:0;width:100%;height:100%;pointer-events:none;display:block;",
    );
    let _ = canvas.set_attribute("aria-hidden", "true");
    Some(canvas)
}

fn measure_canvas_css(canvas: &HtmlCanvasElement) -> (f32, f32, f64) {
    let dpr = web_sys::window()
        .map(|w| w.device_pixel_ratio())
        .filter(|d| d.is_finite() && *d > 0.0)
        .unwrap_or(1.0)
        .clamp(1.0, 4.0);
    let cw = canvas.client_width() as f32;
    let ch = canvas.client_height() as f32;
    if cw > 0.5 && ch > 0.5 {
        return (cw, ch, dpr);
    }
    if let Some(parent) = canvas.parent_element() {
        let pw = parent.client_width() as f32;
        let ph = parent.client_height() as f32;
        if pw > 0.5 && ph > 0.5 {
            return (pw, ph, dpr);
        }
    }
    (320.0, 200.0, dpr)
}

fn with_effective_reduced_motion(mut cfg: ParticleConfig) -> ParticleConfig {
    if nv_web_particles_prefers_reduced_motion() {
        cfg.flags |= PARTICLE_FLAG_REDUCED_MOTION;
    }
    cfg
}

pub(crate) fn sync_node(
    system_id: u64,
    node: NodeId,
    canvas: HtmlCanvasElement,
    raw_cfg: ParticleConfig,
) {
    let cfg = with_effective_reduced_motion(raw_cfg);
    let (w, h, dpr) = measure_canvas_css(&canvas);
    let should_arm = DRIVER.with(|cell| {
        let mut st = cell.borrow_mut();
        let entry = st
            .emitters
            .entry((system_id, node))
            .or_insert_with(|| {
                let ctx2d = canvas
                    .get_context("2d")
                    .ok()
                    .flatten()
                    .and_then(|c| c.dyn_into::<CanvasRenderingContext2d>().ok());
                MountedEmitter {
                    canvas: canvas.clone(),
                    ctx2d,
                    config: cfg,
                    pool: ParticlePool::with_salt(u64::from(node.raw())),
                    last_ts_ms: None,
                    backing_w: 0,
                    backing_h: 0,
                    last_reported_active: None,
                }
            });
        if entry.canvas != canvas {
            entry.canvas = canvas;
            entry.ctx2d = entry
                .canvas
                .get_context("2d")
                .ok()
                .flatten()
                .and_then(|c| c.dyn_into::<CanvasRenderingContext2d>().ok());
            entry.backing_w = 0;
            entry.backing_h = 0;
        }
        entry.config = cfg;
        let bursted = entry.pool.sync_config(&cfg, w, h);
        if bursted {
            // Step a small initial tick & draw immediately so frame 1 shows particles right away.
            let _ = entry.pool.step(&cfg, 0.016, w, h);
            render_emitter(entry, w, h, dpr);
            entry.last_ts_ms = None;
        }
        update_active_attr(entry);
        st.emitters.values().any(|e| {
            e.pool.is_active()
                || (!e.config.paused()
                    && e.config.mode == EmissionMode::Stream
                    && e.config.birth_rate > 0.0)
        })
    });

    if should_arm {
        ensure_raf_armed();
    }
}

pub(crate) fn remove_node(system_id: u64, node: NodeId) {
    DRIVER.with(|cell| {
        let mut st = cell.borrow_mut();
        st.emitters.remove(&(system_id, node));
        if !st.emitters.values().any(|e| e.pool.is_active()) && st.raf_armed {
            st.raf_armed = false;
            nv_web_particles_disarm_raf();
        }
    });
}

pub(crate) fn clear_system(system_id: u64) {
    DRIVER.with(|cell| {
        let mut st = cell.borrow_mut();
        st.emitters.retain(|(sid, _), _| *sid != system_id);
        if !st.emitters.values().any(|e| e.pool.is_active()) && st.raf_armed {
            st.raf_armed = false;
            nv_web_particles_disarm_raf();
        }
    });
}

fn ensure_raf_armed() {
    DRIVER.with(|cell| {
        let mut st = cell.borrow_mut();
        if st.raf_armed {
            return;
        }
        if st.raf_closure.is_none() {
            st.raf_closure = Some(Closure::wrap(Box::new(step_raf) as Box<dyn FnMut(f64) -> bool>));
        }
        st.raf_armed = true;
        if let Some(cb) = st.raf_closure.as_ref() {
            nv_web_particles_arm_raf(cb.as_ref().unchecked_ref());
        }
    });
}

fn step_raf(ts_ms: f64) -> bool {
    DRIVER.with(|cell| {
        let mut st = cell.borrow_mut();
        let mut any_active = false;
        let reduced_media = nv_web_particles_prefers_reduced_motion();

        for entry in st.emitters.values_mut() {
            if !entry.canvas.is_connected() {
                entry.pool.clear_particles();
                entry.last_ts_ms = None;
                continue;
            }
            let mut cfg = entry.config;
            if reduced_media {
                cfg.flags |= PARTICLE_FLAG_REDUCED_MOTION;
            }
            if !entry.pool.is_active() {
                entry.last_ts_ms = None;
                update_active_attr(entry);
                continue;
            }
            let (w, h, dpr) = measure_canvas_css(&entry.canvas);
            let dt_s = match entry.last_ts_ms {
                Some(prev) if ts_ms >= prev => ((ts_ms - prev) * 0.001) as f32,
                _ => 1.0 / 60.0,
            };
            entry.last_ts_ms = Some(ts_ms);

            let demand = entry.pool.step(&cfg, dt_s, w, h);
            render_emitter(entry, w, h, dpr);
            update_active_attr(entry);

            if matches!(demand, nativeview_particles::TickDemand::NextFrame) {
                any_active = true;
            } else {
                entry.last_ts_ms = None;
            }
        }

        if !any_active {
            st.raf_armed = false;
        }
        any_active
    })
}

fn update_active_attr(entry: &mut MountedEmitter) {
    let active = entry.pool.is_active();
    if entry.last_reported_active == Some(active) {
        return;
    }
    entry.last_reported_active = Some(active);
    if let Some(parent) = entry.canvas.parent_element() {
        let _ = parent.set_attribute("data-nv-particles-active", if active { "true" } else { "false" });
    }
}

fn render_emitter(entry: &mut MountedEmitter, css_w: f32, css_h: f32, dpr: f64) {
    let Some(ctx) = entry.ctx2d.as_ref() else {
        return;
    };
    let target_w = ((f64::from(css_w) * dpr).round() as u32).clamp(1, 4096);
    let target_h = ((f64::from(css_h) * dpr).round() as u32).clamp(1, 4096);
    if entry.backing_w != target_w || entry.backing_h != target_h {
        entry.canvas.set_width(target_w);
        entry.canvas.set_height(target_h);
        entry.backing_w = target_w;
        entry.backing_h = target_h;
    }
    let _ = ctx.set_transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0);
    ctx.clear_rect(0.0, 0.0, f64::from(css_w), f64::from(css_h));

    for p in entry.pool.particles() {
        draw_particle_2d(ctx, p);
    }
}

fn draw_particle_2d(ctx: &CanvasRenderingContext2d, p: &Particle) {
    let alpha = (p.alpha() * (f32::from(p.color.a()) / 255.0)).clamp(0.0, 1.0);
    if alpha <= 0.004 {
        return;
    }
    let sz = f64::from(p.size * p.life_scale());
    if sz <= 0.25 {
        return;
    }

    ctx.save();
    let _ = ctx.translate(f64::from(p.x), f64::from(p.y));
    let _ = ctx.rotate(f64::from(p.rotation));
    ctx.set_global_alpha(f64::from(alpha));

    match p.shape {
        ParticleShape::Confetti => {
            let tumble = p.tumble_scale_x();
            let shade = 0.72 + 0.28 * tumble;
            let r = (f32::from(p.color.r()) * shade).round() as u8;
            let g = (f32::from(p.color.g()) * shade).round() as u8;
            let b = (f32::from(p.color.b()) * shade).round() as u8;
            ctx.set_fill_style_str(&format!("rgb({r},{g},{b})"));
            let w = sz * 0.68 * f64::from(tumble);
            let h = sz * 1.24;
            ctx.fill_rect(-w * 0.5, -h * 0.5, w, h);
        }
        ParticleShape::Circle => {
            ctx.set_fill_style_str(&format!(
                "rgb({},{},{})",
                p.color.r(),
                p.color.g(),
                p.color.b()
            ));
            let rad = sz * 0.5;
            ctx.begin_path();
            let _ = ctx.arc(0.0, 0.0, rad, 0.0, core::f64::consts::TAU);
            ctx.fill();
            if rad >= 3.0 {
                ctx.set_global_alpha(f64::from(alpha) * 0.45);
                ctx.set_fill_style_str("#ffffff");
                ctx.begin_path();
                let _ = ctx.arc(-rad * 0.28, -rad * 0.28, rad * 0.25, 0.0, core::f64::consts::TAU);
                ctx.fill();
            }
        }
        ParticleShape::Star => {
            ctx.set_fill_style_str(&format!(
                "rgb({},{},{})",
                p.color.r(),
                p.color.g(),
                p.color.b()
            ));
            let outer = sz * 0.62;
            let inner = outer * 0.42;
            ctx.begin_path();
            for i in 0..10 {
                let rad = if i % 2 == 0 { outer } else { inner };
                let theta = -core::f64::consts::FRAC_PI_2
                    + (i as f64) * (core::f64::consts::PI / 5.0);
                let x = theta.cos() * rad;
                let y = theta.sin() * rad;
                if i == 0 {
                    ctx.move_to(x, y);
                } else {
                    ctx.line_to(x, y);
                }
            }
            ctx.close_path();
            ctx.fill();
        }
        ParticleShape::Sparkle => {
            ctx.set_fill_style_str(&format!(
                "rgb({},{},{})",
                p.color.r(),
                p.color.g(),
                p.color.b()
            ));
            let outer = sz * 0.68;
            let inner = outer * 0.22;
            ctx.begin_path();
            for i in 0..8 {
                let rad = if i % 2 == 0 { outer } else { inner };
                let theta = (i as f64) * core::f64::consts::FRAC_PI_4;
                let x = theta.cos() * rad;
                let y = theta.sin() * rad;
                if i == 0 {
                    ctx.move_to(x, y);
                } else {
                    ctx.line_to(x, y);
                }
            }
            ctx.close_path();
            ctx.fill();
            ctx.set_global_alpha(f64::from(alpha) * 0.7);
            ctx.set_fill_style_str("#ffffff");
            ctx.begin_path();
            let _ = ctx.arc(0.0, 0.0, inner * 0.85, 0.0, core::f64::consts::TAU);
            ctx.fill();
        }
        ParticleShape::Ring => {
            ctx.set_stroke_style_str(&format!(
                "rgb({},{},{})",
                p.color.r(),
                p.color.g(),
                p.color.b()
            ));
            ctx.set_line_width((sz * 0.18).max(1.5));
            ctx.begin_path();
            let _ = ctx.arc(0.0, 0.0, sz * 0.52, 0.0, core::f64::consts::TAU);
            ctx.stroke();
        }
    }

    ctx.restore();
}
