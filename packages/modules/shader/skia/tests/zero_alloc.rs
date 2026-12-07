//! Zero-allocation guard (`CountingAlloc == 0`) for steady-state `ShaderEffectCache` hit
//! lookup and uniform byte packing on Skia.

use nativeview_abi::ColorRgba;
use nativeview_shader::{ShaderLanguage, ShaderPreset, ShaderUniforms, lower_preset};
use nativeview_shader_skia::{MAX_PACKED_UNIFORM_BYTES, ShaderEffectCache};
use nativeview_store::{FlatResource, ValidatedWords};
use nativeview_test_support::{CountingAlloc, measure_allocs};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[test]
fn skia_cache_hit_and_uniform_pack_zero_alloc() {
    let cache = ShaderEffectCache::new(16, 1024 * 1024);
    let sksl = lower_preset(ShaderPreset::MeshGradient, ShaderLanguage::Sksl).expect("sksl");
    // Warm up compile on miss.
    let _ = cache
        .get_or_compile(sksl, ShaderPreset::MeshGradient)
        .expect("compiled");

    let uniforms = ShaderUniforms::new()
        .with_color("uColorA", ColorRgba::rgb(28, 100, 242))
        .with_color("uColorB", ColorRgba::rgb(126, 58, 242))
        .with_color("uColorC", ColorRgba::rgb(14, 165, 233))
        .with_color("uColorD", ColorRgba::rgb(236, 72, 153))
        .with_float("uSpeed", 1.5);
    let mut words = Vec::new();
    assert!(uniforms.write_words(&mut words));
    let validated = ValidatedWords::<ShaderUniforms>::try_new(&words).expect("valid");
    let uview = ShaderUniforms::view(validated);
    let mut stack_buf = [0u8; MAX_PACKED_UNIFORM_BYTES];

    let (packed_len, stats) = measure_allocs(|| {
        let compiled = cache
            .get_or_compile(sksl, ShaderPreset::MeshGradient)
            .expect("cache hit");
        compiled
            .pack_uniforms(320.0, 180.0, 0.75, Some(uview), &mut stack_buf)
            .expect("packed")
    });

    assert!(packed_len > 0);
    assert_eq!(
        stats.allocs, 0,
        "steady-state Skia shader cache hit + uniform pack must allocate 0 times: {stats:?}"
    );
}
