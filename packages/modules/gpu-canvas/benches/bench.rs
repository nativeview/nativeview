use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use nativeview_gpu_canvas::{
    Camera2D, CircleInstance, ColorRgba32, EdgeInstance, GpuScene2D, PrimitiveId,
    RoundedRectInstance,
};

fn build_scene(count: usize) -> GpuScene2D {
    let mut scene = GpuScene2D::new(Camera2D::new([1280.0, 720.0]));
    let fill = ColorRgba32::new(0.2, 0.5, 0.9, 1.0);
    let border = ColorRgba32::new(0.9, 0.9, 1.0, 1.0);
    let cols = 100usize;
    for i in 0..count {
        let x = (i % cols) as f32 * 40.0;
        let y = (i / cols) as f32 * 40.0;
        let id = PrimitiveId(i as u32 + 1);
        scene.push_circle(CircleInstance::new(id, [x, y], 12.0, fill, border, 1.5));
        if i % 4 == 0 {
            scene.push_rounded_rect(RoundedRectInstance::new(
                id,
                [x + 18.0, y],
                [24.0, 16.0],
                4.0,
                fill,
                border,
                1.0,
            ));
        }
        if i > 0 {
            let px = ((i - 1) % cols) as f32 * 40.0;
            let py = ((i - 1) / cols) as f32 * 40.0;
            scene.push_edge(EdgeInstance::line(id, [px, py], [x, y], 1.5, border));
        }
    }
    scene.ensure_spatial_index();
    scene
}

fn bench_gpu_canvas(c: &mut Criterion) {
    let mut scene = build_scene(2_000);
    let cam = Camera2D::new([1280.0, 720.0]);

    c.bench_function("gpu_canvas_build_spatial_2k", |b| {
        b.iter(|| build_scene(black_box(2_000)));
    });

    c.bench_function("gpu_canvas_pick_world_2k", |b| {
        b.iter(|| scene.pick_world(black_box([640.0, 360.0]), black_box(8.0)));
    });

    c.bench_function("gpu_canvas_camera_uniform", |b| {
        b.iter(|| black_box(cam).to_uniform());
    });
}

criterion_group!(benches, bench_gpu_canvas);
criterion_main!(benches);
