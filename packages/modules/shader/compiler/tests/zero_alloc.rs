//! Zero-allocation guard (`CountingAlloc == 0`) for `ShaderReflection::pack_std140`.

use nativeview_abi::ColorRgba;
use nativeview_shader::ShaderUniforms;
use nativeview_shader_compiler::{CompileOptions, TargetMask, compile_wgsl};
use nativeview_store::{FlatResource, ValidatedWords};
use nativeview_test_support::{CountingAlloc, measure_allocs};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[test]
fn pack_std140_zero_alloc() {
    let wgsl = r#"
struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    iScale: f32,
    uTint: vec4<f32>,
    uCenter: vec2<f32>,
    uGain: f32,
    uMode: i32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
    return vec4<f32>(u.uTint.rgb * u.uGain + vec3<f32>(uv - u.uCenter, f32(u.uMode) * 0.01 + u.iTime * 0.0 + u.iScale * 0.0), 1.0);
}
"#;
    let compiled = compile_wgsl(wgsl, &CompileOptions::new().with_targets(TargetMask::WGSL))
        .expect("compile");

    let uniforms = ShaderUniforms::new()
        .with_color("uTint", ColorRgba::rgb(200, 120, 60))
        .with_vec2("uCenter", [0.4, 0.6])
        .with_float("uGain", 0.75)
        .with_int("uMode", 2);
    let mut words = Vec::new();
    assert!(uniforms.write_words(&mut words));
    let validated = ValidatedWords::<ShaderUniforms>::try_new(&words).expect("valid");
    let uview = ShaderUniforms::view(validated);

    let mut scratch = [0u8; 64];
    let (written, stats) = measure_allocs(|| {
        let mut total = 0usize;
        for i in 0..64 {
            total += compiled
                .reflection
                .pack_std140(320.0, 240.0, i as f32 * 0.016, 2.0, Some(uview), &mut scratch);
        }
        total
    });

    assert_eq!(written, 64 * 48);
    assert_eq!(
        stats.allocs, 0,
        "ShaderReflection::pack_std140 must allocate 0 times: {stats:?}"
    );
}
