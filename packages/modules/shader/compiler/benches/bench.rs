#[cfg(not(target_arch = "wasm32"))]
use std::hint::black_box;

#[cfg(not(target_arch = "wasm32"))]
use criterion::{Criterion, criterion_group, criterion_main};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_abi::ColorRgba;
#[cfg(not(target_arch = "wasm32"))]
use nativeview_shader::{ShaderLanguage, ShaderPreset, ShaderUniforms, lower_preset};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_shader_compiler::{CompileOptions, compile_wgsl};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_store::{FlatResource, ValidatedWords};

#[cfg(not(target_arch = "wasm32"))]
fn bench_shader_compiler(c: &mut Criterion) {
    let wgsl = lower_preset(ShaderPreset::MeshGradient, ShaderLanguage::Wgsl)
        .expect("mesh gradient wgsl");
    let opts = CompileOptions::default();

    c.bench_function("shader_compiler/compile_wgsl_all_6_targets", |b| {
        b.iter(|| {
            let compiled = compile_wgsl(black_box(wgsl), black_box(&opts)).expect("compile");
            black_box(compiled.reflection.std140_size_bytes)
        });
    });

    let compiled = compile_wgsl(wgsl, &opts).expect("compile");
    let uniforms = ShaderUniforms::new()
        .with_color("uColorA", ColorRgba::rgb(28, 100, 242))
        .with_color("uColorB", ColorRgba::rgb(126, 58, 242))
        .with_color("uColorC", ColorRgba::rgb(14, 165, 233))
        .with_color("uColorD", ColorRgba::rgb(236, 72, 153))
        .with_float("uSpeed", 1.25);
    let mut words = Vec::new();
    assert!(uniforms.write_words(&mut words));
    let validated = ValidatedWords::<ShaderUniforms>::try_new(&words).expect("valid");
    let view = ShaderUniforms::view(validated);
    let mut scratch = [0u8; 128];

    c.bench_function("shader_compiler/pack_std140", |b| {
        b.iter(|| {
            black_box(compiled.reflection.pack_std140(
                black_box(320.0),
                black_box(240.0),
                black_box(1.5),
                black_box(2.0),
                black_box(Some(view)),
                black_box(&mut scratch),
            ))
        });
    });
}

#[cfg(not(target_arch = "wasm32"))]
criterion_group!(benches, bench_shader_compiler);
#[cfg(not(target_arch = "wasm32"))]
criterion_main!(benches);

#[cfg(target_arch = "wasm32")]
fn main() {}
