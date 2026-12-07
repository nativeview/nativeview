use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use nativeview_abi::ColorRgba;
use nativeview_shader::{
    ShaderPreset, ShaderUniforms, UniformNameHash, eval_preset_rgba, render_preset_rgba_buffer,
};
use nativeview_store::{FlatResource, ValidatedWords};

fn bench_shader_core(c: &mut Criterion) {
    let uniforms = ShaderUniforms::new()
        .with_color("uColorA", ColorRgba::rgb(37, 99, 235))
        .with_color("uColorB", ColorRgba::rgb(124, 58, 237))
        .with_color("uColorC", ColorRgba::rgb(14, 165, 233))
        .with_color("uColorD", ColorRgba::rgb(236, 72, 153))
        .with_float("uSpeed", 1.25);

    let mut words = Vec::new();
    let _ = uniforms.write_words(&mut words);
    let validated = ValidatedWords::<ShaderUniforms>::try_new(&words).expect("valid");
    let view = ShaderUniforms::view(validated);
    let speed_hash = UniformNameHash::of("uSpeed");

    c.bench_function("shader_uniforms_view_iter_5", |b| {
        b.iter(|| {
            let mut sum = 0u64;
            for entry in black_box(view).iter() {
                sum = sum.wrapping_add(entry.name_hash.0);
            }
            black_box(sum)
        });
    });

    c.bench_function("shader_uniforms_view_lookup_by_hash", |b| {
        b.iter(|| black_box(black_box(view).get_by_hash(black_box(speed_hash))));
    });

    c.bench_function("shader_cpu_eval_mesh_gradient_pixel", |b| {
        b.iter(|| {
            black_box(eval_preset_rgba(
                ShaderPreset::MeshGradient,
                black_box(0.42),
                black_box(0.58),
                black_box(0.75),
                Some(black_box(view)),
            ))
        });
    });

    let mut rgba = vec![0u8; 64 * 64 * 4];
    c.bench_function("shader_cpu_render_64x64_mesh_gradient", |b| {
        b.iter(|| {
            render_preset_rgba_buffer(
                ShaderPreset::MeshGradient,
                64,
                64,
                black_box(0.75),
                Some(black_box(view)),
                &mut rgba,
            );
            black_box(rgba[0])
        });
    });
}

criterion_group!(benches, bench_shader_core);
criterion_main!(benches);
