//! Shared offscreen WebGL2 context, compiled/failed program cache with link-time uniform
//! locations, and Canvas2D CPU-reference fallback blitting for `nativeview-shader-web`.

use std::collections::HashMap;
use std::sync::Arc;

use nativeview_hash::xxh64;
use nativeview_shader::{
    MAX_SHADER_UNIFORMS, ShaderPreset, ShaderUniformValue, ShaderUniformsView,
    WEBGL2_FULLSCREEN_VERT, color_to_f32, render_preset_rgba_buffer, sanitize_f32,
};
use nativeview_store::NodeId;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{Clamped, JsCast, JsValue};
use web_sys::{
    CanvasRenderingContext2d, Event, HtmlCanvasElement, ImageData,
    WebGl2RenderingContext as Gl, WebGlProgram, WebGlShader, WebGlUniformLocation,
};

use nativeview_backend_web::table_system::css_lock::{
    auto_axis_needs_css_lock, compute_backing_size,
};

pub(crate) const MAX_CACHED_GL_PROGRAMS: usize = 128;

#[derive(Clone, Copy)]
pub(crate) struct CanvasMetrics {
    pub(crate) logical_w: f64,
    pub(crate) logical_h: f64,
    pub(crate) dpr: f64,
}

pub(crate) struct CachedGlProgram {
    pub(crate) source: Arc<str>,
    pub(crate) program: WebGlProgram,
    pub(crate) loc_resolution: Option<WebGlUniformLocation>,
    pub(crate) loc_time: Option<WebGlUniformLocation>,
    pub(crate) loc_scale: Option<WebGlUniformLocation>,
    pub(crate) preset_locs: Vec<Option<WebGlUniformLocation>>,
    pub(crate) custom_locs: HashMap<Box<str>, Option<WebGlUniformLocation>>,
}

pub(crate) enum GlProgramEntry {
    Compiled(CachedGlProgram),
    Failed(Arc<str>),
}

impl GlProgramEntry {
    #[inline]
    pub(crate) fn source(&self) -> &str {
        match self {
            Self::Compiled(p) => p.source.as_ref(),
            Self::Failed(s) => s.as_ref(),
        }
    }
}

pub(crate) struct SharedGlContext {
    pub(crate) canvas: HtmlCanvasElement,
    pub(crate) gl: Gl,
    pub(crate) lost: bool,
    pub(crate) programs: HashMap<(u64, u8), GlProgramEntry>,
    on_lost: Closure<dyn FnMut(Event)>,
    on_restored: Closure<dyn FnMut(Event)>,
}

impl SharedGlContext {
    pub(crate) fn create(
        on_lost_cb: impl FnMut() + 'static,
        on_restored_cb: impl FnMut() + 'static,
    ) -> Option<Self> {
        let doc = web_sys::window()?.document()?;
        let el = doc.create_element("canvas").ok()?;
        let canvas: HtmlCanvasElement = el.dyn_into().ok()?;
        canvas.set_width(1);
        canvas.set_height(1);
        let ctx_obj = canvas.get_context("webgl2").ok()??;
        let gl: Gl = ctx_obj.dyn_into().ok()?;

        let mut lost_cb = on_lost_cb;
        let on_lost = Closure::<dyn FnMut(Event)>::new(move |ev: Event| {
            ev.prevent_default();
            lost_cb();
        });
        let mut restored_cb = on_restored_cb;
        let on_restored = Closure::<dyn FnMut(Event)>::new(move |_ev: Event| {
            restored_cb();
        });
        let _ = canvas.add_event_listener_with_callback(
            "webglcontextlost",
            on_lost.as_ref().unchecked_ref(),
        );
        let _ = canvas.add_event_listener_with_callback(
            "webglcontextrestored",
            on_restored.as_ref().unchecked_ref(),
        );

        Some(Self {
            canvas,
            gl,
            lost: false,
            programs: HashMap::new(),
            on_lost,
            on_restored,
        })
    }

    pub(crate) fn delete_all_programs(&mut self) {
        if !self.gl.is_context_lost() {
            for entry in self.programs.values() {
                if let GlProgramEntry::Compiled(p) = entry {
                    self.gl.delete_program(Some(&p.program));
                }
            }
        }
        self.programs.clear();
    }

    fn dispose(&mut self) {
        self.delete_all_programs();
        let _ = self.canvas.remove_event_listener_with_callback(
            "webglcontextlost",
            self.on_lost.as_ref().unchecked_ref(),
        );
        let _ = self.canvas.remove_event_listener_with_callback(
            "webglcontextrestored",
            self.on_restored.as_ref().unchecked_ref(),
        );
        if !self.gl.is_context_lost()
            && let Ok(Some(ext)) = self.gl.get_extension("WEBGL_lose_context")
            && let Ok(func_val) = js_sys::Reflect::get(&ext, &JsValue::from_str("loseContext"))
            && let Ok(func) = func_val.dyn_into::<js_sys::Function>()
        {
            let _ = func.call0(&ext);
        }
        self.canvas.set_width(0);
        self.canvas.set_height(0);
    }
}

impl Drop for SharedGlContext {
    fn drop(&mut self) {
        self.dispose();
    }
}

fn compile_shader(gl: &Gl, ty: u32, src: &str) -> Option<WebGlShader> {
    let shader = gl.create_shader(ty)?;
    gl.shader_source(&shader, src);
    gl.compile_shader(&shader);
    if gl
        .get_shader_parameter(&shader, Gl::COMPILE_STATUS)
        .as_bool()
        .unwrap_or(false)
    {
        Some(shader)
    } else {
        gl.delete_shader(Some(&shader));
        None
    }
}

fn link_program(gl: &Gl, frag_src: &str, preset: ShaderPreset) -> Option<CachedGlProgram> {
    let vert = compile_shader(gl, Gl::VERTEX_SHADER, WEBGL2_FULLSCREEN_VERT)?;
    let frag = match compile_shader(gl, Gl::FRAGMENT_SHADER, frag_src) {
        Some(f) => f,
        None => {
            gl.delete_shader(Some(&vert));
            return None;
        }
    };
    let program = match gl.create_program() {
        Some(p) => p,
        None => {
            gl.delete_shader(Some(&vert));
            gl.delete_shader(Some(&frag));
            return None;
        }
    };
    gl.attach_shader(&program, &vert);
    gl.attach_shader(&program, &frag);
    gl.link_program(&program);
    gl.delete_shader(Some(&vert));
    gl.delete_shader(Some(&frag));
    if !gl
        .get_program_parameter(&program, Gl::LINK_STATUS)
        .as_bool()
        .unwrap_or(false)
    {
        gl.delete_program(Some(&program));
        return None;
    }
    let loc_resolution = gl.get_uniform_location(&program, "iResolution");
    let loc_time = gl.get_uniform_location(&program, "iTime");
    let loc_scale = gl.get_uniform_location(&program, "iScale");
    let preset_locs = preset
        .default_uniforms()
        .iter()
        .map(|def| gl.get_uniform_location(&program, def.name))
        .collect();
    Some(CachedGlProgram {
        source: Arc::from(frag_src),
        program,
        loc_resolution,
        loc_time,
        loc_scale,
        preset_locs,
        custom_locs: HashMap::new(),
    })
}

fn upload_uniform(gl: &Gl, loc: &WebGlUniformLocation, value: ShaderUniformValue) {
    match value.sanitized() {
        ShaderUniformValue::Float(v) => gl.uniform1f(Some(loc), v),
        ShaderUniformValue::Vec2([x, y]) => gl.uniform2f(Some(loc), x, y),
        ShaderUniformValue::Vec3([x, y, z]) => gl.uniform3f(Some(loc), x, y, z),
        ShaderUniformValue::Vec4([x, y, z, w]) => gl.uniform4f(Some(loc), x, y, z, w),
        ShaderUniformValue::Color(c) => {
            let [r, g, b, a] = color_to_f32(c);
            gl.uniform4f(Some(loc), r, g, b, a);
        }
        ShaderUniformValue::Int(i) => gl.uniform1i(Some(loc), i),
    }
}

pub(crate) fn apply_backing_with_css_lock(
    system_id: u64,
    node: NodeId,
    canvas: &HtmlCanvasElement,
    metrics: CanvasMetrics,
    pw: u32,
    ph: u32,
) {
    if canvas.width() != pw {
        canvas.set_width(pw);
        if auto_axis_needs_css_lock(metrics.logical_w, f64::from(canvas.client_width()), pw) {
            let _ = canvas
                .style()
                .set_property("width", &format!("{}px", metrics.logical_w));
            crate::SHADER_LOCKS.with(|l| l.update(system_id, node, |x| x.w = Some(metrics.logical_w)));
        }
    }
    if canvas.height() != ph {
        canvas.set_height(ph);
        if auto_axis_needs_css_lock(metrics.logical_h, f64::from(canvas.client_height()), ph) {
            let _ = canvas
                .style()
                .set_property("height", &format!("{}px", metrics.logical_h));
            crate::SHADER_LOCKS.with(|l| l.update(system_id, node, |x| x.h = Some(metrics.logical_h)));
        }
    }
}

pub(crate) struct FrameRenderInput<'a> {
    pub(crate) system_id: u64,
    pub(crate) node: NodeId,
    pub(crate) target_canvas: &'a HtmlCanvasElement,
    pub(crate) metrics: CanvasMetrics,
    pub(crate) preset: ShaderPreset,
    pub(crate) time_s: f32,
    pub(crate) uniforms: Option<ShaderUniformsView<'a>>,
}

pub(crate) fn render_offscreen_webgl2_and_blit(
    shared: &mut SharedGlContext,
    input: &FrameRenderInput<'_>,
    frag_src: &str,
) -> bool {
    if shared.lost || shared.gl.is_context_lost() {
        shared.lost = true;
        return false;
    }

    let key = (
        xxh64(frag_src.as_bytes(), u64::from(input.preset as u8)),
        input.preset as u8,
    );
    let needs_compile = match shared.programs.get(&key) {
        Some(entry) if entry.source() == frag_src => false,
        Some(_) => {
            if let Some(GlProgramEntry::Compiled(old)) = shared.programs.remove(&key) {
                shared.gl.delete_program(Some(&old.program));
            }
            true
        }
        None => true,
    };

    if needs_compile {
        if shared.programs.len() >= MAX_CACHED_GL_PROGRAMS {
            shared.delete_all_programs();
        }
        match link_program(&shared.gl, frag_src, input.preset) {
            Some(compiled) => {
                shared
                    .programs
                    .insert(key, GlProgramEntry::Compiled(compiled));
            }
            None => {
                if shared.gl.is_context_lost() {
                    shared.lost = true;
                } else {
                    shared
                        .programs
                        .insert(key, GlProgramEntry::Failed(Arc::from(frag_src)));
                }
                return false;
            }
        }
    }

    let Some(GlProgramEntry::Compiled(prog)) = shared.programs.get_mut(&key) else {
        return false;
    };

    let (pw, ph) = compute_backing_size(
        input.metrics.logical_w,
        input.metrics.logical_h,
        input.metrics.dpr,
        crate::MAX_BACKING_DIM,
    );
    let off_w = shared.canvas.width().max(pw);
    let off_h = shared.canvas.height().max(ph);
    if shared.canvas.width() != off_w {
        shared.canvas.set_width(off_w);
    }
    if shared.canvas.height() != off_h {
        shared.canvas.set_height(off_h);
    }

    let gl = &shared.gl;
    gl.enable(Gl::SCISSOR_TEST);
    gl.scissor(0, 0, pw as i32, ph as i32);
    gl.viewport(0, 0, pw as i32, ph as i32);
    gl.clear_color(0.0, 0.0, 0.0, 0.0);
    gl.clear(Gl::COLOR_BUFFER_BIT);
    gl.use_program(Some(&prog.program));

    if let Some(loc) = prog.loc_resolution.as_ref() {
        gl.uniform2f(Some(loc), pw as f32, ph as f32);
    }
    if let Some(loc) = prog.loc_time.as_ref() {
        gl.uniform1f(Some(loc), sanitize_f32(input.time_s));
    }
    if let Some(loc) = prog.loc_scale.as_ref() {
        let scale = if input.metrics.logical_w > 0.0 {
            (f64::from(pw) / input.metrics.logical_w) as f32
        } else {
            input.metrics.dpr as f32
        };
        gl.uniform1f(Some(loc), sanitize_f32(scale));
    }

    if input.preset.is_builtin() {
        for (def, loc_opt) in input
            .preset
            .default_uniforms()
            .iter()
            .zip(prog.preset_locs.iter())
        {
            let Some(loc) = loc_opt.as_ref() else {
                continue;
            };
            let val = input
                .uniforms
                .and_then(|u| u.get_by_hash_and_name(def.hash, def.name))
                .unwrap_or(def.value);
            upload_uniform(gl, loc, val);
        }
    } else if let Some(uview) = input.uniforms {
        for item in uview.iter() {
            let loc_opt = if let Some(cached) = prog.custom_locs.get(item.name) {
                cached.as_ref()
            } else if prog.custom_locs.len() < MAX_SHADER_UNIFORMS {
                let queried = gl.get_uniform_location(&prog.program, item.name);
                prog.custom_locs
                    .entry(Box::<str>::from(item.name))
                    .or_insert(queried)
                    .as_ref()
            } else {
                None
            };
            if let Some(loc) = loc_opt {
                upload_uniform(gl, loc, item.value);
            }
        }
    }

    gl.draw_arrays(Gl::TRIANGLES, 0, 3);

    apply_backing_with_css_lock(
        input.system_id,
        input.node,
        input.target_canvas,
        input.metrics,
        pw,
        ph,
    );
    let Ok(Some(ctx_obj)) = input.target_canvas.get_context("2d") else {
        return false;
    };
    let Ok(ctx2d) = ctx_obj.dyn_into::<CanvasRenderingContext2d>() else {
        return false;
    };
    ctx2d.clear_rect(0.0, 0.0, f64::from(pw), f64::from(ph));
    let sy = f64::from(off_h.saturating_sub(ph));
    ctx2d
        .draw_image_with_html_canvas_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
            &shared.canvas,
            0.0,
            sy,
            f64::from(pw),
            f64::from(ph),
            0.0,
            0.0,
            f64::from(pw),
            f64::from(ph),
        )
        .is_ok()
}

pub(crate) fn render_canvas2d_fallback(
    cpu_scratch: &mut Vec<u8>,
    input: &FrameRenderInput<'_>,
) {
    // Cap Canvas2D CPU fallback DPR to 1.0 to avoid 4x-16x unnecessary CPU pixel fill.
    let (cw, ch) = compute_backing_size(
        input.metrics.logical_w,
        input.metrics.logical_h,
        1.0,
        crate::MAX_BACKING_DIM,
    );
    apply_backing_with_css_lock(
        input.system_id,
        input.node,
        input.target_canvas,
        input.metrics,
        cw,
        ch,
    );

    let Ok(Some(ctx_obj)) = input.target_canvas.get_context("2d") else {
        return;
    };
    let Ok(ctx2d) = ctx_obj.dyn_into::<CanvasRenderingContext2d>() else {
        return;
    };
    if !input.preset.is_builtin() {
        ctx2d.clear_rect(0.0, 0.0, f64::from(cw), f64::from(ch));
        return;
    }
    let Some(byte_len) = (cw as usize)
        .checked_mul(ch as usize)
        .and_then(|n| n.checked_mul(4))
    else {
        return;
    };
    if cpu_scratch.len() < byte_len {
        cpu_scratch.resize(byte_len, 0);
    }
    let pixels = &mut cpu_scratch[..byte_len];
    if !render_preset_rgba_buffer(input.preset, cw, ch, input.time_s, input.uniforms, pixels) {
        return;
    }
    if let Ok(img) = ImageData::new_with_u8_clamped_array_and_sh(Clamped(pixels), cw, ch) {
        let _ = ctx2d.put_image_data(&img, 0.0, 0.0);
    }
}
