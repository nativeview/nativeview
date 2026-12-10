#![cfg(not(target_arch = "wasm32"))]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{
    CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, PluginCanvas, SkiaTableSystem,
};
use nativeview_shader::{
    MAX_WGSL_PRESET_UNIFORM_BYTES, Shader, ShaderLanguage, ShaderPreset, ShaderUniforms,
    ShaderView, eval_preset_rgba, lower_preset, lower_preset_spirv, pack_preset_wgsl_uniforms,
    preset_wgsl_uniform_size, validate_shader_text, validate_spirv_words,
};
use nativeview_shader_compiler::{compile_builtin_presets, generate_builtin_presets_rs};
use nativeview_shader_skia::{ShaderEffectCache, ShaderSkiaSystem};
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, Rgba, ValidatedWords};
use skia_safe::Color;

const REGEN_CMD: &str = "cargo run -p nativeview-shader-compiler --example gen_presets -- --write";

fn shader_crate_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("nativeview-shader-compiler must live inside packages/modules/shader")
        .to_path_buf()
}

fn paint_shader_node(
    system: &ShaderSkiaSystem,
    store: &NodeStore,
    node: NodeId,
    w: u32,
    h: u32,
) -> (bool, PixelBuffer) {
    let mut surface = CpuSkiaSurface::new_with_scale(w, h, 1.0).expect("cpu surface");
    let canvas = surface.canvas();
    canvas.clear(Color::BLACK);
    let target = PluginCanvas::new(canvas, w as f32, h as f32, Rgba::WHITE);
    let painted = system.paint(store, node, &target);
    let mut buf = PixelBuffer::new(w, h);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    (painted, buf)
}

#[test]
fn wesl_builtin_presets_match_compiled_tables_byte_for_byte_all_six_targets() {
    let crate_dir = shader_crate_dir();
    let shaders_dir = crate_dir.join("shaders");
    let canon_common =
        std::fs::canonicalize(shaders_dir.join("common.wesl")).expect("common.wesl must exist");

    let compiled_all = compile_builtin_presets(&shaders_dir)
        .expect("all 5 built-in WESL presets must compile to all 6 targets");
    assert_eq!(compiled_all.len(), ShaderPreset::BUILTINS.len());

    let text_targets = [
        ShaderLanguage::Sksl,
        ShaderLanguage::GlslEs300,
        ShaderLanguage::Wgsl,
        ShaderLanguage::Msl,
        ShaderLanguage::Hlsl,
    ];

    for (preset, with_deps) in &compiled_all {
        assert!(
            with_deps.dependencies.contains(&canon_common),
            "preset {preset:?} must import shared package::common (deps: {:?})",
            with_deps.dependencies
        );
        assert_eq!(
            with_deps.dependencies.len(),
            2,
            "preset {preset:?} expected exactly 2 WESL files (entry + common.wesl), got {:?}",
            with_deps.dependencies
        );

        for lang in text_targets {
            let expected = with_deps
                .compiled
                .source
                .for_language(lang)
                .unwrap_or_else(|| panic!("compiler missing {lang:?} for {preset:?}"));
            let actual = lower_preset(*preset, lang)
                .unwrap_or_else(|| panic!("lower_preset returned None for ({preset:?}, {lang:?})"));
            assert_eq!(
                actual, expected,
                "compiled preset drift for ({preset:?}, {lang:?})!\nRegenerate with: {REGEN_CMD}"
            );
            validate_shader_text(lang, actual)
                .unwrap_or_else(|e| panic!("invalid ({preset:?}, {lang:?}): {e}"));
        }

        let expected_spv = with_deps
            .compiled
            .source
            .spirv_words()
            .unwrap_or_else(|| panic!("compiler missing SPIR-V for {preset:?}"));
        let actual_spv = lower_preset_spirv(*preset)
            .unwrap_or_else(|| panic!("lower_preset_spirv returned None for {preset:?}"));
        assert_eq!(
            actual_spv, expected_spv,
            "compiled SPIR-V drift for {preset:?}!\nRegenerate with: {REGEN_CMD}"
        );
        validate_spirv_words(actual_spv)
            .unwrap_or_else(|e| panic!("invalid SPIR-V for {preset:?}: {e}"));

        // No synthetic padding field may leak into flattened SkSL or GLSL ES 3.00 uniforms.
        let sksl = lower_preset(*preset, ShaderLanguage::Sksl).expect("sksl");
        let glsl = lower_preset(*preset, ShaderLanguage::GlslEs300).expect("glsl");
        assert!(
            !sksl.contains("_pad"),
            "preset {preset:?} leaked padding uniform into SkSL:\n{sksl}"
        );
        assert!(
            !glsl.contains("_pad"),
            "preset {preset:?} leaked padding uniform into GLSL:\n{glsl}"
        );
    }

    // Lock every generated Rust, Swift, and Java file on disk byte-for-byte against the live generator.
    let generated = generate_builtin_presets_rs(&shaders_dir).expect("generate_builtin_presets_rs");
    assert_eq!(generated.file_entries().len(), 8);
    assert!(
        generated.check_shader_crate(&crate_dir).is_empty(),
        "generated preset files drifted from packages/modules/shader/shaders/*.wesl: {:?}\nRegenerate with: {REGEN_CMD}",
        generated.check_shader_crate(&crate_dir)
    );
    for (rel, expected_file) in generated.file_entries() {
        let full = crate_dir.join(rel);
        let actual_file = std::fs::read_to_string(&full).unwrap_or_else(|err| {
            panic!(
                "missing generated preset file `{}`: {err}\nRegenerate with: {REGEN_CMD}",
                full.display()
            )
        });
        assert_eq!(
            actual_file, expected_file,
            "generated preset file `{rel}` drifted from packages/modules/shader/shaders/*.wesl!\nRegenerate with: {REGEN_CMD}"
        );
    }
}

#[test]
fn wesl_preset_reflection_matches_pack_preset_wgsl_uniforms_byte_for_byte() {
    let shaders_dir = shader_crate_dir().join("shaders");
    let compiled_all = compile_builtin_presets(&shaders_dir).expect("compile_builtin_presets");

    let custom_uniforms = ShaderUniforms::new()
        .with_color("uColorA", ColorRgba::rgba(17, 64, 211, 255))
        .with_color("uColorB", ColorRgba::rgba(131, 49, 232, 255))
        .with_color("uColorC", ColorRgba::rgba(14, 165, 233, 255))
        .with_color("uColorD", ColorRgba::rgba(236, 72, 153, 255))
        .with_color("uPrimary", ColorRgba::rgba(34, 211, 238, 255))
        .with_color("uSecondary", ColorRgba::rgba(168, 85, 247, 255))
        .with_color("uBackground", ColorRgba::rgba(9, 13, 28, 255))
        .with_color("uTint", ColorRgba::rgba(205, 218, 234, 255))
        .with_vec2("uCenter", [0.35, 0.72])
        .with_float("uSpeed", 1.85)
        .with_float("uIntensity", 1.15)
        .with_float("uFrequency", 22.5)
        .with_float("uAmplitude", 0.42)
        .with_float("uAmount", 0.37)
        .with_float("uScale", 48.0)
        .with_float("uDispersion", 0.33);

    let mut custom_words = Vec::new();
    assert!(custom_uniforms.write_words(&mut custom_words));
    let custom_vw = ValidatedWords::<ShaderUniforms>::try_new(&custom_words).expect("valid");
    let custom_view = ShaderUniforms::view(custom_vw);

    for (preset, with_deps) in &compiled_all {
        let refl = &with_deps.compiled.reflection;
        let expected_size = preset_wgsl_uniform_size(*preset).expect("wgsl size");
        assert_eq!(
            refl.std140_size_bytes as usize, expected_size,
            "preset {preset:?} reflected std140 size {} != preset_wgsl_uniform_size {expected_size}",
            refl.std140_size_bytes
        );
        assert!(refl.uses_resolution, "{preset:?} must reflect iResolution");
        assert!(refl.uses_time, "{preset:?} must reflect iTime");
        assert!(
            refl.fields.iter().all(|f| !f.name.starts_with("_pad")),
            "preset {preset:?} must not declare synthetic _pad fields in WGSL: {:?}",
            refl.fields
        );

        // 1. Custom uniforms byte-for-byte parity (including NaN sanitization case).
        for (w, h, t) in [(320.0_f32, 240.0_f32, 1.35_f32), (f32::NAN, 100.0, f32::INFINITY)] {
            let mut buf_refl = [0xCCu8; MAX_WGSL_PRESET_UNIFORM_BYTES];
            let mut buf_hand = [0xDDu8; MAX_WGSL_PRESET_UNIFORM_BYTES];
            let n_refl = refl.pack_std140(w, h, t, 1.0, Some(custom_view), &mut buf_refl);
            let n_hand = pack_preset_wgsl_uniforms(*preset, w, h, t, Some(custom_view), &mut buf_hand)
                .expect("pack_preset_wgsl_uniforms");
            assert_eq!(n_refl, expected_size);
            assert_eq!(n_hand, expected_size);
            assert_eq!(
                &buf_refl[..expected_size],
                &buf_hand[..expected_size],
                "std140 packing mismatch for {preset:?} (w={w}, h={h}, t={t})"
            );
        }

        // 2. Default uniform values byte-for-byte parity against `preset.default_uniforms()`.
        let mut defaults = ShaderUniforms::new();
        for def in preset.default_uniforms() {
            assert!(defaults.set(def.name, def.value));
        }
        let mut def_words = Vec::new();
        assert!(defaults.write_words(&mut def_words));
        let def_vw = ValidatedWords::<ShaderUniforms>::try_new(&def_words).expect("valid defaults");
        let def_view = ShaderUniforms::view(def_vw);

        let mut buf_refl = [0xAAu8; MAX_WGSL_PRESET_UNIFORM_BYTES];
        let mut buf_hand = [0x55u8; MAX_WGSL_PRESET_UNIFORM_BYTES];
        let n_refl = refl.pack_std140(64.0, 48.0, 0.75, 1.0, Some(def_view), &mut buf_refl);
        let n_hand = pack_preset_wgsl_uniforms(*preset, 64.0, 48.0, 0.75, None, &mut buf_hand)
            .expect("pack defaults");
        assert_eq!(n_refl, expected_size);
        assert_eq!(n_hand, expected_size);
        assert_eq!(
            &buf_refl[..expected_size],
            &buf_hand[..expected_size],
            "default uniform std140 packing mismatch for {preset:?}"
        );
    }
}

#[test]
fn live_skia_wesl_presets_match_cpu_reference_pixels_default_and_custom() {
    let sys = ShaderSkiaSystem::with_cache(Arc::new(ShaderEffectCache::new(16, 1024 * 1024)));
    let custom_uniforms = ShaderUniforms::new()
        .with_color("uColorA", ColorRgba::rgb(220, 45, 80))
        .with_color("uColorB", ColorRgba::rgb(30, 190, 140))
        .with_color("uColorC", ColorRgba::rgb(14, 165, 233))
        .with_color("uColorD", ColorRgba::rgb(236, 72, 153))
        .with_color("uPrimary", ColorRgba::rgb(250, 120, 40))
        .with_color("uSecondary", ColorRgba::rgb(168, 85, 247))
        .with_color("uBackground", ColorRgba::rgb(12, 18, 36))
        .with_color("uTint", ColorRgba::rgb(180, 210, 255))
        .with_vec2("uCenter", [0.42, 0.58])
        .with_float("uSpeed", 1.4)
        .with_float("uIntensity", 0.9)
        .with_float("uFrequency", 14.0)
        .with_float("uAmplitude", 0.65)
        .with_float("uAmount", 0.32)
        .with_float("uDispersion", 0.3)
        .with_float("uScale", 32.0);

    let (w, h) = (64u32, 48u32);
    let time_s = 1.35f32;

    for preset in ShaderPreset::BUILTINS {
        let sksl = lower_preset(preset, ShaderLanguage::Sksl).expect("sksl");
        skia_safe::RuntimeEffect::make_for_shader(sksl, None)
            .unwrap_or_else(|e| panic!("Skia rejected WESL-compiled {preset:?} SkSL:\n{sksl}\nError: {e}"));

        for (label, maybe_uniforms) in [("defaults", None), ("custom", Some(custom_uniforms.clone()))] {
            let mut store = NodeStore::new();
            let mut tx = store.tx();
            let mut view = ShaderView::preset(preset).time_s(time_s);
            if let Some(u) = maybe_uniforms {
                view = view.uniforms(u);
            }
            let node = view.create(&mut tx);
            tx.set_children(NodeId::ROOT, &[node]);
            tx.commit_into(&mut ChangeSet::default());

            let (painted, buf) = paint_shader_node(&sys, &store, node, w, h);
            assert!(painted, "preset {preset:?} ({label}) failed to paint on live Skia");

            let row = store.try_row::<Shader>(node).expect("row");
            let uview = store.resource::<ShaderUniforms>(row.uniforms());

            let mut max_diff = 0u8;
            let mut distinct = BTreeSet::new();
            for py in (2..h).step_by(5) {
                for px in (2..w).step_by(5) {
                    let u = (px as f32 + 0.5) / (w as f32);
                    let v = (py as f32 + 0.5) / (h as f32);
                    let exp = eval_preset_rgba(preset, u, v, time_s, uview);
                    let got = buf.get_rgb(px, py).expect("pixel in bounds");
                    distinct.insert(got);
                    max_diff = max_diff
                        .max(got.0.abs_diff(exp[0]))
                        .max(got.1.abs_diff(exp[1]))
                        .max(got.2.abs_diff(exp[2]));
                }
            }
            assert!(
                distinct.len() >= 4,
                "preset {preset:?} ({label}) produced too few distinct colors: {distinct:?}"
            );
            assert!(
                max_diff <= 3,
                "preset {preset:?} ({label}) Skia vs CPU max RGB delta {max_diff} > 3"
            );
        }
    }
}
