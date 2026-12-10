#![deny(missing_docs)]

//! Integration tests for `shader!` and `include_shader!` compile-time macros, reflection-generated
//! typed uniform builders, `NodeStore` interning, and live Skia `RuntimeEffect` pixel rendering.

use nativeview_abi::ColorRgba;
use nativeview_shader::{
    Shader, ShaderFlags, ShaderLanguage, ShaderPreset, ShaderSource, ShaderUniformValue,
    ShaderUniforms, ShaderView,
};
use nativeview_shader_macros::{include_shader, shader};
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore};

shader! {
    /// Inline plasma shader exercising all supported uniform scalar/vector kinds.
    pub struct PlasmaShader;
    source = r#"
        struct Uniforms {
            iResolution: vec2<f32>,
            iTime: f32,
            iScale: f32,
            uTint: vec4<f32>,
            uSpeed: f32,
            uCenter: vec2<f32>,
            uWeights: vec3<f32>,
            uMode: i32,
            uSteps: u32,
        };
        @group(0) @binding(0) var<uniform> u: Uniforms;

        @fragment
        fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
            let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
            let mode_boost = select(0.0, 0.2, u.uMode == 3);
            let r = clamp(u.uTint.r * u.uSpeed + mode_boost, 0.0, 1.0);
            let g = clamp(uv.x * 0.5 + u.uCenter.x * 0.25 + dot(u.uWeights, vec3<f32>(0.1, 0.1, 0.1)), 0.0, 1.0);
            let b = clamp(u.iTime * 0.4 * u.iScale + f32(u.uSteps) * 0.05, 0.0, 1.0);
            return vec4<f32>(r, g, b, 1.0);
        }
    "#;
}

shader! {
    /// Subset-target inline WESL shader with `high_quality = true`.
    pub struct SubsetHighShader;
    source = r#"
        struct Uniforms {
            iResolution: vec2<f32>,
            uGain: f32,
        };
        @group(0) @binding(0) var<uniform> u: Uniforms;

        @fragment
        fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
            let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
            @if(high_quality)
            return vec4<f32>(clamp(uv.x * u.uGain + 0.35, 0.0, 1.0), uv.y, 0.8, 1.0);
            @if(!high_quality)
            return vec4<f32>(clamp(uv.x * u.uGain, 0.0, 1.0), uv.y, 0.2, 1.0);
        }
    "#;
    targets = [sksl, wgsl];
    features = [high_quality = true, debug_grid = false];
}

shader! {
    /// Subset-target inline WESL shader with `high_quality = false`.
    pub struct SubsetLowShader;
    source = r#"
        struct Uniforms {
            iResolution: vec2<f32>,
            uGain: f32,
        };
        @group(0) @binding(0) var<uniform> u: Uniforms;

        @fragment
        fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
            let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
            @if(high_quality)
            return vec4<f32>(clamp(uv.x * u.uGain + 0.35, 0.0, 1.0), uv.y, 0.8, 1.0);
            @if(!high_quality)
            return vec4<f32>(clamp(uv.x * u.uGain, 0.0, 1.0), uv.y, 0.2, 1.0);
        }
    "#;
    targets = [sksl, wgsl];
    features = [high_quality = false];
}

shader! {
    /// Zero-uniform private-crate shader and raw keyword setter coverage.
    pub(crate) struct SolidShader;
    source = r#"
        @fragment
        fn fs_main() -> @location(0) vec4<f32> {
            return vec4<f32>(0.25, 0.5, 0.75, 1.0);
        }
    "#;
    targets = [sksl, msl, spirv];
}

shader! {
    /// Shader whose uniform names are Rust 2024 keywords (`gen`, `box`), mapped to `r#gen` / `r#box`.
    struct KeywordUniformShader;
    source = r#"
        struct Uniforms {
            gen: i32,
            box: f32,
        };
        @group(0) @binding(0) var<uniform> u: Uniforms;

        @fragment
        fn fs_main() -> @location(0) vec4<f32> {
            return vec4<f32>(u.box, f32(u.gen) * 0.1, 0.0, 1.0);
        }
    "#;
    targets = [wgsl];
}

include_shader! {
    /// Multi-file WESL aurora shader with `vivid = true`.
    pub struct AuroraVividShader;
    path = "tests/shaders/aurora.wesl";
    root = "tests/shaders";
    features = [vivid = true];
}

include_shader! {
    /// Multi-file WESL aurora shader with `vivid = false`.
    pub struct AuroraMutedShader;
    path = "tests/shaders/aurora.wesl";
    root = "tests/shaders";
    features = [vivid = false];
}

include_shader! {
    /// Multi-file WESL shader using default `root` (parent directory of `path`).
    pub struct NestedCardShader;
    path = "tests/shaders/nested/card.wesl";
    targets = [sksl, glsl_es300, wgsl];
}

fn assert_marker_traits<T: core::fmt::Debug + Clone + Copy + Default>() {}

#[test]
fn inline_shader_all_six_targets_reflection_and_nodestore_interning() {
    assert_marker_traits::<PlasmaShader>();
    assert_eq!(core::mem::size_of::<PlasmaShader>(), 0);
    let marker = PlasmaShader;
    let _copied = marker;
    assert_eq!(format!("{marker:?}"), "PlasmaShader");

    assert!(PlasmaShader::SKSL.is_some());
    assert!(PlasmaShader::GLSL_ES300.is_some());
    assert!(PlasmaShader::WGSL.is_some());
    assert!(PlasmaShader::MSL.is_some());
    assert!(PlasmaShader::HLSL.is_some());
    assert!(PlasmaShader::SPIRV.is_some());
    assert_eq!(PlasmaShader::ENTRY_POINT, "fs_main");
    assert_eq!(PlasmaShader::STD140_SIZE_BYTES, 80);

    let src = PlasmaShader::source();
    src.validate_targets().expect("compiled source must validate");
    for lang in [
        ShaderLanguage::Sksl,
        ShaderLanguage::GlslEs300,
        ShaderLanguage::Wgsl,
        ShaderLanguage::Msl,
        ShaderLanguage::Hlsl,
        ShaderLanguage::Spirv,
    ] {
        assert!(src.has_language(lang), "missing target {}", lang.as_str());
    }

    let mut words = Vec::new();
    assert!(src.write_words(&mut words));
    assert!(ShaderSource::validate(&words));

    let view: ShaderView = PlasmaShader::view()
        .u_tint([0.2, 0.4, 0.6, 1.0])
        .u_tint_color(ColorRgba::rgba(102, 51, 204, 255))
        .u_speed(1.5)
        .u_center([0.4, 0.6])
        .u_weights([0.2, 0.3, 0.5])
        .u_mode(3)
        .u_steps(4)
        .time_s(1.25)
        .animate(true)
        .clip_to_bounds(false)
        .paused(true)
        .into();

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = view.create(&mut tx);
    tx.set_children(NodeId::ROOT, &[node]);
    tx.commit_into(&mut ChangeSet::default());

    let row = store.try_row::<Shader>(node).expect("shader row");
    assert_eq!(row.preset(), ShaderPreset::Custom);
    assert_eq!(row.time_s(), 1.25);
    let flags = ShaderFlags(row.shader_flags());
    assert!(flags.animate());
    assert!(!flags.clip_to_bounds());
    assert!(flags.paused());

    let interned = store
        .resource::<ShaderSource>(row.source())
        .expect("interned ShaderSource");
    assert_eq!(interned.sksl(), PlasmaShader::SKSL);
    assert_eq!(interned.glsl_es300(), PlasmaShader::GLSL_ES300);
    assert_eq!(interned.wgsl(), PlasmaShader::WGSL);
    assert_eq!(interned.msl(), PlasmaShader::MSL);
    assert_eq!(interned.hlsl(), PlasmaShader::HLSL);
    assert_eq!(interned.spirv_words(), PlasmaShader::SPIRV);

    let uniforms = store
        .resource::<ShaderUniforms>(row.uniforms())
        .expect("interned ShaderUniforms");
    assert_eq!(
        uniforms.get("uTint"),
        Some(ShaderUniformValue::Color(ColorRgba::rgba(102, 51, 204, 255)))
    );
    assert_eq!(uniforms.get("uSpeed"), Some(ShaderUniformValue::Float(1.5)));
    assert_eq!(
        uniforms.get("uCenter"),
        Some(ShaderUniformValue::Vec2([0.4, 0.6]))
    );
    assert_eq!(
        uniforms.get("uWeights"),
        Some(ShaderUniformValue::Vec3([0.2, 0.3, 0.5]))
    );
    assert_eq!(uniforms.get("uMode"), Some(ShaderUniformValue::Int(3)));
    assert_eq!(uniforms.get("uSteps"), Some(ShaderUniformValue::Int(4)));
}

#[test]
fn target_subsets_inline_wesl_features_zero_uniform_and_raw_keyword_setters() {
    assert!(SubsetHighShader::SKSL.is_some());
    assert!(SubsetHighShader::WGSL.is_some());
    assert!(SubsetHighShader::GLSL_ES300.is_none());
    assert!(SubsetHighShader::MSL.is_none());
    assert!(SubsetHighShader::HLSL.is_none());
    assert!(SubsetHighShader::SPIRV.is_none());

    assert_ne!(SubsetHighShader::WGSL, SubsetLowShader::WGSL);
    assert!(SubsetHighShader::WGSL.expect("wgsl").contains("0.35"));
    assert!(!SubsetLowShader::WGSL.expect("wgsl").contains("0.35"));

    let sub_src = SubsetHighShader::source();
    assert!(sub_src.has_language(ShaderLanguage::Sksl));
    assert!(sub_src.has_language(ShaderLanguage::Wgsl));
    assert!(!sub_src.has_language(ShaderLanguage::GlslEs300));
    assert!(!sub_src.has_language(ShaderLanguage::Spirv));

    assert_eq!(SolidShader::STD140_SIZE_BYTES, 0);
    assert!(SolidShader::SKSL.is_some());
    assert!(SolidShader::MSL.is_some());
    assert!(SolidShader::SPIRV.is_some());
    assert!(SolidShader::WGSL.is_none());
    let _solid_view = SolidShader::view().into_view();

    let kw_view = KeywordUniformShader::view()
        .r#gen(7)
        .r#box(0.75)
        .into_view();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = kw_view.create(&mut tx);
    tx.set_children(NodeId::ROOT, &[node]);
    tx.commit_into(&mut ChangeSet::default());
    let row = store.try_row::<Shader>(node).expect("row");
    let u = store.resource::<ShaderUniforms>(row.uniforms()).expect("u");
    assert_eq!(u.get("gen"), Some(ShaderUniformValue::Int(7)));
    assert_eq!(u.get("box"), Some(ShaderUniformValue::Float(0.75)));
}

#[test]
fn include_shader_multifile_wesl_imports_features_and_default_root() {
    assert!(AuroraVividShader::SKSL.is_some());
    assert!(AuroraVividShader::GLSL_ES300.is_some());
    assert!(AuroraVividShader::WGSL.is_some());
    assert!(AuroraVividShader::MSL.is_some());
    assert!(AuroraVividShader::HLSL.is_some());
    assert!(AuroraVividShader::SPIRV.is_some());
    assert_eq!(AuroraVividShader::ENTRY_POINT, "fs_main");
    assert_eq!(AuroraVividShader::STD140_SIZE_BYTES, 64);

    assert_ne!(AuroraVividShader::WGSL, AuroraMutedShader::WGSL);
    assert_ne!(AuroraVividShader::SKSL, AuroraMutedShader::SKSL);

    let mut words = Vec::new();
    assert!(AuroraVividShader::source().write_words(&mut words));
    assert!(ShaderSource::validate(&words));

    assert_eq!(NestedCardShader::ENTRY_POINT, "card_main");
    assert!(NestedCardShader::SKSL.is_some());
    assert!(NestedCardShader::GLSL_ES300.is_some());
    assert!(NestedCardShader::WGSL.is_some());
    assert!(NestedCardShader::MSL.is_none());
    assert!(NestedCardShader::HLSL.is_none());
    assert!(NestedCardShader::SPIRV.is_none());

    let card_view = NestedCardShader::view().u_gain(0.8).into_view();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = card_view.create(&mut tx);
    tx.set_children(NodeId::ROOT, &[node]);
    tx.commit_into(&mut ChangeSet::default());
    let row = store.try_row::<Shader>(node).expect("card row");
    let u = store.resource::<ShaderUniforms>(row.uniforms()).expect("u");
    assert_eq!(u.get("uGain"), Some(ShaderUniformValue::Float(0.8)));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn live_skia_renders_macro_compiled_inline_and_multifile_wesl_shaders() {
    use std::sync::Arc;

    use nativeview_backend_skia::{
        CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, PluginCanvas, SkiaTableSystem,
    };
    use nativeview_shader_skia::{ShaderEffectCache, ShaderSkiaSystem};
    use nativeview_store::Rgba;
    use skia_safe::Color;

    let render_view = |sys: &ShaderSkiaSystem, view: ShaderView| -> PixelBuffer {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = view.create(&mut tx);
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut ChangeSet::default());

        let (w, h) = (32u32, 32u32);
        let mut surface = CpuSkiaSurface::new_with_scale(w, h, 1.0).expect("cpu surface");
        let canvas = surface.canvas();
        canvas.clear(Color::BLACK);
        let target = PluginCanvas::new(canvas, w as f32, h as f32, Rgba::WHITE);
        assert!(sys.paint(&store, node, &target), "shader paint must succeed");
        let mut buf = PixelBuffer::new(w, h);
        surface.copy_to_pixel_buffer(&mut buf).expect("readback");
        buf
    };

    // 1. Direct Skia RuntimeEffect validation on macro-compiled SkSL constants.
    for (name, sksl) in [
        ("PlasmaShader", PlasmaShader::SKSL.expect("plasma sksl")),
        ("AuroraVividShader", AuroraVividShader::SKSL.expect("vivid sksl")),
        ("AuroraMutedShader", AuroraMutedShader::SKSL.expect("muted sksl")),
        ("NestedCardShader", NestedCardShader::SKSL.expect("card sksl")),
    ] {
        skia_safe::RuntimeEffect::make_for_shader(sksl, None)
            .unwrap_or_else(|err| panic!("Skia rejected {name} SkSL:\n{sksl}\nError: {err}"));
    }

    let sys = ShaderSkiaSystem::with_cache(Arc::new(ShaderEffectCache::new(16, 512 * 1024)));

    // 2. Render inline `PlasmaShader` through typed uniform builder and check exact RGB at (16, 16).
    // At (16, 16) in 32x32: uv.x = 16.5 / 32.0 = 0.515625
    // r = 0.4 * 1.0 + 0.2 (mode == 3) = 0.6 -> 153
    // g = 0.515625 * 0.5 + 0.4 * 0.25 + (0.2+0.3+0.5)*0.1 = 0.2578125 + 0.1 + 0.1 = 0.4578125 -> 117
    // b = 1.0 * 0.4 * 1.0 + 4 * 0.05 = 0.6 -> 153
    let plasma_buf = render_view(
        &sys,
        PlasmaShader::view()
            .u_tint_color(ColorRgba::rgb(102, 0, 0))
            .u_speed(1.0)
            .u_center([0.4, 0.5])
            .u_weights([0.2, 0.3, 0.5])
            .u_mode(3)
            .u_steps(4)
            .time_s(1.0)
            .into_view(),
    );
    let (pr, pg, pb) = plasma_buf.get_rgb(16, 16).expect("plasma pixel");
    assert!(pr.abs_diff(153) <= 2, "unexpected plasma r={pr}");
    assert!(pg.abs_diff(117) <= 2, "unexpected plasma g={pg}");
    assert!(pb.abs_diff(153) <= 2, "unexpected plasma b={pb}");

    // 3. Render multi-file WESL `AuroraVividShader` vs `AuroraMutedShader` and verify `@if(vivid)`!
    // base color r = 102/255 = 0.4, uMode = 1 (+0.1), uSteps = 5 (+0.1), iTime = 2.0, uSpeed = 1.0 (boost = 0.4)
    // vivid: r = 0.4 + 0.25 + 0.1 = 0.75 -> 191
    // muted: r = 0.4 * 0.5 + 0.1  = 0.30 -> 77
    // both:  b = 0.1 + 0.4 = 0.50 -> 128
    let vivid_buf = render_view(
        &sys,
        AuroraVividShader::view()
            .u_color_a_color(ColorRgba::rgb(102, 0, 0))
            .u_center([0.5, 0.5])
            .u_weights([0.0, 0.0, 0.0])
            .u_speed(1.0)
            .u_mode(1)
            .u_steps(5)
            .time_s(2.0)
            .into_view(),
    );
    let muted_buf = render_view(
        &sys,
        AuroraMutedShader::view()
            .u_color_a_color(ColorRgba::rgb(102, 0, 0))
            .u_center([0.5, 0.5])
            .u_weights([0.0, 0.0, 0.0])
            .u_speed(1.0)
            .u_mode(1)
            .u_steps(5)
            .time_s(2.0)
            .into_view(),
    );
    let (vr, _vg, vb) = vivid_buf.get_rgb(16, 16).expect("vivid pixel");
    let (mr, _mg, mb) = muted_buf.get_rgb(16, 16).expect("muted pixel");
    assert!(vr.abs_diff(191) <= 2, "unexpected vivid r={vr}");
    assert!(mr.abs_diff(77) <= 2, "unexpected muted r={mr}");
    assert!(vb.abs_diff(128) <= 2, "unexpected vivid b={vb}");
    assert!(mb.abs_diff(128) <= 2, "unexpected muted b={mb}");
}

mod no_prelude_hygiene {
    #![no_implicit_prelude]

    ::nativeview_shader_macros::shader! {
        /// Hygiene test verifying generated code compiles cleanly without the Rust prelude.
        pub struct HygieneShader;
        source = r#"
            struct Uniforms {
                iResolution: vec2<f32>,
                uTint: vec4<f32>,
                uGain: f32,
            };
            @group(0) @binding(0) var<uniform> u: Uniforms;
            @fragment fn fs_main() -> @location(0) vec4<f32> {
                return vec4<f32>(u.uTint.rgb * u.uGain, 1.0);
            }
        "#;
        targets = [sksl, wgsl];
    }

    pub fn build_hygienic_view() -> ::nativeview_shader::ShaderView {
        HygieneShader::view()
            .u_tint([1.0, 0.5, 0.25, 1.0])
            .u_gain(0.5)
            .animate(true)
            .into_view()
    }
}

#[test]
fn no_implicit_prelude_hygiene_builds_valid_view() {
    let view = no_prelude_hygiene::build_hygienic_view();
    assert!(view.flags().animate());
    assert!(no_prelude_hygiene::HygieneShader::SKSL.is_some());
    assert!(no_prelude_hygiene::HygieneShader::WGSL.is_some());
}
