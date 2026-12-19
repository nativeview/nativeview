//! `wasm32` Canvas2D Lottie renderer + on-demand `requestAnimationFrame` driver (0 Hz at rest).

use std::cell::RefCell;
use std::collections::HashMap;

use nativeview_backend_web::WebRootEventSinks;
use nativeview_lottie::{
    compute_fit_transform, DrawPaint, LottieAsset, LottieConfig, LottieEvalScratch,
    LottieEventBufExt, LottieFillRule, LottiePlaybackState, LottieStrokeCap, LottieStrokeJoin,
    PathCmd, TickDemand, LOTTIE_REDUCED_MOTION_BIT,
};
use nativeview_store::NodeId;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, CanvasWindingRule, Element, HtmlCanvasElement};

#[wasm_bindgen(inline_js = "
let rafId = 0;
let rafCb = null;

export function nv_web_lottie_arm_raf(onFrame) {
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

export function nv_web_lottie_disarm_raf() {
  rafCb = null;
  if (rafId !== 0) {
    if (typeof window !== 'undefined' && typeof window.cancelAnimationFrame === 'function') {
      try { window.cancelAnimationFrame(rafId); } catch (_) {}
    }
    rafId = 0;
  }
}

export function nv_web_lottie_prefers_reduced_motion() {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return false;
  try {
    return !!window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  } catch (_) {
    return false;
  }
}
")]
extern "C" {
    fn nv_web_lottie_arm_raf(on_frame: &js_sys::Function);
    fn nv_web_lottie_disarm_raf();
    fn nv_web_lottie_prefers_reduced_motion() -> bool;
}

struct MountedLottie {
    canvas: HtmlCanvasElement,
    ctx2d: Option<CanvasRenderingContext2d>,
    config: LottieConfig,
    asset: LottieAsset,
    playback: LottiePlaybackState,
    scratch: LottieEvalScratch,
    last_ts_ms: Option<f64>,
    backing_w: u32,
    backing_h: u32,
    last_reported_active: Option<bool>,
    last_reported_frame_tenths: i32,
}

#[derive(Default)]
struct DriverState {
    players: HashMap<(u64, NodeId), MountedLottie>,
    sinks: HashMap<u64, WebRootEventSinks>,
    raf_closure: Option<Closure<dyn FnMut(f64) -> bool>>,
    raf_armed: bool,
}

thread_local! {
    static DRIVER: RefCell<DriverState> = RefCell::new(DriverState::default());
}

pub(crate) fn set_event_sinks(system_id: u64, sinks: Option<WebRootEventSinks>) {
    DRIVER.with(|cell| {
        let mut st = cell.borrow_mut();
        match sinks {
            Some(s) => {
                st.sinks.insert(system_id, s);
            }
            None => {
                st.sinks.remove(&system_id);
            }
        }
    });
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
    (160.0, 160.0, dpr)
}

fn with_effective_reduced_motion(mut cfg: LottieConfig) -> LottieConfig {
    if nv_web_lottie_prefers_reduced_motion() {
        cfg.flags |= LOTTIE_REDUCED_MOTION_BIT;
    }
    cfg
}

pub(crate) fn sync_node(
    system_id: u64,
    node: NodeId,
    canvas: HtmlCanvasElement,
    raw_cfg: LottieConfig,
    asset: LottieAsset,
) {
    let cfg = with_effective_reduced_motion(raw_cfg);
    let (w, h, dpr) = measure_canvas_css(&canvas);
    let should_arm = DRIVER.with(|cell| {
        let mut st = cell.borrow_mut();
        let entry = st.players.entry((system_id, node)).or_insert_with(|| {
            let ctx2d = canvas
                .get_context("2d")
                .ok()
                .flatten()
                .and_then(|c| c.dyn_into::<CanvasRenderingContext2d>().ok());
            MountedLottie {
                canvas: canvas.clone(),
                ctx2d,
                config: cfg,
                asset: asset.clone(),
                playback: LottiePlaybackState::new(),
                scratch: LottieEvalScratch::with_capacity(64, 512),
                last_ts_ms: None,
                backing_w: 0,
                backing_h: 0,
                last_reported_active: None,
                last_reported_frame_tenths: i32::MIN,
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
        entry.asset = asset;

        let hdr = entry.asset.header();
        let step = entry
            .playback
            .step(&cfg, hdr.fps, hdr.in_frame, hdr.out_frame, hdr.content_hash, 0.0);
        entry.scratch.evaluate_frame(entry.asset.view(), step.frame);
        render_player(entry, w, h, dpr);
        let active = matches!(step.demand, TickDemand::NextFrame);
        if !active {
            entry.last_ts_ms = None;
        }
        update_host_attrs(entry, active, step.frame);

        let any_active = st.players.values().any(|p| {
            let h = p.asset.header();
            p.playback
                .wants_tick(&p.config, h.in_frame, h.out_frame, h.content_hash)
        });
        if !any_active && st.raf_armed {
            st.raf_armed = false;
            nv_web_lottie_disarm_raf();
        }
        any_active
    });

    if should_arm {
        ensure_raf_armed();
    }
}

pub(crate) fn remove_node(system_id: u64, node: NodeId) {
    DRIVER.with(|cell| {
        let mut st = cell.borrow_mut();
        st.players.remove(&(system_id, node));
        let any_active = st.players.values().any(|p| {
            let h = p.asset.header();
            p.playback
                .wants_tick(&p.config, h.in_frame, h.out_frame, h.content_hash)
        });
        if !any_active && st.raf_armed {
            st.raf_armed = false;
            nv_web_lottie_disarm_raf();
        }
    });
}

pub(crate) fn clear_system(system_id: u64) {
    DRIVER.with(|cell| {
        let mut st = cell.borrow_mut();
        st.players.retain(|(sid, _), _| *sid != system_id);
        st.sinks.remove(&system_id);
        let any_active = st.players.values().any(|p| {
            let h = p.asset.header();
            p.playback
                .wants_tick(&p.config, h.in_frame, h.out_frame, h.content_hash)
        });
        if !any_active && st.raf_armed {
            st.raf_armed = false;
            nv_web_lottie_disarm_raf();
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
            nv_web_lottie_arm_raf(cb.as_ref().unchecked_ref());
        }
    });
}

fn step_raf(ts_ms: f64) -> bool {
    let mut completed_events: Vec<(u64, NodeId)> = Vec::new();
    let keep = DRIVER.with(|cell| {
        let mut st = cell.borrow_mut();
        let mut any_active = false;
        let reduced_media = nv_web_lottie_prefers_reduced_motion();

        for (&(sid, nid), entry) in st.players.iter_mut() {
            if !entry.canvas.is_connected() {
                entry.last_ts_ms = None;
                continue;
            }
            let mut cfg = entry.config;
            if reduced_media {
                cfg.flags |= LOTTIE_REDUCED_MOTION_BIT;
            }
            let hdr = entry.asset.header();
            if !entry
                .playback
                .wants_tick(&cfg, hdr.in_frame, hdr.out_frame, hdr.content_hash)
            {
                entry.last_ts_ms = None;
                update_host_attrs(entry, false, entry.playback.current_frame());
                continue;
            }

            let dt_s = match entry.last_ts_ms {
                Some(prev) if ts_ms >= prev => ((ts_ms - prev) * 0.001) as f32,
                _ => 1.0 / 60.0,
            };
            entry.last_ts_ms = Some(ts_ms);

            let step = entry
                .playback
                .step(&cfg, hdr.fps, hdr.in_frame, hdr.out_frame, hdr.content_hash, dt_s);
            entry.scratch.evaluate_frame(entry.asset.view(), step.frame);
            let (w, h, dpr) = measure_canvas_css(&entry.canvas);
            render_player(entry, w, h, dpr);

            let active = matches!(step.demand, TickDemand::NextFrame);
            if !active {
                entry.last_ts_ms = None;
            } else {
                any_active = true;
            }
            update_host_attrs(entry, active, step.frame);
            if step.completed {
                completed_events.push((sid, nid));
            }
        }

        if !any_active {
            st.raf_armed = false;
        }
        any_active
    });

    if !completed_events.is_empty() {
        let to_emit: Vec<(WebRootEventSinks, NodeId)> = DRIVER.with(|cell| {
            let st = cell.borrow();
            completed_events
                .into_iter()
                .filter_map(|(sid, nid)| st.sinks.get(&sid).cloned().map(|s| (s, nid)))
                .collect()
        });
        for (sinks, nid) in to_emit {
            sinks.emit(|buf, surface, ts| {
                buf.push_lottie_complete(surface, nid, ts);
            });
        }
    }

    keep
}

fn update_host_attrs(entry: &mut MountedLottie, active: bool, frame: f32) {
    let Some(parent) = entry.canvas.parent_element() else {
        return;
    };
    if entry.last_reported_active != Some(active) {
        entry.last_reported_active = Some(active);
        let _ = parent.set_attribute("data-nv-lottie-active", if active { "1" } else { "0" });
    }
    let tenths = (frame * 10.0).round() as i32;
    if entry.last_reported_frame_tenths != tenths {
        entry.last_reported_frame_tenths = tenths;
        let _ = parent.set_attribute("data-nv-lottie-frame", &format!("{:.1}", frame));
    }
}

fn render_player(entry: &mut MountedLottie, css_w: f32, css_h: f32, dpr: f64) {
    let Some(ctx) = entry.ctx2d.as_ref() else {
        return;
    };
    let bw = ((f64::from(css_w) * dpr).round() as u32).max(1);
    let bh = ((f64::from(css_h) * dpr).round() as u32).max(1);
    if entry.backing_w != bw || entry.backing_h != bh {
        entry.canvas.set_width(bw);
        entry.canvas.set_height(bh);
        entry.backing_w = bw;
        entry.backing_h = bh;
    }

    let _ = ctx.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
    ctx.clear_rect(0.0, 0.0, f64::from(bw), f64::from(bh));

    if entry.scratch.commands().is_empty() {
        return;
    }

    let hdr = entry.asset.header();
    let xf = compute_fit_transform(hdr.width, hdr.height, css_w, css_h, entry.config.fit);
    let _ = ctx.set_transform(
        f64::from(xf.a) * dpr,
        f64::from(xf.b) * dpr,
        f64::from(xf.c) * dpr,
        f64::from(xf.d) * dpr,
        f64::from(xf.tx) * dpr,
        f64::from(xf.ty) * dpr,
    );

    for cmd in entry.scratch.commands() {
        ctx.begin_path();
        for &pc in entry.scratch.path_cmds_for(cmd) {
            match pc {
                PathCmd::MoveTo(x, y) => ctx.move_to(f64::from(x), f64::from(y)),
                PathCmd::LineTo(x, y) => ctx.line_to(f64::from(x), f64::from(y)),
                PathCmd::CubicTo(x1, y1, x2, y2, x3, y3) => ctx.bezier_curve_to(
                    f64::from(x1),
                    f64::from(y1),
                    f64::from(x2),
                    f64::from(y2),
                    f64::from(x3),
                    f64::from(y3),
                ),
                PathCmd::Close => ctx.close_path(),
            }
        }
        match cmd.paint {
            DrawPaint::Fill { color, rule } => {
                let css = format!(
                    "rgba({},{},{},{:.4})",
                    color.r,
                    color.g,
                    color.b,
                    f32::from(color.a) / 255.0
                );
                ctx.set_fill_style_str(&css);
                let wr = match rule {
                    LottieFillRule::NonZero => CanvasWindingRule::Nonzero,
                    LottieFillRule::EvenOdd => CanvasWindingRule::Evenodd,
                };
                ctx.fill_with_canvas_winding_rule(wr);
            }
            DrawPaint::Stroke {
                color,
                width,
                cap,
                join,
                miter_limit,
            } => {
                let css = format!(
                    "rgba({},{},{},{:.4})",
                    color.r,
                    color.g,
                    color.b,
                    f32::from(color.a) / 255.0
                );
                ctx.set_stroke_style_str(&css);
                ctx.set_line_width(f64::from(width));
                ctx.set_line_cap(match cap {
                    LottieStrokeCap::Butt => "butt",
                    LottieStrokeCap::Round => "round",
                    LottieStrokeCap::Square => "square",
                });
                ctx.set_line_join(match join {
                    LottieStrokeJoin::Miter => "miter",
                    LottieStrokeJoin::Round => "round",
                    LottieStrokeJoin::Bevel => "bevel",
                });
                ctx.set_miter_limit(f64::from(miter_limit));
                ctx.stroke();
            }
        }
    }
}
