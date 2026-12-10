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
    use nativeview_shader::{
        ShaderLanguage, lower_preset, lower_preset_spirv, validate_shader_text,
        validate_spirv_words,
    };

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
                ShaderLanguage::Hlsl,
            ] {
                let src = lower_preset(preset, lang).expect("lowered");
                validate_shader_text(lang, src).expect("valid");
            }
            let spv = lower_preset_spirv(preset).expect("spirv");
            validate_spirv_words(spv).expect("valid spirv");
        }
        bytes
    });

    assert!(total > 0);
    assert_eq!(
        stats.allocs, 0,
        "WGSL packing + comment-aware validation must allocate 0 times: {stats:?}"
    );
}

#[test]
fn shader_source_six_target_view_and_validators_zero_alloc() {
    use nativeview_shader::{
        SHADER_SPIRV_MAGIC, ShaderLanguage, ShaderSource, validate_shader_text,
        validate_spirv_bytes, validate_spirv_words,
    };

    let spirv_words: [u32; 7] = [
        SHADER_SPIRV_MAGIC,
        0x0001_0300,
        0x0008_0001,
        0x0000_0007,
        0x0000_0000,
        0x0002_0011,
        0x0000_0001,
    ];
    let spirv_bytes: Vec<u8> = spirv_words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let src = ShaderSource::sksl("half4 main(float2 p) { return half4(1.0); }")
        .with_glsl_es300("#version 300 es\nvoid main() {}")
        .with_wgsl("@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }")
        .with_msl("[[stitchable]] half4 f(float2 p) { return half4(1.0h); }")
        .with_hlsl("float4 fs_main(float4 pos : SV_Position) : SV_Target { return float4(1.0, 0.0, 0.0, 1.0); }")
        .with_spirv(spirv_words.to_vec());

    let mut words = Vec::new();
    assert!(src.write_words(&mut words));

    let (checksum, stats) = measure_allocs(|| {
        let vw = ValidatedWords::<ShaderSource>::try_new(&words).expect("valid");
        let view = ShaderSource::view(vw);
        let sk = view.sksl().expect("sksl");
        let gl = view.glsl_es300().expect("glsl");
        let wg = view.wgsl().expect("wgsl");
        let ms = view.msl().expect("msl");
        let hl = view.hlsl().expect("hlsl");
        let spv = view.spirv_words().expect("spirv");
        assert!(view.has(ShaderLanguage::Hlsl));
        assert!(view.has(ShaderLanguage::Spirv));
        assert_eq!(view.for_language(ShaderLanguage::Hlsl), Some(hl));
        assert_eq!(view.for_language(ShaderLanguage::Spirv), None);
        validate_shader_text(ShaderLanguage::Hlsl, hl).expect("hlsl");
        validate_spirv_words(spv).expect("spirv words");
        validate_spirv_bytes(&spirv_bytes).expect("spirv bytes");
        view.content_hash()
            ^ (sk.len() + gl.len() + wg.len() + ms.len() + hl.len() + spv.len()) as u64
    });

    assert_ne!(checksum, 0);
    assert_eq!(
        stats.allocs, 0,
        "ShaderSourceView validation + 6-target accessors must allocate 0 times: {stats:?}"
    );
}
