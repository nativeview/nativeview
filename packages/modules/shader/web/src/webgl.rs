//! `wasm32` WebGL2 fragment shader renderer with automatic Canvas2D CPU-reference fallback.

use std::cell::RefCell;
use std::collections::HashMap;

use nativeview_hash::xxh64;
use nativeview_shader::{
    PortableShader, Shader, ShaderLanguage, ShaderPreset, ShaderSource, ShaderUniformValue,
    ShaderUniforms, ShaderUniformsView, WEBGL2_FULLSCREEN_VERT, color_to_f32,
    render_preset_rgba_buffer, sanitize_f32,
};
use nativeview_store::{Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;
use wasm_bindgen::{Clamped, JsCast};
use web_sys::{
    CanvasRenderingContext2d, Element, HtmlCanvasElement, ImageData, WebGl2RenderingContext as Gl,
    WebGlProgram, WebGlShader,
};

const MAX_BACKING_DIM: u32 = 4096;

struct CachedProgram {
    source_hash: u64,
    gl: Gl,
    program: WebGlProgram,
}

impl Drop for CachedProgram {
    fn drop(&mut self) {
        self.gl.delete_program(Some(&self.program));
    }
}

thread_local! {
    static PROGRAMS: RefCell<HashMap<(u64, NodeId), CachedProgram>> = RefCell::new(HashMap::new());
}

pub(crate) fn remove_node(system_id: u64, node: NodeId) {
    PROGRAMS.with(|map| {
        map.borrow_mut().remove(&(system_id, node));
    });
}

pub(crate) fn clear_system(system_id: u64) {
    PROGRAMS.with(|map| {
        map.borrow_mut().retain(|&(sid, _), _| sid != system_id);
    });
}

fn resolve_canvas_dimensions(
    canvas: &HtmlCanvasElement,
    store: &NodeStore,
    node: NodeId,
) -> (u32, u32) {
    let cw = canvas.client_width();
    let ch = canvas.client_height();
    let layout = store.try_row::<Layout>(node);
    let fallback_w = layout
        .as_ref()
        .map(|l| l.width())
        .filter(|len| len.is_points())
        .map(Length::value)
        .filter(|px| px.is_finite() && *px > 0.0)
        .unwrap_or(300.0);
    let fallback_h = layout
        .as_ref()
        .map(|l| l.height())
        .filter(|len| len.is_points())
        .map(Length::value)
        .filter(|px| px.is_finite() && *px > 0.0)
        .unwrap_or(150.0);
    let logical_w = if cw > 0 { cw as f32 } else { fallback_w };
    let logical_h = if ch > 0 { ch as f32 } else { fallback_h };
    let dpr = web_sys::window()
        .map(|w| w.device_pixel_ratio() as f32)
        .filter(|d| d.is_finite() && *d > 0.0)
        .unwrap_or(1.0)
        .clamp(1.0, 4.0);
    let pw = ((logical_w * dpr).round() as u32).clamp(1, MAX_BACKING_DIM);
    let ph = ((logical_h * dpr).round() as u32).clamp(1, MAX_BACKING_DIM);
    (pw, ph)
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

fn link_program(gl: &Gl, frag_src: &str) -> Option<WebGlProgram> {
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
    if gl
        .get_program_parameter(&program, Gl::LINK_STATUS)
        .as_bool()
        .unwrap_or(false)
    {
        Some(program)
    } else {
        gl.delete_program(Some(&program));
        None
    }
}

fn bind_uniform(gl: &Gl, program: &WebGlProgram, name: &str, value: ShaderUniformValue) {
    let Some(loc) = gl.get_uniform_location(program, name) else {
        return;
    };
    match value.sanitized() {
        ShaderUniformValue::Float(v) => gl.uniform1f(Some(&loc), v),
        ShaderUniformValue::Vec2([x, y]) => gl.uniform2f(Some(&loc), x, y),
        ShaderUniformValue::Vec3([x, y, z]) => gl.uniform3f(Some(&loc), x, y, z),
        ShaderUniformValue::Vec4([x, y, z, w]) => gl.uniform4f(Some(&loc), x, y, z, w),
        ShaderUniformValue::Color(c) => {
            let [r, g, b, a] = color_to_f32(c);
            gl.uniform4f(Some(&loc), r, g, b, a);
        }
        ShaderUniformValue::Int(i) => gl.uniform1i(Some(&loc), i),
    }
}

struct WebGlFrame<'a> {
    pw: u32,
    ph: u32,
    preset: ShaderPreset,
    frag_src: &'a str,
    time_s: f32,
    uniforms: Option<ShaderUniformsView<'a>>,
}

fn render_webgl2(
    system_id: u64,
    node: NodeId,
    canvas: &HtmlCanvasElement,
    frame: &WebGlFrame<'_>,
) -> bool {
    let source_hash = xxh64(frame.frag_src.as_bytes(), u64::from(frame.preset as u8));
    PROGRAMS.with(|cell| {
        let mut map = cell.borrow_mut();
        let needs_rebuild = match map.get(&(system_id, node)) {
            Some(entry) => entry.source_hash != source_hash || entry.gl.is_context_lost(),
            None => true,
        };
        if needs_rebuild {
            map.remove(&(system_id, node));
            let Ok(Some(ctx_obj)) = canvas.get_context("webgl2") else {
                return false;
            };
            let Ok(gl) = ctx_obj.dyn_into::<Gl>() else {
                return false;
            };
            let Some(program) = link_program(&gl, frame.frag_src) else {
                return false;
            };
            map.insert(
                (system_id, node),
                CachedProgram {
                    source_hash,
                    gl,
                    program,
                },
            );
        }

        let Some(entry) = map.get(&(system_id, node)) else {
            return false;
        };
        let gl = &entry.gl;
        let program = &entry.program;
        gl.viewport(0, 0, frame.pw as i32, frame.ph as i32);
        gl.use_program(Some(program));

        if let Some(loc) = gl.get_uniform_location(program, "iResolution") {
            gl.uniform2f(Some(&loc), frame.pw as f32, frame.ph as f32);
        }
        if let Some(loc) = gl.get_uniform_location(program, "iTime") {
            gl.uniform1f(Some(&loc), sanitize_f32(frame.time_s));
        }
        for def in frame.preset.default_uniforms() {
            let val = frame
                .uniforms
                .and_then(|u| u.get_by_hash(def.hash))
                .unwrap_or(def.value);
            bind_uniform(gl, program, def.name, val);
        }
        if let Some(uview) = frame.uniforms {
            for item in uview.iter() {
                bind_uniform(gl, program, item.name, item.value);
            }
        }
        gl.draw_arrays(Gl::TRIANGLES, 0, 3);
        true
    })
}

fn render_canvas2d_fallback(
    canvas: &HtmlCanvasElement,
    pw: u32,
    ph: u32,
    preset: ShaderPreset,
    time_s: f32,
    uniforms: Option<ShaderUniformsView<'_>>,
) {
    let Ok(Some(ctx_obj)) = canvas.get_context("2d") else {
        return;
    };
    let Ok(ctx) = ctx_obj.dyn_into::<CanvasRenderingContext2d>() else {
        return;
    };
    let Some(byte_len) = (pw as usize)
        .checked_mul(ph as usize)
        .and_then(|n| n.checked_mul(4))
    else {
        return;
    };
    let mut pixels = vec![0u8; byte_len];
    if !render_preset_rgba_buffer(preset, pw, ph, time_s, uniforms, &mut pixels) {
        return;
    }
    if let Ok(img) = ImageData::new_with_u8_clamped_array_and_sh(Clamped(&pixels), pw, ph) {
        let _ = ctx.put_image_data(&img, 0.0, 0.0);
    }
}

pub(crate) fn render_shader_dom(system_id: u64, el: &Element, store: &NodeStore, node: NodeId) {
    let Some(row) = store.try_row::<Shader>(node) else {
        remove_node(system_id, node);
        return;
    };
    let Ok(canvas) = el.clone().dyn_into::<HtmlCanvasElement>() else {
        return;
    };
    let (pw, ph) = resolve_canvas_dimensions(&canvas, store, node);
    if canvas.width() != pw {
        canvas.set_width(pw);
    }
    if canvas.height() != ph {
        canvas.set_height(ph);
    }
    let preset = row.preset();
    let custom = store.resource::<ShaderSource>(row.source());
    let uniforms = store.resource::<ShaderUniforms>(row.uniforms());
    let time_s = row.time_s();

    let rendered_gpu = PortableShader::resolve_source(preset, custom, ShaderLanguage::GlslEs300)
        .is_some_and(|frag_src| {
            let frame = WebGlFrame {
                pw,
                ph,
                preset,
                frag_src,
                time_s,
                uniforms,
            };
            render_webgl2(system_id, node, &canvas, &frame)
        });
    if !rendered_gpu {
        render_canvas2d_fallback(&canvas, pw, ph, preset, time_s, uniforms);
    }
}
