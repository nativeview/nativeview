//! Zero-allocation guards (`CountingAlloc == 0`) for `ShaderUniformsView` iteration/lookup and
//! deterministic CPU reference shader evaluation.

use nativeview_abi::ColorRgba;
use nativeview_shader::{
    MAX_WGSL_PRESET_UNIFORM_BYTES, ShaderPreset, ShaderUniformValue, ShaderUniforms,
    UniformNameHash, eval_preset_rgba, pack_preset_wgsl_uniforms, render_preset_rgba_buffer,
};
use nativeview_store::{FlatResource, ValidatedWords};
use nativeview_test_support::{CountingAlloc, measure_allocs};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[test]
fn uniform_view_iteration_and_lookup_zero_alloc() {
    let uniforms = ShaderUniforms::new()
        .with_color("uColorA", ColorRgba::rgb(12, 80, 220))
        .with_color("uColorB", ColorRgba::rgb(140, 60, 240))
        .with_color("uColorC", ColorRgba::rgb(16, 185, 129))
        .with_color("uColorD", ColorRgba::rgb(236, 72, 153))
        .with_vec2("uCenter", [0.4, 0.6])
        .with_vec3("uNormal", [0.0, 0.0, 1.0])
        .with_vec4("uBounds", [0.0, 0.0, 100.0, 100.0])
        .with_float("uSpeed", 1.5)
        .with_int("uOctaves", 4);

    let mut words = Vec::new();
    assert!(uniforms.write_words(&mut words));
    let validated = ValidatedWords::<ShaderUniforms>::try_new(&words).expect("valid");
    let view = ShaderUniforms::view(validated);
    let speed_hash = UniformNameHash::of("uSpeed");

    let (count, stats) = measure_allocs(|| {
        let mut seen = 0usize;
        for entry in view.iter() {
            if !entry.name.is_empty() && entry.name_hash.0 != 0 {
                seen += 1;
            }
        }
        assert_eq!(view.get("uSpeed"), Some(ShaderUniformValue::Float(1.5)));
        assert_eq!(
            view.get_by_hash(speed_hash),
            Some(ShaderUniformValue::Float(1.5))
        );
        seen
    });

    assert_eq!(count, 9);
    assert_eq!(
        stats.allocs, 0,
        "ShaderUniformsView iteration/lookup must allocate 0 times: {stats:?}"
    );
}

#[test]
fn cpu_preset_evaluation_zero_alloc() {
    let uniforms = ShaderUniforms::new()
        .with_color("uColorA", ColorRgba::rgb(28, 100, 242))
        .with_color("uColorB", ColorRgba::rgb(126, 58, 242))
        .with_color("uPrimary", ColorRgba::rgb(34, 211, 238))
        .with_color("uSecondary", ColorRgba::rgb(168, 85, 247))
        .with_color("uTint", ColorRgba::rgb(200, 210, 230))
        .with_float("uSpeed", 1.2)
        .with_float("uIntensity", 0.9);

    let mut words = Vec::new();
    assert!(uniforms.write_words(&mut words));
    let validated = ValidatedWords::<ShaderUniforms>::try_new(&words).expect("valid");
    let view = ShaderUniforms::view(validated);
    let mut scratch = vec![0u8; 32 * 32 * 4];

    let (checksum, stats) = measure_allocs(|| {
        let mut acc = 0u64;
        for preset in ShaderPreset::BUILTINS {
            let px = eval_preset_rgba(preset, 0.37, 0.63, 0.5, Some(view));
            acc += u64::from(px[0]) + u64::from(px[1]) + u64::from(px[2]) + u64::from(px[3]);
            assert!(render_preset_rgba_buffer(
                preset,
                32,
                32,
                0.5,
                Some(view),
                &mut scratch
            ));
            acc += u64::from(scratch[0]) + u64::from(scratch[scratch.len() - 1]);
        }
        acc
    });

    assert!(checksum > 0);
    assert_eq!(
        stats.allocs, 0,
        "CPU shader preset evaluation must allocate 0 times: {stats:?}"
    );
}

#[test]
fn wgsl_uniform_pack_and_comment_aware_validation_zero_alloc() {
    use nativeview_shader::{ShaderLanguage, lower_preset, validate_shader_text};

    let uniforms = ShaderUniforms::new()
        .with_color("uColorA", ColorRgba::rgb(28, 100, 242))
        .with_color("uPrimary", ColorRgba::rgb(34, 211, 238))
        .with_float("uSpeed", 1.2)
        .with_float("uIntensity", 0.9);
    let mut words = Vec::new();
    assert!(uniforms.write_words(&mut words));
    let validated = ValidatedWords::<ShaderUniforms>::try_new(&words).expect("valid");
    let view = ShaderUniforms::view(validated);
    let mut buf = [0u8; MAX_WGSL_PRESET_UNIFORM_BYTES];

    let (total, stats) = measure_allocs(|| {
        let mut bytes = 0usize;
        for preset in ShaderPreset::BUILTINS {
            bytes += pack_preset_wgsl_uniforms(preset, 320.0, 200.0, 0.75, Some(view), &mut buf)
                .expect("packed");
            for lang in [
                ShaderLanguage::Sksl,
                ShaderLanguage::GlslEs300,
                ShaderLanguage::Wgsl,
                ShaderLanguage::Msl,
            ] {
                let src = lower_preset(preset, lang).expect("lowered");
                validate_shader_text(lang, src).expect("valid");
            }
        }
        bytes
    });

    assert!(total > 0);
    assert_eq!(
        stats.allocs, 0,
        "WGSL packing + comment-aware validation must allocate 0 times: {stats:?}"
    );
}
