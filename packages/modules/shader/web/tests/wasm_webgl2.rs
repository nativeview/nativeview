//! Live headless-Chrome WebGL2 integration tests for `nativeview-shader-web` (`ShaderWebSystem`).
//!
//! Run in headless Google Chrome via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-shader-web --target wasm32-unknown-unknown --test wasm_webgl2`

#![cfg(target_arch = "wasm32")]
#![allow(clippy::panic)]

mod harness;

use harness::{
    BrowserMountGuard, EventWaiter, assert_rgba_near, flush_microtasks, mount_backend,
    query_canvas, query_node, read_canvas_pixel, read_webgl2_pixel, yield_for, yield_macrotask,
};
use nativeview_abi::ColorRgba;
use nativeview_backend_web::MemoryPressureLevel;
use nativeview_engine::StoreBackend;
use nativeview_shader::{
    Shader, ShaderPreset, ShaderProgram, ShaderSource, ShaderUniformValue, ShaderUniforms,
    ShaderView, eval_preset_rgba,
};
use nativeview_shader_web::ShaderWebSystem;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{Event, EventInit, EventTarget};

wasm_bindgen_test_configure!(run_in_browser);

/// Deterministic GLSL ES 3.00 fragment shader:
///
/// - Left half (`x < 0.5 * iResolution.x`): `uColor.rgb * uGain`
/// - Right half (`x >= 0.5 * iResolution.x`): channel-swapped `(b, g, r) * uGain`
///
/// Exercises custom GLSL ES 3.00 compilation, `vec4`/`Color` uniform, `float` uniform,
/// and `iResolution` binding. Canvas2D fallback clears transparent for `ShaderPreset::Custom`,
/// so non-transparent exact RGB output proves live WebGL2 execution.
const SPLIT_UNIFORM_FRAG_GLSL: &str = r#"#version 300 es
precision highp float;
uniform vec4 uColor;
uniform float uGain;
uniform vec2 iResolution;
out vec4 fragColor;
void main() {
    float isRight = step(0.5, gl_FragCoord.x / max(iResolution.x, 1.0));
    vec3 base = clamp(uColor.rgb * uGain, 0.0, 1.0);
    vec3 rgb = mix(base, base.bgr, isRight);
    fragColor = vec4(rgb, 1.0);
}
"#;

/// Deterministic solid-color GLSL ES 3.00 fragment shader driven by `uColor`, `uGain`, and `uSwap`.
const SOLID_UNIFORM_FRAG_GLSL: &str = r#"#version 300 es
precision highp float;
uniform vec4 uColor;
uniform float uGain;
uniform int uSwap;
out vec4 fragColor;
void main() {
    vec3 base = clamp(uColor.rgb * uGain, 0.0, 1.0);
    vec3 rgb = (uSwap != 0) ? base.gbr : base;
    fragColor = vec4(rgb, 1.0);
}
"#;

const SOLID_GREEN_FRAG_GLSL: &str = r#"#version 300 es
precision highp float;
out vec4 fragColor;
void main() {
    fragColor = vec4(30.0 / 255.0, 220.0 / 255.0, 90.0 / 255.0, 1.0);
}
"#;

const BROKEN_FRAG_GLSL: &str = r#"#version 300 es
precision highp float;
void main() { THIS_IS_NOT_VALID_GLSL_SYNTAX }
"#;

#[wasm_bindgen_test]
fn deterministic_webgl2_compile_uniform_upload_and_pixel_readback() {
    let guard = BrowserMountGuard::new("nv-shader-webgl2-compile");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = mount_backend(&guard.container);

    let program = ShaderProgram::custom(ShaderSource::glsl_es300(SPLIT_UNIFORM_FRAG_GLSL));
    let ShaderProgram::Custom(source) = program else {
        unreachable!("custom program")
    };
    let mut uniforms = ShaderUniforms::new();
    assert!(uniforms.set("uColor", ShaderUniformValue::Color(ColorRgba::rgb(220, 40, 80))));
    assert!(uniforms.set("uGain", ShaderUniformValue::Float(1.0)));

    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Shader>(n)
            .preset(ShaderPreset::Custom)
            .source(Some(&source))
            .uniforms(Some(&uniforms))
            .time_s(0.0);
        tx.edit::<Layout>(n)
            .width(Length::points(120.0))
            .height(Length::points(80.0));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    backend.commit(&store, &changes).expect("initial WebGL2 commit");

    let canvas = query_canvas(&guard.container, node);
    assert_eq!(canvas.get_attribute("data-nv-shader").as_deref(), Some("custom"));
    assert_eq!(canvas.get_attribute("data-nv-shader-preset").as_deref(), Some("custom"));
    assert_eq!(canvas.get_attribute("data-nv-shader-uniforms").as_deref(), Some("2"));

    let gl = ShaderWebSystem::shared_webgl_context()
        .expect("ShaderWebSystem must acquire a live WebGl2RenderingContext in headless Chrome");
    assert!(!gl.is_context_lost(), "WebGL2 context must not be lost");

    // 1. Direct WebGL2 read_pixels on the shared offscreen context (same synchronous frame).
    let w = canvas.width() as i32;
    let h = canvas.height() as i32;
    let gl_left = read_webgl2_pixel(&gl, w / 4, h / 2);
    let gl_right = read_webgl2_pixel(&gl, (w * 3) / 4, h / 2);
    assert_rgba_near(gl_left, [220, 40, 80, 255], 2, "WebGL2 read_pixels left half");
    assert_rgba_near(gl_right, [80, 40, 220, 255], 2, "WebGL2 read_pixels right half");

    // 2. Mounted DOM `<canvas>` 2D blit readback must match the exact same GPU pixels.
    let dom_left = read_canvas_pixel(&canvas, 0.25, 0.5);
    let dom_right = read_canvas_pixel(&canvas, 0.75, 0.5);
    assert_rgba_near(dom_left, [220, 40, 80, 255], 2, "DOM canvas left half");
    assert_rgba_near(dom_right, [80, 40, 220, 255], 2, "DOM canvas right half");

    backend.reset();
}

#[wasm_bindgen_test]
fn live_uniform_mutation_updates_rendered_pixels() {
    let guard = BrowserMountGuard::new("nv-shader-webgl2-uniforms");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = mount_backend(&guard.container);

    let source = ShaderSource::glsl_es300(SOLID_UNIFORM_FRAG_GLSL);
    let node = {
        let mut tx = store.tx();
        let n = ShaderView::custom(source)
            .uniform_color("uColor", ColorRgba::rgb(230, 30, 40))
            .uniform_float("uGain", 1.0)
            .uniform_int("uSwap", 0)
            .create(&mut tx);
        tx.edit::<Layout>(n)
            .width(Length::points(96.0))
            .height(Length::points(64.0));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    backend.commit(&store, &changes).expect("red frame commit");

    let canvas = query_canvas(&guard.container, node);
    assert_rgba_near(
        read_canvas_pixel(&canvas, 0.5, 0.5),
        [230, 30, 40, 255],
        2,
        "initial red uniform",
    );

    // Delta commit 1: mutate uColor from red -> cyan.
    let mut cyan_uniforms = ShaderUniforms::new();
    assert!(cyan_uniforms.set("uColor", ShaderUniformValue::Color(ColorRgba::rgb(20, 210, 240))));
    assert!(cyan_uniforms.set("uGain", ShaderUniformValue::Float(1.0)));
    assert!(cyan_uniforms.set("uSwap", ShaderUniformValue::Int(0)));
    {
        let mut tx = store.tx();
        tx.edit::<Shader>(node).uniforms(Some(&cyan_uniforms));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("cyan delta commit");
    assert_rgba_near(
        read_canvas_pixel(&canvas, 0.5, 0.5),
        [20, 210, 240, 255],
        2,
        "mutated cyan uniform",
    );

    // Delta commit 2: mutate float uGain = 0.5 and int uSwap = 1 (gbr order: [105, 120, 10]).
    let mut half_swapped = ShaderUniforms::new();
    assert!(half_swapped.set("uColor", ShaderUniformValue::Color(ColorRgba::rgb(20, 210, 240))));
    assert!(half_swapped.set("uGain", ShaderUniformValue::Float(0.5)));
    assert!(half_swapped.set("uSwap", ShaderUniformValue::Int(1)));
    {
        let mut tx = store.tx();
        tx.edit::<Shader>(node).uniforms(Some(&half_swapped));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("gain+swap delta commit");
    assert_rgba_near(
        read_canvas_pixel(&canvas, 0.5, 0.5),
        [105, 120, 10, 255],
        3,
        "half gain + int channel swap uniform",
    );

    backend.reset();
}

#[wasm_bindgen_test]
fn invalid_glsl_degrades_cleanly_and_recovers_on_valid_shader() {
    let guard = BrowserMountGuard::new("nv-shader-webgl2-invalid");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = mount_backend(&guard.container);

    let broken = ShaderSource::glsl_es300(BROKEN_FRAG_GLSL);
    let node = {
        let mut tx = store.tx();
        let n = ShaderView::custom(broken).time_s(0.0).create(&mut tx);
        tx.edit::<Layout>(n)
            .width(Length::points(100.0))
            .height(Length::points(64.0));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    backend.commit(&store, &changes).expect("broken GLSL commit must not fail");

    let canvas = query_canvas(&guard.container, node);
    assert_eq!(canvas.get_attribute("data-nv-shader").as_deref(), Some("custom"));
    assert_eq!(
        read_canvas_pixel(&canvas, 0.5, 0.5),
        [0, 0, 0, 0],
        "invalid custom GLSL must degrade cleanly to cleared transparent canvas"
    );

    // Re-committing a delta while the broken shader is cached (`GlProgramEntry::Failed`) must stay safe.
    {
        let mut tx = store.tx();
        tx.edit::<Shader>(node).time_s(1.0);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("cached failed GLSL commit");
    assert_eq!(read_canvas_pixel(&canvas, 0.5, 0.5), [0, 0, 0, 0]);

    // Replacing with a valid custom GLSL shader must compile and render exact green GPU pixels.
    let valid = ShaderSource::glsl_es300(SOLID_GREEN_FRAG_GLSL);
    {
        let mut tx = store.tx();
        tx.edit::<Shader>(node).source(Some(&valid));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("valid GLSL recovery commit");
    assert_rgba_near(
        read_canvas_pixel(&canvas, 0.5, 0.5),
        [30, 220, 90, 255],
        2,
        "recovered valid custom GLSL",
    );

    // Switching to built-in MeshGradient must also render GPU pixels matching CPU reference.
    {
        let mut tx = store.tx();
        tx.edit::<Shader>(node)
            .preset(ShaderPreset::MeshGradient)
            .source(None)
            .time_s(0.25);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("preset recovery commit");
    assert_eq!(canvas.get_attribute("data-nv-shader").as_deref(), Some("preset"));
    let center = read_canvas_pixel(&canvas, 0.5, 0.5);
    let expected = eval_preset_rgba(ShaderPreset::MeshGradient, 0.5, 0.5, 0.25, None);
    assert_rgba_near(center, expected, 4, "MeshGradient GPU vs CPU reference");

    backend.reset();
}

#[wasm_bindgen_test]
async fn webgl2_context_loss_and_restore_survives_and_rerenders() {
    let guard = BrowserMountGuard::new("nv-shader-webgl2-context-loss");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = mount_backend(&guard.container);

    let orange = ColorRgba::rgb(240, 140, 20);
    let (custom_node, preset_node) = {
        let mut tx = store.tx();
        let custom = ShaderView::custom(ShaderSource::glsl_es300(SOLID_UNIFORM_FRAG_GLSL))
            .uniform_color("uColor", orange)
            .uniform_float("uGain", 1.0)
            .uniform_int("uSwap", 0)
            .create(&mut tx);
        tx.edit::<Layout>(custom)
            .width(Length::points(100.0))
            .height(Length::points(64.0));

        let preset = ShaderView::preset(ShaderPreset::MeshGradient)
            .time_s(0.5)
            .create(&mut tx);
        tx.edit::<Layout>(preset)
            .width(Length::points(100.0))
            .height(Length::points(64.0));

        tx.set_children(NodeId::ROOT, &[custom, preset]);
        tx.commit_into(&mut changes);
        (custom, preset)
    };
    backend.commit(&store, &changes).expect("baseline commit");

    let custom_canvas = query_canvas(&guard.container, custom_node);
    let preset_canvas = query_canvas(&guard.container, preset_node);
    assert_rgba_near(
        read_canvas_pixel(&custom_canvas, 0.5, 0.5),
        [240, 140, 20, 255],
        2,
        "baseline custom orange before context loss",
    );
    let expected_preset = eval_preset_rgba(ShaderPreset::MeshGradient, 0.5, 0.5, 0.5, None);
    assert_rgba_near(
        read_canvas_pixel(&preset_canvas, 0.5, 0.5),
        expected_preset,
        4,
        "baseline preset before context loss",
    );

    let gl_canvas = ShaderWebSystem::shared_webgl_canvas()
        .expect("shared offscreen WebGL2 canvas must be active");
    let gl = ShaderWebSystem::shared_webgl_context()
        .expect("shared WebGL2 context must be active");
    let gl_target: EventTarget = gl_canvas.clone().into();

    // 1. Synthetic `webglcontextlost` / `webglcontextrestored` events on the shared canvas.
    let init = EventInit::new();
    init.set_cancelable(true);
    let lost_ev = Event::new_with_event_init_dict("webglcontextlost", &init)
        .expect("create synthetic webglcontextlost event");
    gl_target.dispatch_event(&lost_ev).expect("dispatch webglcontextlost");
    assert!(
        lost_ev.default_prevented(),
        "ShaderWebSystem must call preventDefault() on webglcontextlost to permit restore"
    );
    flush_microtasks().await;

    assert_eq!(
        read_canvas_pixel(&custom_canvas, 0.5, 0.5),
        [0, 0, 0, 0],
        "custom shader must fall back cleanly while context is lost"
    );
    assert_rgba_near(
        read_canvas_pixel(&preset_canvas, 0.5, 0.5),
        expected_preset,
        4,
        "built-in preset must fall back to Canvas2D CPU pixels while context is lost",
    );

    let restored_ev = Event::new("webglcontextrestored")
        .expect("create synthetic webglcontextrestored event");
    gl_target
        .dispatch_event(&restored_ev)
        .expect("dispatch webglcontextrestored");
    flush_microtasks().await;
    assert_rgba_near(
        read_canvas_pixel(&custom_canvas, 0.5, 0.5),
        [240, 140, 20, 255],
        2,
        "custom shader must re-compile and re-render GPU pixels after synthetic restore",
    );

    // 2. Real `WEBGL_lose_context` extension roundtrip (fail loudly if absent in headless Chrome).
    let ext = gl
        .get_extension("WEBGL_lose_context")
        .expect("get_extension(WEBGL_lose_context) must succeed")
        .expect("headless Chrome WebGL2 must expose WEBGL_lose_context extension");
    let lose_fn = js_sys::Reflect::get(&ext, &JsValue::from_str("loseContext"))
        .expect("loseContext prop")
        .dyn_into::<js_sys::Function>()
        .expect("loseContext fn");
    let restore_fn = js_sys::Reflect::get(&ext, &JsValue::from_str("restoreContext"))
        .expect("restoreContext prop")
        .dyn_into::<js_sys::Function>()
        .expect("restoreContext fn");

    let lost_waiter = EventWaiter::listen(&gl_target, "webglcontextlost");
    lose_fn.call0(&ext).expect("ext.loseContext()");
    assert!(gl.is_context_lost(), "WEBGL_lose_context must mark WebGL2 context lost");
    assert!(
        lost_waiter.wait(3_000).await,
        "browser must fire webglcontextlost after WEBGL_lose_context.loseContext()"
    );
    // Yield a macrotask so Blink finishes `DispatchContextLostEvent` and latches
    // `restore_allowed_ = event->defaultPrevented()` before `restoreContext()` is invoked.
    yield_macrotask().await;
    flush_microtasks().await;

    assert_eq!(
        read_canvas_pixel(&custom_canvas, 0.5, 0.5),
        [0, 0, 0, 0],
        "custom shader must clear cleanly after real WEBGL_lose_context"
    );
    assert_rgba_near(
        read_canvas_pixel(&preset_canvas, 0.5, 0.5),
        expected_preset,
        4,
        "preset shader must render Canvas2D fallback after real WEBGL_lose_context",
    );

    // Explicit delta commit while lost must stay safe and never poison the program cache.
    {
        let mut tx = store.tx();
        tx.edit::<Shader>(custom_node).time_s(2.0);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("delta commit while context lost");
    assert_eq!(read_canvas_pixel(&custom_canvas, 0.5, 0.5), [0, 0, 0, 0]);

    let restored_waiter = EventWaiter::listen(&gl_target, "webglcontextrestored");
    restore_fn.call0(&ext).expect("ext.restoreContext()");
    assert!(
        restored_waiter.wait(3_000).await,
        "browser must fire webglcontextrestored after WEBGL_lose_context.restoreContext()"
    );
    flush_microtasks().await;

    assert!(!gl.is_context_lost(), "WebGL2 context must be restored");
    assert_rgba_near(
        read_canvas_pixel(&custom_canvas, 0.5, 0.5),
        [240, 140, 20, 255],
        2,
        "custom shader must automatically re-render GPU pixels after real context restore",
    );

    backend.reset();
}

#[wasm_bindgen_test]
fn teardown_node_removal_and_backend_reset_release_resources() {
    let guard = BrowserMountGuard::new("nv-shader-webgl2-teardown");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = mount_backend(&guard.container);

    let (anim_node, static_node) = {
        let mut tx = store.tx();
        let a = ShaderView::custom(ShaderSource::glsl_es300(SOLID_GREEN_FRAG_GLSL))
            .animate(true)
            .create(&mut tx);
        tx.edit::<Layout>(a)
            .width(Length::points(80.0))
            .height(Length::points(60.0));

        let b = ShaderView::preset(ShaderPreset::AuroraGlow).create(&mut tx);
        tx.edit::<Layout>(b)
            .width(Length::points(80.0))
            .height(Length::points(60.0));

        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.commit_into(&mut changes);
        (a, b)
    };
    backend.commit(&store, &changes).expect("mount two shaders");
    assert!(ShaderWebSystem::shared_webgl_context().is_some());
    assert_rgba_near(
        read_canvas_pixel(&query_canvas(&guard.container, anim_node), 0.5, 0.5),
        [30, 220, 90, 255],
        2,
        "animated shader initial frame",
    );

    // 1. Detaching `Shader` from `anim_node` removes shader attrs and leaves `static_node` live.
    {
        let mut tx = store.tx();
        tx.detach::<Shader>(anim_node);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("detach shader commit");
    let detached_el = query_node(&guard.container, anim_node).expect("detached node stays in DOM");
    assert_eq!(detached_el.get_attribute("data-nv-shader"), None);
    assert!(
        ShaderWebSystem::shared_webgl_context().is_some(),
        "shared WebGL2 context stays active while second shader node is mounted"
    );

    // 2. Removing the last shader node releases idle WebGL2 resources completely.
    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &[anim_node]);
        tx.remove(static_node);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("remove last shader node");
    assert!(query_node(&guard.container, static_node).is_none());
    assert!(
        ShaderWebSystem::shared_webgl_context().is_none(),
        "removing the last shader node must dispose the shared WebGL2 context"
    );
    assert!(ShaderWebSystem::shared_webgl_canvas().is_none());

    // 3. Re-mounting after idle disposal cleanly acquires a fresh WebGL2 context and renders again.
    let fresh_node = {
        let mut tx = store.tx();
        let n = ShaderView::custom(ShaderSource::glsl_es300(SOLID_GREEN_FRAG_GLSL)).create(&mut tx);
        tx.edit::<Layout>(n)
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.remove(anim_node);
        tx.commit_into(&mut changes);
        n
    };
    backend.commit(&store, &changes).expect("remount after idle disposal");
    assert_rgba_near(
        read_canvas_pixel(&query_canvas(&guard.container, fresh_node), 0.5, 0.5),
        [30, 220, 90, 255],
        2,
        "remounted shader after idle release",
    );

    // 4. `trim_memory` + `backend.reset()` tear down cleanly and are idempotent.
    backend.trim_memory(MemoryPressureLevel::Moderate);
    backend.trim_memory(MemoryPressureLevel::Critical);
    assert!(ShaderWebSystem::shared_webgl_context().is_none());
    backend.reset();
    backend.reset();
    assert!(ShaderWebSystem::shared_webgl_context().is_none());
    assert!(ShaderWebSystem::shared_webgl_canvas().is_none());
}

/// Red until time moves (then green); blue is the fraction of the elapsed second.
const CLOCK_FRAG_GLSL: &str = r#"#version 300 es
precision highp float;
uniform float iTime;
out vec4 fragColor;
void main() {
    float moved = step(0.0001, iTime);
    fragColor = vec4(1.0 - moved, moved, fract(iTime), 1.0);
}
"#;

/// Replaces `matchMedia` for the reduced motion query; `set(on)` flips it like the system does.
struct MotionPreference(js_sys::Object);

impl MotionPreference {
    fn install(reduce: bool) -> Self {
        let shim = js_sys::eval(
            "(() => { const real = window.matchMedia.bind(window); const q = new EventTarget(); q.matches = false; \
             window.matchMedia = (s) => s.includes('prefers-reduced-motion') ? q : real(s); \
             return { set(on) { q.matches = on; q.dispatchEvent(new Event('change')); }, \
                      restore() { window.matchMedia = real; } }; })()",
        )
        .expect("matchMedia shim");
        let shim = Self(shim.unchecked_into());
        shim.set(reduce);
        shim
    }

    fn call(&self, name: &str, arg: &JsValue) {
        let f = js_sys::Reflect::get(&self.0, &JsValue::from_str(name)).expect("shim method");
        f.unchecked_into::<js_sys::Function>().call1(&self.0, arg).expect("shim call");
    }

    fn set(&self, reduce: bool) {
        self.call("set", &JsValue::from_bool(reduce));
    }
}

impl Drop for MotionPreference {
    fn drop(&mut self) {
        self.call("restore", &JsValue::UNDEFINED);
    }
}

#[wasm_bindgen_test]
async fn animation_follows_the_reduced_motion_preference() {
    let motion = MotionPreference::install(true);
    let guard = BrowserMountGuard::new("nv-shader-webgl2-motion");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = mount_backend(&guard.container);
    let node = {
        let mut tx = store.tx();
        let n = ShaderView::custom(ShaderSource::glsl_es300(CLOCK_FRAG_GLSL)).animate(true).create(&mut tx);
        tx.edit::<Layout>(n).width(Length::points(40.0)).height(Length::points(40.0));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    backend.commit(&store, &changes).expect("commit");
    let canvas = query_canvas(&guard.container, node);
    let pixel = || read_canvas_pixel(&canvas, 0.5, 0.5);

    yield_for(120).await;
    assert_rgba_near(pixel(), [255, 0, 0, 255], 2, "reduced motion shows the first frame");

    motion.set(false);
    yield_for(200).await;
    let running = pixel();
    assert_rgba_near([running[0], running[1], 0, 255], [0, 255, 0, 255], 2, "motion allowed again: it plays");

    motion.set(true);
    yield_for(50).await;
    let held = pixel();
    assert!(held[2] >= running[2], "it stops where it was, not at the start: {held:?} after {running:?}");
    yield_for(200).await;
    assert_eq!(pixel(), held, "nothing moves while motion is reduced");

    backend.reset();
}

/// Premultiplied transparent SDF-style shader:
/// - Left third: fully transparent `(0, 0, 0, 0)`
/// - Middle third: 50% premultiplied warm amber `(128/255, 64/255, 32/255, 128/255)`
/// - Right third: opaque emerald `(30/255, 220/255, 90/255, 1.0)`
const TRANSPARENT_PREMUL_FRAG_GLSL: &str = r#"#version 300 es
precision highp float;
uniform vec2 iResolution;
out vec4 fragColor;
void main() {
    float u = gl_FragCoord.x / max(iResolution.x, 1.0);
    if (u < 0.33) {
        fragColor = vec4(0.0, 0.0, 0.0, 0.0);
    } else if (u < 0.66) {
        fragColor = vec4(128.0 / 255.0, 64.0 / 255.0, 32.0 / 255.0, 128.0 / 255.0);
    } else {
        fragColor = vec4(30.0 / 255.0, 220.0 / 255.0, 90.0 / 255.0, 1.0);
    }
}
"#;

#[wasm_bindgen_test]
fn transparent_custom_shader_has_transparent_canvas_background_and_premultiplied_pixels() {
    let guard = BrowserMountGuard::new("nv-shader-webgl2-transparent");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = mount_backend(&guard.container);

    let node = {
        let mut tx = store.tx();
        let n = ShaderView::custom(ShaderSource::glsl_es300(TRANSPARENT_PREMUL_FRAG_GLSL))
            .clip_to_bounds(true)
            .create(&mut tx);
        tx.edit::<Layout>(n)
            .width(Length::points(120.0))
            .height(Length::points(60.0));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    backend.commit(&store, &changes).expect("transparent custom shader commit");

    let canvas = query_canvas(&guard.container, node);
    let win = web_sys::window().expect("window");
    let computed = win
        .get_computed_style(&canvas)
        .expect("getComputedStyle")
        .expect("computed style");
    assert_eq!(
        computed.get_property_value("background-image").unwrap_or_default(),
        "none",
        "custom shader canvas must not paint an opaque CSS background gradient"
    );
    assert_eq!(
        computed.get_property_value("background-color").unwrap_or_default(),
        "rgba(0, 0, 0, 0)",
        "custom shader canvas background-color must stay transparent"
    );

    // Canvas2D `getImageData` returns unpremultiplied RGBA; verify transparent, semi-transparent,
    // and opaque regions all roundtrip cleanly without an opaque slate backdrop.
    assert_eq!(read_canvas_pixel(&canvas, 0.15, 0.5), [0, 0, 0, 0]);
    assert_rgba_near(
        read_canvas_pixel(&canvas, 0.5, 0.5),
        [255, 128, 64, 128],
        4,
        "semi-transparent premultiplied custom shader pixel",
    );
    assert_rgba_near(
        read_canvas_pixel(&canvas, 0.85, 0.5),
        [30, 220, 90, 255],
        2,
        "opaque custom shader pixel",
    );

    backend.reset();
}

#[wasm_bindgen_test]
fn shared_custom_program_zeroes_omitted_uniforms_across_nodes() {
    let guard = BrowserMountGuard::new("nv-shader-webgl2-shared-uniform-zero");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = mount_backend(&guard.container);

    let source = ShaderSource::glsl_es300(SOLID_UNIFORM_FRAG_GLSL);
    let (node_a, node_b, node_c) = {
        let mut tx = store.tx();
        let a = ShaderView::custom(source.clone())
            .uniform_color("uColor", ColorRgba::rgb(240, 60, 20))
            .uniform_float("uGain", 1.0)
            .uniform_int("uSwap", 1)
            .create(&mut tx);
        tx.edit::<Layout>(a)
            .width(Length::points(64.0))
            .height(Length::points(48.0));

        // Shares the same compiled `WebGlProgram` as `a`, but omits `uSwap`: must zero `uSwap` to 0.
        let b = ShaderView::custom(source.clone())
            .uniform_color("uColor", ColorRgba::rgb(200, 100, 40))
            .uniform_float("uGain", 1.0)
            .create(&mut tx);
        tx.edit::<Layout>(b)
            .width(Length::points(64.0))
            .height(Length::points(48.0));

        // Shares the same compiled `WebGlProgram` with no uniforms at all: must zero every custom uniform.
        let c = ShaderView::custom(source).create(&mut tx);
        tx.edit::<Layout>(c)
            .width(Length::points(64.0))
            .height(Length::points(48.0));

        tx.set_children(NodeId::ROOT, &[a, b, c]);
        tx.commit_into(&mut changes);
        (a, b, c)
    };
    backend
        .commit(&store, &changes)
        .expect("shared custom shader program commit");

    assert_rgba_near(
        read_canvas_pixel(&query_canvas(&guard.container, node_a), 0.5, 0.5),
        [60, 20, 240, 255],
        2,
        "node A with uSwap=1 renders GBR",
    );
    assert_rgba_near(
        read_canvas_pixel(&query_canvas(&guard.container, node_b), 0.5, 0.5),
        [200, 100, 40, 255],
        2,
        "node B omitting uSwap must not inherit node A's uSwap=1",
    );
    assert_rgba_near(
        read_canvas_pixel(&query_canvas(&guard.container, node_c), 0.5, 0.5),
        [0, 0, 0, 255],
        2,
        "node C with no uniforms must zero uColor and uGain",
    );

    backend.reset();
}

#[wasm_bindgen_test]
fn absolute_inset_shader_canvas_stretches_to_parent_box_in_browser() {
    use nativeview_tables::tables::Position;

    let guard = BrowserMountGuard::new("nv-shader-webgl2-inset-stretch");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = mount_backend(&guard.container);

    let canvas_node = {
        let mut tx = store.tx();
        let parent = tx.create();
        tx.edit::<Layout>(parent)
            .position(Position::Relative)
            .width(Length::points(210.0))
            .height(Length::points(210.0));

        let n = ShaderView::custom(ShaderSource::glsl_es300(SOLID_UNIFORM_FRAG_GLSL))
            .uniform_color("uColor", ColorRgba::rgb(241, 65, 27))
            .uniform_float("uGain", 1.0)
            .uniform_int("uSwap", 0)
            .clip_to_bounds(false)
            .create(&mut tx);
        tx.edit::<Layout>(n)
            .position(Position::Absolute)
            .inset_top(Length::points(0.0))
            .inset_right(Length::points(0.0))
            .inset_bottom(Length::points(0.0))
            .inset_left(Length::points(0.0));

        tx.set_children(parent, &[n]);
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.commit_into(&mut changes);
        n
    };
    backend
        .commit(&store, &changes)
        .expect("inset shader canvas commit");

    let canvas = query_canvas(&guard.container, canvas_node);
    let rect = canvas.get_bounding_client_rect();
    assert!(
        (rect.width() - 210.0).abs() < 1.0 && (rect.height() - 210.0).abs() < 1.0,
        "inset:0 shader <canvas> must fill its 210x210 parent instead of HTML 300x150 default, got {}x{}",
        rect.width(),
        rect.height()
    );
    assert_rgba_near(
        read_canvas_pixel(&canvas, 0.5, 0.5),
        [241, 65, 27, 255],
        2,
        "inset-stretched custom shader renders across 210x210 box",
    );

    backend.reset();
}

#[wasm_bindgen_test]
async fn param_override_updates_webgl2_pixels_without_uniform_attr_mutation() {
    use nativeview_abi::{NvParamOverride, xxh64};
    use nativeview_engine::ParamOverrideStore;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let guard = BrowserMountGuard::new("nv-shader-webgl2-param-override");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = mount_backend(&guard.container);

    let node = {
        let mut tx = store.tx();
        let n = ShaderView::custom(ShaderSource::glsl_es300(SOLID_UNIFORM_FRAG_GLSL))
            .uniform_color("uColor", ColorRgba::rgb(240, 20, 20))
            .uniform_float("uGain", 1.0)
            .uniform_int("uSwap", 0)
            .create(&mut tx);
        tx.edit::<Layout>(n)
            .width(Length::points(64.0))
            .height(Length::points(48.0));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    backend
        .commit(&store, &changes)
        .expect("initial param override commit");

    let canvas = query_canvas(&guard.container, node);
    let initial_uniform_attr = canvas.get_attribute("data-nv-shader-uniforms");
    assert_rgba_near(
        read_canvas_pixel(&canvas, 0.5, 0.5),
        [240, 20, 20, 255],
        2,
        "authored initial pixel before override",
    );

    let active = Arc::new(AtomicBool::new(true));
    let active_flag = Arc::clone(&active);
    let owner = 0x51C2_0001_u64;
    let key_color = xxh64(b"uColor", 0);
    let key_swap = xxh64(b"uSwap", 0);
    ParamOverrideStore::global().register_sampler(
        owner,
        Arc::new(move |target, out| {
            if target == node && active_flag.load(Ordering::Relaxed) {
                out.push(NvParamOverride::color_rgba(target, key_color, [0.0, 0.8, 0.2, 1.0]));
                out.push(NvParamOverride::i32(target, key_swap, 1));
            }
            false
        }),
    );
    ParamOverrideStore::global().notify_changed();
    flush_microtasks().await;

    assert_eq!(
        canvas.get_attribute("data-nv-shader-uniforms"),
        initial_uniform_attr,
        "live ParamOverride must not mutate data-nv-shader-uniforms attribute"
    );
    assert_rgba_near(
        read_canvas_pixel(&canvas, 0.5, 0.5),
        [204, 51, 0, 255],
        2,
        "live ParamOverride updates WebGL2 uColor + uSwap (GBR) without NodeStore commit",
    );

    active.store(false, Ordering::Relaxed);
    ParamOverrideStore::global().unregister_sampler(owner);
    ParamOverrideStore::global().notify_changed();
    flush_microtasks().await;

    assert_rgba_near(
        read_canvas_pixel(&canvas, 0.5, 0.5),
        [240, 20, 20, 255],
        2,
        "clearing ParamOverride restores authored WebGL2 pixel",
    );

    backend.reset();
}
