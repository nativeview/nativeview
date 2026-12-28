//! `wasm32` shader runtime managing mounted `<canvas>` nodes, retag identity, shared rAF
//! animation loop, live [`ParamOverrideStore`] wakeups, ResizeObserver/DPR watchers, and
//! context-loss recovery.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use nativeview_abi::NvParamOverride;
use nativeview_backend_web::MemoryPressureLevel;
use nativeview_backend_web::table_system::css_lock::{
    current_clamped_dpr, inset_stretched_axes, resolve_logical_size, should_skip_hidden_resize,
};
use nativeview_backend_web::table_system::reduce_animations::prefers_reduce_animations as prefers_reduced_motion;
use nativeview_engine::ParamOverrideStore;
use nativeview_shader::{
    PortableShader, Shader, ShaderFlags, ShaderLanguage, ShaderPreset, ShaderSource,
    ShaderUniforms, ShaderUniformsView, sanitize_f32,
};
use nativeview_store::{FlatResource, NodeId, NodeStore, ValidatedWords};
use nativeview_tables::tables::Layout;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{Element, HtmlCanvasElement};

use crate::gl_context::{
    CanvasMetrics, FrameRenderInput, SharedGlContext, render_canvas2d_fallback,
    render_offscreen_webgl2_and_blit,
};
use crate::params::{
    NodeParamState, ParamWakeGate, clear_param_scratch, commit_sampled_params,
    ensure_param_subscription, return_param_scratch, sample_and_paint_keys, sync_raf_driver,
    take_param_scratch,
};
use crate::watcher::{
    nv_web_shader_disarm_raf, nv_web_shader_observe_element, nv_web_shader_schedule_microtask,
    nv_web_shader_unobserve_element, nv_web_shader_unwatch_dpr, nv_web_shader_watch_dpr,
    performance_now_ms,
};

pub(crate) struct MountedShaderNode {
    pub(crate) canvas: HtmlCanvasElement,
    preset: ShaderPreset,
    custom_glsl: Option<Arc<str>>,
    uniform_words: Option<Vec<u32>>,
    base_time_s: f32,
    authored: ShaderFlags,
    pub(crate) flags: ShaderFlags,
    accumulated_s: f64,
    started_at_ms: Option<f64>,
    explicit_w: Option<f64>,
    explicit_h: Option<f64>,
    last_paint: Option<(f64, f64, f64)>,
    pub(crate) param_state: NodeParamState,
}

fn motion_flags(authored: ShaderFlags) -> ShaderFlags {
    authored.with_reduced_motion(prefers_reduced_motion())
}

impl MountedShaderNode {
    fn sync_motion_preference(&mut self, now_ms: f64) {
        let flags = motion_flags(self.authored);
        if flags == self.flags {
            return;
        }
        if let Some(start) = self.started_at_ms.take() {
            self.accumulated_s += (now_ms - start).max(0.0) * 0.001;
        }
        self.flags = flags;
        self.started_at_ms = flags.is_running().then_some(now_ms);
    }

    fn effective_time_s(&self, now_ms: f64) -> f32 {
        if !self.flags.animate() {
            return sanitize_f32(self.base_time_s);
        }
        let extra = match self.started_at_ms {
            Some(start) if !self.flags.paused() => ((now_ms - start).max(0.0)) * 0.001,
            _ => 0.0,
        };
        sanitize_f32(self.base_time_s + (self.accumulated_s + extra) as f32)
    }

    fn uniforms_view(&self) -> Option<ShaderUniformsView<'_>> {
        let words = self.uniform_words.as_deref()?;
        ValidatedWords::<ShaderUniforms>::try_new(words).map(ShaderUniforms::view)
    }

    pub(crate) fn resolved_connected_metrics(&self, dpr: f64) -> Option<CanvasMetrics> {
        if !self.canvas.is_connected() {
            return None;
        }
        let css_w = f64::from(self.canvas.client_width());
        let css_h = f64::from(self.canvas.client_height());
        if !(css_w > 0.0 && css_h > 0.0)
            && self.explicit_w.is_none()
            && self.explicit_h.is_none()
        {
            return None;
        }
        let (logical_w, logical_h) =
            resolve_logical_size(css_w, css_h, self.explicit_w, self.explicit_h);
        Some(CanvasMetrics {
            logical_w,
            logical_h,
            dpr,
        })
    }
}

struct SystemWatcher {
    _closure: Closure<dyn FnMut(bool)>,
    node_count: usize,
}

#[derive(Default)]
pub(crate) struct WebShaderRuntime {
    pub(crate) nodes: HashMap<(u64, NodeId), MountedShaderNode>,
    watchers: HashMap<u64, SystemWatcher>,
    shared_gl: Option<SharedGlContext>,
    gl_unavailable: bool,
    cpu_scratch: Vec<u8>,
    pub(crate) tick_scratch: Vec<(u64, NodeId)>,
    pub(crate) param_wake: ParamWakeGate,
    pub(crate) raf_closure: Option<Closure<dyn FnMut(f64) -> bool>>,
    redraw_scheduled: bool,
    redraw_closure: Option<Closure<dyn FnMut()>>,
}

thread_local! {
    pub(crate) static RUNTIME: RefCell<WebShaderRuntime> = RefCell::new(WebShaderRuntime::default());
}

pub(crate) fn paint_node_by_key(
    rt: &mut WebShaderRuntime,
    system_id: u64,
    node: NodeId,
    metrics: CanvasMetrics,
    now_ms: f64,
    param_overrides: &[NvParamOverride],
) {
    let WebShaderRuntime {
        nodes,
        shared_gl,
        gl_unavailable,
        cpu_scratch,
        ..
    } = rt;
    let Some(entry) = nodes.get(&(system_id, node)) else {
        return;
    };
    let input = FrameRenderInput {
        system_id,
        node,
        target_canvas: &entry.canvas,
        metrics,
        preset: entry.preset,
        time_s: entry.effective_time_s(now_ms),
        uniforms: entry.uniforms_view(),
        param_overrides,
    };
    let frag_src = if entry.preset.is_builtin() {
        nativeview_shader::lower_preset(entry.preset, ShaderLanguage::GlslEs300)
    } else {
        entry.custom_glsl.as_deref()
    };

    let mut rendered_gpu = false;
    if let Some(src) = frag_src
        && !*gl_unavailable
    {
        if shared_gl.is_none() {
            match SharedGlContext::create(on_shared_context_lost, on_shared_context_restored) {
                Some(ctx) => *shared_gl = Some(ctx),
                None => *gl_unavailable = true,
            }
        }
        if let Some(shared) = shared_gl.as_mut() {
            rendered_gpu = render_offscreen_webgl2_and_blit(shared, &input, src);
        }
    }
    if !rendered_gpu {
        render_canvas2d_fallback(cpu_scratch, &input);
    }
}

pub(crate) fn release_idle_resources(rt: &mut WebShaderRuntime) {
    if rt.nodes.is_empty() {
        rt.shared_gl = None;
        rt.gl_unavailable = false;
        rt.cpu_scratch.clear();
        rt.cpu_scratch.shrink_to_fit();
        clear_param_scratch();
        rt.tick_scratch.clear();
        rt.tick_scratch.shrink_to_fit();
        if rt.raf_closure.take().is_some() {
            nv_web_shader_disarm_raf();
        }
    }
}

pub(crate) fn prune_disconnected_nodes(rt: &mut WebShaderRuntime) {
    if rt.nodes.values().all(|e| e.canvas.is_connected()) {
        return;
    }
    let mut stale = Vec::new();
    for (&key, entry) in &rt.nodes {
        if !entry.canvas.is_connected() {
            stale.push((key, entry.canvas.clone()));
        }
    }
    for ((sid, nid), old_canvas) in stale {
        rt.nodes.remove(&(sid, nid));
        crate::SHADER_LOCKS.with(|l| l.forget(sid, nid));
        nv_web_shader_unobserve_element(sid as f64, old_canvas.as_ref());
        decrement_watcher(rt, sid);
    }
}

fn schedule_full_redraw() {
    RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        if rt.redraw_scheduled {
            return;
        }
        rt.redraw_scheduled = true;
        let cb = rt.redraw_closure.get_or_insert_with(|| {
            Closure::<dyn FnMut()>::new(|| {
                repaint_all_connected();
            })
        });
        nv_web_shader_schedule_microtask(cb.as_ref());
    });
}

fn repaint_all_connected() {
    let now_ms = performance_now_ms();
    let dpr = current_clamped_dpr();
    let mut keys = RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        rt.redraw_scheduled = false;
        let mut keys = std::mem::take(&mut rt.tick_scratch);
        keys.clear();
        for (&k, e) in &rt.nodes {
            if e.canvas.is_connected() {
                keys.push(k);
            }
        }
        keys
    });
    sample_and_paint_keys(&keys, now_ms, dpr, true);
    keys.clear();
    RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        rt.tick_scratch = keys;
        sync_raf_driver(&mut rt);
    });
}

fn on_shared_context_lost() {
    RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        if let Some(shared) = rt.shared_gl.as_mut() {
            shared.lost = true;
            shared.delete_all_programs();
        }
    });
    schedule_full_redraw();
}

fn on_shared_context_restored() {
    RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        if let Some(shared) = rt.shared_gl.as_mut() {
            shared.lost = false;
            shared.delete_all_programs();
        }
        rt.gl_unavailable = false;
    });
    schedule_full_redraw();
}

fn on_system_resize_or_dpr(system_id: u64, force_all: bool) {
    let now_ms = performance_now_ms();
    let dpr = current_clamped_dpr();
    let store = ParamOverrideStore::global();
    let live: Vec<(NodeId, HtmlCanvasElement, Option<f64>, Option<f64>, Option<(f64, f64, f64)>)> =
        RUNTIME.with(|cell| {
            let mut rt = cell.borrow_mut();
            let mut stale = Vec::new();
            let mut live = Vec::new();
            for (&(sid, nid), entry) in &mut rt.nodes {
                if sid != system_id {
                    continue;
                }
                entry.sync_motion_preference(now_ms);
                if !entry.canvas.is_connected() {
                    stale.push((nid, entry.canvas.clone()));
                } else {
                    live.push((
                        nid,
                        entry.canvas.clone(),
                        entry.explicit_w,
                        entry.explicit_h,
                        entry.last_paint,
                    ));
                }
            }
            for (nid, old_canvas) in stale {
                rt.nodes.remove(&(system_id, nid));
                crate::SHADER_LOCKS.with(|l| l.forget(system_id, nid));
                nv_web_shader_unobserve_element(system_id as f64, old_canvas.as_ref());
                decrement_watcher(&mut rt, system_id);
            }
            sync_raf_driver(&mut rt);
            release_idle_resources(&mut rt);
            live
        });

    let mut scratch = take_param_scratch();
    for (nid, canvas, explicit_w, explicit_h, last_paint) in live {
        if !canvas.is_connected() {
            continue;
        }
        let css_w = f64::from(canvas.client_width());
        let css_h = f64::from(canvas.client_height());
        if should_skip_hidden_resize(force_all, css_w, css_h) {
            continue;
        }
        let (logical_w, logical_h) = resolve_logical_size(css_w, css_h, explicit_w, explicit_h);
        let needs = force_all
            || last_paint.is_none_or(|(pw, ph, pd)| {
                (pw - logical_w).abs() > 0.25
                    || (ph - logical_h).abs() > 0.25
                    || (pd - dpr).abs() > 0.001
            });
        if !needs {
            continue;
        }
        nv_web_shader_observe_element(system_id as f64, canvas.as_ref(), logical_w, logical_h);
        // Sample strictly outside `RUNTIME.borrow_mut()` so re-entrant samplers never panic.
        let animating = store.sample_into(nid, &mut scratch);
        RUNTIME.with(|cell| {
            let mut rt = cell.borrow_mut();
            let should_paint = if let Some(live_entry) = rt.nodes.get_mut(&(system_id, nid))
                && live_entry.canvas == canvas
            {
                live_entry.last_paint = Some((logical_w, logical_h, dpr));
                let _ = commit_sampled_params(&scratch, animating, &mut live_entry.param_state);
                true
            } else {
                false
            };
            if should_paint {
                paint_node_by_key(
                    &mut rt,
                    system_id,
                    nid,
                    CanvasMetrics {
                        logical_w,
                        logical_h,
                        dpr,
                    },
                    now_ms,
                    &scratch,
                );
            }
            sync_raf_driver(&mut rt);
        });
    }
    return_param_scratch(scratch);
}

fn ensure_watcher_for_system(rt: &mut WebShaderRuntime, system_id: u64) {
    if let Some(w) = rt.watchers.get_mut(&system_id) {
        w.node_count += 1;
        return;
    }
    let cb = Closure::<dyn FnMut(bool)>::new(move |force_all: bool| {
        on_system_resize_or_dpr(system_id, force_all);
    });
    nv_web_shader_watch_dpr(system_id as f64, cb.as_ref());
    rt.watchers.insert(
        system_id,
        SystemWatcher {
            _closure: cb,
            node_count: 1,
        },
    );
}

fn decrement_watcher(rt: &mut WebShaderRuntime, system_id: u64) {
    let disarm = if let Some(w) = rt.watchers.get_mut(&system_id) {
        w.node_count = w.node_count.saturating_sub(1);
        w.node_count == 0
    } else {
        false
    };
    if disarm {
        rt.watchers.remove(&system_id);
        nv_web_shader_unwatch_dpr(system_id as f64);
    }
}

pub(crate) fn shared_webgl_canvas() -> Option<HtmlCanvasElement> {
    RUNTIME.with(|cell| cell.borrow().shared_gl.as_ref().map(|s| s.canvas.clone()))
}

pub(crate) fn shared_webgl_context() -> Option<web_sys::WebGl2RenderingContext> {
    RUNTIME.with(|cell| cell.borrow().shared_gl.as_ref().map(|s| s.gl.clone()))
}

pub(crate) fn remove_node(system_id: u64, node: NodeId) {
    crate::SHADER_LOCKS.with(|l| l.forget(system_id, node));
    RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        if let Some(entry) = rt.nodes.remove(&(system_id, node)) {
            nv_web_shader_unobserve_element(system_id as f64, entry.canvas.as_ref());
            decrement_watcher(&mut rt, system_id);
        }
        sync_raf_driver(&mut rt);
        release_idle_resources(&mut rt);
    });
}

pub(crate) fn clear_system(system_id: u64) {
    crate::SHADER_LOCKS.with(|l| l.forget_system(system_id));
    RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        rt.nodes.retain(|&(sid, _), _| sid != system_id);
        if rt.watchers.remove(&system_id).is_some() {
            nv_web_shader_unwatch_dpr(system_id as f64);
        }
        sync_raf_driver(&mut rt);
        release_idle_resources(&mut rt);
    });
}

pub(crate) fn trim_memory(level: MemoryPressureLevel) {
    RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        match level {
            MemoryPressureLevel::Moderate => {
                rt.cpu_scratch.clear();
                rt.cpu_scratch.shrink_to_fit();
                if let Some(shared) = rt.shared_gl.as_mut() {
                    shared.delete_all_programs();
                }
            }
            MemoryPressureLevel::Background | MemoryPressureLevel::Critical => {
                rt.cpu_scratch.clear();
                rt.cpu_scratch.shrink_to_fit();
                rt.shared_gl = None;
                rt.gl_unavailable = false;
            }
        }
    });
}

pub(crate) fn render_shader_dom(system_id: u64, el: &Element, store: &NodeStore, node: NodeId) {
    let Some(row) = store.try_row::<Shader>(node) else {
        remove_node(system_id, node);
        return;
    };
    let Ok(canvas) = el.clone().dyn_into::<HtmlCanvasElement>() else {
        return;
    };

    let mut explicit_w = None;
    let mut explicit_h = None;
    if let Some(l) = store.try_row::<Layout>(node) {
        if l.width().is_points() && l.width().value().is_finite() && l.width().value() > 0.0 {
            explicit_w = Some(f64::from(l.width().value()));
        }
        if l.height().is_points() && l.height().value().is_finite() && l.height().value() > 0.0 {
            explicit_h = Some(f64::from(l.height().value()));
        }
        let (w_stretched, h_stretched) = inset_stretched_axes(l);
        crate::SHADER_LOCKS.with(|locks| {
            for (prop, constrained) in [
                ("width", !l.width().is_auto() || w_stretched),
                ("height", !l.height().is_auto() || h_stretched),
            ] {
                if constrained && locks.has(system_id, node, prop) {
                    locks.remove(system_id, node, &canvas, prop);
                }
            }
        });
    }

    let preset = row.preset();
    let custom_glsl: Option<Arc<str>> = if preset.is_builtin() {
        None
    } else {
        store
            .resource::<ShaderSource>(row.source())
            .and_then(|s| PortableShader::resolve_source(preset, Some(s), ShaderLanguage::GlslEs300))
            .map(Arc::from)
    };
    let uniform_words = store
        .resource::<ShaderUniforms>(row.uniforms())
        .map(|u| u.words().to_vec());
    let base_time_s = sanitize_f32(row.time_s());
    let authored = row.shader_flags();
    let flags = motion_flags(authored);
    let now_ms = performance_now_ms();
    let dpr = current_clamped_dpr();
    let css_w = f64::from(canvas.client_width());
    let css_h = f64::from(canvas.client_height());
    let hidden_auto = !(css_w > 0.0 && css_h > 0.0) && explicit_w.is_none() && explicit_h.is_none();
    let resolved_size =
        (!hidden_auto).then(|| resolve_logical_size(css_w, css_h, explicit_w, explicit_h));

    let param_store = ParamOverrideStore::global();
    // Sample strictly outside `RUNTIME.borrow_mut()` and paint before `observe_element` so
    // re-entrant callbacks cannot panic and sampled overrides cannot be clobbered before paint.
    let mut scratch = take_param_scratch();
    let animating = param_store.sample_into(node, &mut scratch);
    let mut param_state = NodeParamState::default();
    let _ = commit_sampled_params(&scratch, animating, &mut param_state);

    RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        ensure_param_subscription(&mut rt);
        let prev = rt.nodes.remove(&(system_id, node));
        let (accumulated_s, started_at_ms) = match &prev {
            Some(old) => {
                if old.canvas != canvas {
                    nv_web_shader_unobserve_element(system_id as f64, old.canvas.as_ref());
                    crate::SHADER_LOCKS.with(|l| l.forget(system_id, node));
                }
                if !flags.animate() {
                    (0.0, None)
                } else if old.base_time_s.to_bits() != base_time_s.to_bits() {
                    (0.0, (!flags.paused()).then_some(now_ms))
                } else if flags.paused() {
                    let frozen = match old.started_at_ms {
                        Some(start) => old.accumulated_s + ((now_ms - start).max(0.0)) * 0.001,
                        None => old.accumulated_s,
                    };
                    (frozen, None)
                } else {
                    (old.accumulated_s, Some(old.started_at_ms.unwrap_or(now_ms)))
                }
            }
            None => {
                ensure_watcher_for_system(&mut rt, system_id);
                if flags.is_running() {
                    (0.0, Some(now_ms))
                } else {
                    (0.0, None)
                }
            }
        };

        rt.nodes.insert(
            (system_id, node),
            MountedShaderNode {
                canvas: canvas.clone(),
                preset,
                custom_glsl,
                uniform_words,
                base_time_s,
                authored,
                flags,
                accumulated_s,
                started_at_ms,
                explicit_w,
                explicit_h,
                last_paint: resolved_size.map(|(w, h)| (w, h, dpr)),
                param_state,
            },
        );
        sync_raf_driver(&mut rt);
        if let Some((logical_w, logical_h)) = resolved_size {
            paint_node_by_key(
                &mut rt,
                system_id,
                node,
                CanvasMetrics {
                    logical_w,
                    logical_h,
                    dpr,
                },
                now_ms,
                &scratch,
            );
        }
    });
    return_param_scratch(scratch);

    let (obs_w, obs_h) = resolved_size.unwrap_or((0.0, 0.0));
    nv_web_shader_observe_element(system_id as f64, canvas.as_ref(), obs_w, obs_h);
}
