//! Live headless-Chrome WebGL2 `wasm-bindgen-test` suite verifying `ShaderWebSystem` and
//! `ShowcaseApp` end-to-end on real browser WebGL2 + `<canvas>` blitting:
//! - Live WebGL2 context acquisition in headless Chrome;
//! - All 5 built-in presets (`MeshGradient`, `AuroraGlow`, `RippleWave`, `NoiseGrain`,
//!   `ChromaticGlass`) compile, render non-transparent pixels, and change output on switch;
//! - Custom GLSL ES 3.00 `ShaderSource` (`CustomPlasma`) compiles, binds custom uniforms
//!   (`uColorA`, `uColorB`, `uIntensity`, `iTime`, `iResolution`), and renders GPU pixels
//!   (Canvas2D fallback clears transparent for `ShaderPreset::Custom`, proving real WebGL2);
//! - Palette switching, time stepping, animate/pause attributes, CPU-reference parity on
//!   `MeshGradient`, and clean unmount teardown.

#![cfg(all(target_arch = "wasm32", feature = "web"))]
#![allow(clippy::panic)]

use nativeview_shader::{ShaderPreset, ShaderUniforms, eval_preset_rgba};
use nativeview_shader_showcase::{
    SHADER_HEIGHT, SHADER_WIDTH, ShaderMode, ShaderPalette, ShaderShowcaseParams,
    build_custom_shader_source, state::build_uniforms, web_mount::start_shader_showcase,
};
use nativeview_store::{FlatResource, ValidatedWords};
use wasm_bindgen::{JsCast, prelude::wasm_bindgen};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{CanvasRenderingContext2d, Document, HtmlCanvasElement, HtmlElement};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen(inline_js = "
let __nvConsoleErrors = [];
let __nvOrigConsoleError = null;
export function nv_install_console_error_spy() {
    __nvConsoleErrors = [];
    if (!__nvOrigConsoleError) {
        __nvOrigConsoleError = console.error;
        console.error = (...args) => {
            __nvConsoleErrors.push(args.map((a) => String(a)).join(' '));
            __nvOrigConsoleError.apply(console, args);
        };
    }
}
export function nv_take_console_errors() {
    const joined = __nvConsoleErrors.join(' | ');
    __nvConsoleErrors = [];
    return joined;
}
export function nv_restore_console_error_spy() {
    if (__nvOrigConsoleError) {
        console.error = __nvOrigConsoleError;
        __nvOrigConsoleError = null;
    }
    __nvConsoleErrors = [];
}
")]
extern "C" {
    fn nv_install_console_error_spy();
    fn nv_take_console_errors() -> String;
    fn nv_restore_console_error_spy();
}

struct ConsoleErrorSpyGuard;

impl ConsoleErrorSpyGuard {
    fn install() -> Self {
        nv_install_console_error_spy();
        Self
    }
}

impl Drop for ConsoleErrorSpyGuard {
    fn drop(&mut self) {
        nv_restore_console_error_spy();
    }
}

struct BrowserMountGuard {
    mount: web_sys::Element,
}

impl BrowserMountGuard {
    fn new(document: &Document, id: &str) -> Self {
        let body = document.body().expect("document.body");
        let mount = document.create_element("div").expect("create mount div");
        mount.set_id(id);
        let html_mount: HtmlElement = mount.clone().dyn_into().expect("HtmlElement");
        let _ = html_mount.style().set_property("width", "960px");
        let _ = html_mount.style().set_property("height", "640px");
        body.append_child(&mount).expect("append mount div");
        Self { mount }
    }
}

impl Drop for BrowserMountGuard {
    fn drop(&mut self) {
        self.mount.remove();
    }
}

fn document() -> Document {
    web_sys::window()
        .expect("window")
        .document()
        .expect("document")
}

fn query_html(doc: &Document, test_id: &str) -> HtmlElement {
    let sel = format!("[data-testid=\"{test_id}\"]");
    doc.query_selector(&sel)
        .expect("query_selector")
        .expect("element must exist")
        .dyn_into::<HtmlElement>()
        .expect("HtmlElement")
}

fn query_canvas(doc: &Document, test_id: &str) -> HtmlCanvasElement {
    let sel = format!("[data-testid=\"{test_id}\"]");
    doc.query_selector(&sel)
        .expect("query_selector")
        .expect("shader canvas must exist")
        .dyn_into::<HtmlCanvasElement>()
        .expect("shader node must be an HtmlCanvasElement")
}

/// Reads the entire 2D blit target of `canvas` once as `(width, height, rgba_bytes)`.
fn read_canvas_rgba(canvas: &HtmlCanvasElement) -> (u32, u32, Vec<u8>) {
    let w = canvas.width();
    let h = canvas.height();
    assert!(w >= 16 && h >= 16, "backing store too small: {w}x{h}");
    let ctx: CanvasRenderingContext2d = canvas
        .get_context("2d")
        .expect("get_context(2d)")
        .expect("2d context")
        .dyn_into()
        .expect("CanvasRenderingContext2d");
    let img = ctx
        .get_image_data(0.0, 0.0, f64::from(w), f64::from(h))
        .expect("get_image_data");
    (w, h, img.data().0)
}

/// Samples a 5x5 interior grid from an RGBA pixel buffer.
fn sample_grid_from_rgba(w: u32, h: u32, raw: &[u8]) -> Vec<[u8; 4]> {
    let mut out = Vec::with_capacity(25);
    for gy in 1..=5u32 {
        let py = (h * gy) / 6;
        for gx in 1..=5u32 {
            let px = (w * gx) / 6;
            let idx = ((py * w + px) * 4) as usize;
            out.push([raw[idx], raw[idx + 1], raw[idx + 2], raw[idx + 3]]);
        }
    }
    out
}

/// Samples a 5x5 interior grid from `canvas` via its 2D blit target and returns `(r, g, b, a)`.
fn sample_canvas_grid(canvas: &HtmlCanvasElement) -> Vec<[u8; 4]> {
    let (w, h, raw) = read_canvas_rgba(canvas);
    sample_grid_from_rgba(w, h, &raw)
}

fn max_channel_diff(a: &[[u8; 4]], b: &[[u8; 4]]) -> u8 {
    a.iter()
        .zip(b.iter())
        .flat_map(|(p, q)| (0..4).map(move |c| p[c].abs_diff(q[c])))
        .max()
        .unwrap_or(0)
}

#[wasm_bindgen_test]
fn webgl2_context_is_available_in_headless_chrome() {
    let doc = document();
    let probe: HtmlCanvasElement = doc
        .create_element("canvas")
        .expect("create canvas")
        .dyn_into()
        .expect("HtmlCanvasElement");
    probe.set_width(8);
    probe.set_height(8);
    let ctx = probe
        .get_context("webgl2")
        .expect("get_context(webgl2)")
        .expect("headless Chrome must provide a live WebGL2RenderingContext");
    let gl: web_sys::WebGl2RenderingContext = ctx
        .dyn_into()
        .expect("WebGl2RenderingContext");
    assert!(!gl.is_context_lost(), "WebGL2 context must not start lost");
}

#[wasm_bindgen_test]
fn shader_showcase_webgl2_presets_custom_glsl_and_uniforms_render_live() {
    let _console_spy = ConsoleErrorSpyGuard::install();
    let doc = document();
    let _guard = BrowserMountGuard::new(&doc, "nv-shader-webgl2-mount");
    let handle = start_shader_showcase("nv-shader-webgl2-mount").expect("mount shader showcase");
    handle.flush();

    let canvas = query_canvas(&doc, "showcase-shader");
    assert_eq!(canvas.get_attribute("data-nv-shader").as_deref(), Some("preset"));
    assert_eq!(
        canvas.get_attribute("data-nv-shader-preset").as_deref(),
        Some(ShaderPreset::MeshGradient.as_str())
    );
    let client_w = canvas.client_width() as u32;
    let client_h = canvas.client_height() as u32;
    assert!(
        client_w >= (SHADER_WIDTH as u32).saturating_sub(4)
            && client_h >= (SHADER_HEIGHT as u32).saturating_sub(4),
        "expected client size near {}x{}, got {client_w}x{client_h}",
        SHADER_WIDTH as u32,
        SHADER_HEIGHT as u32
    );
    assert!(
        canvas.width() >= client_w && canvas.height() >= client_h,
        "expected backing store >= {client_w}x{client_h}, got {}x{}",
        canvas.width(),
        canvas.height()
    );

    // 1. Verify MeshGradient GPU pixels strictly match the top-down CPU reference evaluator
    //    (single readback reused for both the 5x5 grid and the 3x3 parity comparison).
    let (w, h, raw) = read_canvas_rgba(&canvas);
    let mesh_samples = sample_grid_from_rgba(w, h, &raw);
    assert!(
        mesh_samples.iter().all(|p| p[3] >= 250),
        "MeshGradient pixels must be opaque"
    );
    let default_params = ShaderShowcaseParams::default();
    let default_uniforms = build_uniforms(default_params);
    let mut uniform_words = Vec::new();
    assert!(default_uniforms.write_words(&mut uniform_words), "encode default uniforms");
    let uview = ValidatedWords::<ShaderUniforms>::try_new(&uniform_words).map(ShaderUniforms::view);
    let mut max_ref_err = 0u8;
    for gy in 1..=3u32 {
        let py = (h * gy) / 4;
        for gx in 1..=3u32 {
            let px = (w * gx) / 4;
            let idx = ((py * w + px) * 4) as usize;
            let got = [raw[idx], raw[idx + 1], raw[idx + 2], raw[idx + 3]];
            // `GLSL_MESH_GRADIENT` already normalizes `gl_FragCoord.y` top-down and WebGL2 blits
            // top-down onto the 2D canvas, so canvas `(px, py)` matches `eval_preset_rgba` directly.
            let uv_x = (px as f32 + 0.5) / (w as f32);
            let uv_y = (py as f32 + 0.5) / (h as f32);
            let expected = eval_preset_rgba(
                ShaderPreset::MeshGradient,
                uv_x,
                uv_y,
                default_params.time_s,
                uview,
            );
            let err = (0..4).map(|c| got[c].abs_diff(expected[c])).max().unwrap_or(0);
            max_ref_err = max_ref_err.max(err);
        }
    }
    assert!(
        max_ref_err <= 4,
        "WebGL2 MeshGradient diverged from top-down CPU reference by {max_ref_err} channels"
    );

    // 2. Switch across every built-in preset and verify live DOM attrs & distinct GPU pixels.
    let mut prev_samples = mesh_samples.clone();
    for mode in [
        ShaderMode::AuroraGlow,
        ShaderMode::RippleWave,
        ShaderMode::NoiseGrain,
        ShaderMode::ChromaticGlass,
    ] {
        let expected_attr = mode.preset().as_str();
        query_html(&doc, mode.test_id()).click();
        handle.flush();
        assert_eq!(canvas.get_attribute("data-nv-shader").as_deref(), Some("preset"));
        assert_eq!(
            canvas.get_attribute("data-nv-shader-preset").as_deref(),
            Some(expected_attr)
        );
        let samples = sample_canvas_grid(&canvas);
        assert!(
            samples.iter().any(|p| p[3] > 200),
            "preset {expected_attr} rendered transparent"
        );
        let diff = max_channel_diff(&prev_samples, &samples);
        assert!(
            diff >= 8,
            "switching to {expected_attr} did not visibly update canvas (max diff {diff})"
        );
        prev_samples = samples;
    }

    // 3. Custom GLSL ES 3.00 shader proves live WebGL2 GPU compilation + custom uniform upload
    //    (Canvas2D fallback clears transparent for `ShaderPreset::Custom`).
    query_html(&doc, ShaderMode::CustomPlasma.test_id()).click();
    handle.flush();
    assert_eq!(canvas.get_attribute("data-nv-shader").as_deref(), Some("custom"));
    assert_eq!(canvas.get_attribute("data-nv-shader-preset").as_deref(), Some("custom"));
    let custom_oceanic = sample_canvas_grid(&canvas);
    assert!(
        custom_oceanic.iter().all(|p| p[3] >= 250),
        "CustomPlasma GLSL ES 3.00 must render opaque GPU pixels via WebGL2 (got {custom_oceanic:?})"
    );
    let min_r = custom_oceanic.iter().map(|p| p[0]).min().unwrap_or(0);
    let max_r = custom_oceanic.iter().map(|p| p[0]).max().unwrap_or(0);
    assert!(
        max_r.saturating_sub(min_r) >= 10,
        "CustomPlasma wave should vary spatially across the canvas (r range {min_r}..{max_r})"
    );

    // 4. Palette switch (Oceanic -> Sunset) updates uColorA/uColorB live on GPU.
    query_html(&doc, "btn-palette").click();
    handle.flush();
    let custom_sunset = sample_canvas_grid(&canvas);
    let palette_diff = max_channel_diff(&custom_oceanic, &custom_sunset);
    assert!(
        palette_diff >= 40,
        "Switching Oceanic -> Sunset palette must visibly change CustomPlasma GPU pixels (diff {palette_diff})"
    );

    // 5. Stepping time (+0.25s) updates iTime uniform live on GPU.
    query_html(&doc, "btn-step-time").click();
    handle.flush();
    let custom_stepped = sample_canvas_grid(&canvas);
    let time_diff = max_channel_diff(&custom_sunset, &custom_stepped);
    assert!(
        time_diff >= 4,
        "Stepping iTime +0.25s must visibly update CustomPlasma GPU pixels (diff {time_diff})"
    );
    let status = query_html(&doc, "badge-status").text_content().unwrap_or_default();
    assert!(
        status.contains(ShaderPalette::Sunset.label()) && status.contains("t=1.00s"),
        "unexpected status badge text: {status:?}"
    );

    // 6. Animate & Pause toggles synchronize `data-nv-shader-animate` / `data-nv-shader-paused`.
    query_html(&doc, "btn-animate").click();
    handle.flush();
    assert_eq!(
        canvas.get_attribute("data-nv-shader-animate").as_deref(),
        Some("true")
    );
    query_html(&doc, "btn-pause").click();
    handle.flush();
    assert_eq!(canvas.get_attribute("data-nv-shader-animate"), None);
    assert_eq!(
        canvas.get_attribute("data-nv-shader-paused").as_deref(),
        Some("true")
    );

    // 7. WESL-compiled 6-target `ShaderMode::WeslPrism` (`mode-wesl`) compiles and renders
    //    non-uniform GPU pixels on live WebGL2 with zero console errors!
    let pre_wesl_errors = nv_take_console_errors();
    assert!(
        pre_wesl_errors.is_empty(),
        "unexpected console errors prior to WeslPrism: {pre_wesl_errors}"
    );
    query_html(&doc, ShaderMode::WeslPrism.test_id()).click();
    handle.flush();
    assert_eq!(canvas.get_attribute("data-nv-shader").as_deref(), Some("custom"));
    assert_eq!(canvas.get_attribute("data-nv-shader-preset").as_deref(), Some("custom"));
    let wesl_samples = sample_canvas_grid(&canvas);
    assert!(
        wesl_samples.iter().all(|p| p[3] >= 250),
        "WeslPrism WESL->Naga->GLSL ES 3.00 must render opaque GPU pixels via WebGL2 (got {wesl_samples:?})"
    );
    let wesl_spread = (0..3)
        .map(|ch| {
            let lo = wesl_samples.iter().map(|p| p[ch]).min().unwrap_or(0);
            let hi = wesl_samples.iter().map(|p| p[ch]).max().unwrap_or(0);
            hi.saturating_sub(lo)
        })
        .max()
        .unwrap_or(0);
    assert!(
        wesl_spread >= 15,
        "WeslPrism must render spatially non-uniform prism bands across the canvas (max channel spread {wesl_spread}, samples={wesl_samples:?})"
    );
    let wesl_vs_custom = max_channel_diff(&custom_stepped, &wesl_samples);
    assert!(
        wesl_vs_custom >= 15,
        "switching CustomPlasma -> WeslPrism must visibly change GPU output (diff {wesl_vs_custom})"
    );
    // Cycling palette on WeslPrism updates WESL uniforms (`uColorA`, `uColorB`, `uAccent`) live.
    query_html(&doc, "btn-palette").click();
    handle.flush();
    let wesl_emerald = sample_canvas_grid(&canvas);
    let wesl_palette_diff = max_channel_diff(&wesl_samples, &wesl_emerald);
    assert!(
        wesl_palette_diff >= 20,
        "cycling palette on WeslPrism must visibly update GPU pixels (diff {wesl_palette_diff})"
    );
    let wesl_errors = nv_take_console_errors();
    assert!(
        wesl_errors.is_empty(),
        "WeslPrism WebGL2 render emitted console errors: {wesl_errors}"
    );

    // 8. Clean Drop unmount removes mounted DOM nodes.
    drop(handle);
    assert!(
        doc.query_selector("[data-testid=\"showcase-shader\"]")
            .expect("query after drop")
            .is_none(),
        "dropping WebShaderShowcaseHandle must unmount the shader canvas"
    );
}

#[wasm_bindgen_test]
fn invalid_custom_glsl_falls_back_gracefully_and_recovers_webgl2() {
    use nativeview_backend_web::WebTableRegistry;
    use nativeview_backend_web_runtime::mount_reactive_app_with;
    use nativeview_shader::{ShaderSource, ShaderView, shader_modifier};
    use nativeview_style::TypedStyle;
    use nativeview_ui::{Button, ButtonSize};
    use nativeview_view::view;

    let doc = document();
    let _guard = BrowserMountGuard::new(&doc, "nv-shader-invalid-glsl-mount");

    let controller = mount_reactive_app_with(
        || {
            // 0 = broken custom GLSL, 1 = valid custom GLSL (proves live WebGL2 recovery because
            // Canvas2D fallback clears transparent for custom shaders), 2 = built-in MeshGradient.
            let phase = nativeview_reactive::LocalSignal::new(0u8);
            let broken_source = ShaderSource::new().with_glsl_es300(
                "#version 300 es\nprecision highp float;\nvoid main() { THIS_IS_NOT_VALID_GLSL }\n",
            );
            let valid_custom = build_custom_shader_source();
            let valid_uniforms = build_uniforms(ShaderShowcaseParams {
                mode: ShaderMode::CustomPlasma,
                ..ShaderShowcaseParams::default()
            });
            let m = shader_modifier(move || match phase.get() {
                0 => ShaderView::custom(broken_source.clone()).time_s(0.5),
                1 => ShaderView::custom(valid_custom.clone())
                    .time_s(0.5)
                    .uniforms(valid_uniforms.clone()),
                _ => ShaderView::preset(ShaderPreset::MeshGradient).time_s(0.5),
            });
            view! {
                Node(style: TypedStyle::col().gap(8.0)) {
                    Node(
                        test_id: "broken-shader-canvas",
                        with: m,
                        style: TypedStyle::new().width_px(120.0).height_px(80.0),
                    )
                    Button(
                        test_id: "btn-recover-custom",
                        size: ButtonSize::Sm,
                        on_press: move |()| phase.set(1),
                    ) {
                        Text("Recover Custom")
                    }
                    Button(
                        test_id: "btn-recover-preset",
                        size: ButtonSize::Sm,
                        on_press: move |()| phase.set(2),
                    ) {
                        Text("Recover Preset")
                    }
                }
            }
        },
        "nv-shader-invalid-glsl-mount",
        |reg: &mut WebTableRegistry| {
            reg.register(nativeview_shader_web::ShaderWebSystem::new());
        },
    )
    .expect("mount invalid-glsl test app");
    let _ = controller.pump_events();

    // Frame 1: broken custom GLSL compiles to Failed cache entry and clears transparent without throwing.
    let canvas = query_canvas(&doc, "broken-shader-canvas");
    assert_eq!(canvas.get_attribute("data-nv-shader").as_deref(), Some("custom"));
    let broken_samples = sample_canvas_grid(&canvas);
    assert!(
        broken_samples.iter().all(|p| p[3] == 0),
        "broken custom GLSL must fall back to cleared transparent canvas (got {broken_samples:?})"
    );

    // Frame 2: switching to valid custom GLSL ES 3.00 proves the shared WebGL2 context itself
    // recovered (Canvas2D fallback always clears transparent for custom shaders).
    query_html(&doc, "btn-recover-custom").click();
    let _ = controller.pump_events();
    assert_eq!(canvas.get_attribute("data-nv-shader").as_deref(), Some("custom"));
    let custom_recovered = sample_canvas_grid(&canvas);
    assert!(
        custom_recovered.iter().all(|p| p[3] >= 250),
        "valid custom GLSL after a broken shader must render opaque GPU pixels via WebGL2 (got {custom_recovered:?})"
    );
    let min_r = custom_recovered.iter().map(|p| p[0]).min().unwrap_or(0);
    let max_r = custom_recovered.iter().map(|p| p[0]).max().unwrap_or(0);
    assert!(
        max_r.saturating_sub(min_r) >= 10,
        "recovered custom GLSL must vary spatially across the canvas (r range {min_r}..{max_r})"
    );

    // Frame 3: switching to built-in MeshGradient also renders opaque GPU pixels cleanly.
    query_html(&doc, "btn-recover-preset").click();
    let _ = controller.pump_events();
    assert_eq!(canvas.get_attribute("data-nv-shader").as_deref(), Some("preset"));
    let preset_recovered = sample_canvas_grid(&canvas);
    assert!(
        preset_recovered.iter().all(|p| p[3] >= 250),
        "switching to MeshGradient must render opaque GPU pixels"
    );

    controller.unmount();
}
