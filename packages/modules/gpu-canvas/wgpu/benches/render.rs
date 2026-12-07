//! Criterion benchmark for `GpuCanvasRenderer::sync` (steady-state O(1) camera-pan vs geometry upload).

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_gpu_canvas::{
        Camera2D, CircleInstance, ColorRgba32, GpuScene2D, PrimitiveId, RoundedRectInstance,
    };
    use nativeview_gpu_canvas_wgpu::{GpuCanvasRenderer, RendererConfig};

    fn build_scene(n: u32) -> GpuScene2D {
        let mut scene = GpuScene2D::new(Camera2D::new([1280.0, 720.0]));
        for i in 0..n {
            let x = (i % 64) as f32 * 24.0;
            let y = (i / 64) as f32 * 24.0;
            scene.push_circle(CircleInstance::new(
                PrimitiveId(i + 1),
                [x, y],
                8.0,
                ColorRgba32::new(0.25, 0.63, 1.0, 1.0),
                ColorRgba32::TRANSPARENT,
                0.0,
            ));
            scene.push_rounded_rect(RoundedRectInstance::new(
                PrimitiveId(n + i + 1),
                [x + 12.0, y],
                [10.0, 10.0],
                2.0,
                ColorRgba32::new(0.94, 0.71, 0.24, 1.0),
                ColorRgba32::TRANSPARENT,
                0.0,
            ));
        }
        scene
    }

    pub fn bench_gpu_canvas_sync(c: &mut Criterion) {
        let instance = wgpu::Instance::default();
        let Ok(adapter) = futures_lite::future::block_on(instance.request_adapter(
            &wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            },
        )) else {
            return;
        };
        let Ok((device, queue)) = futures_lite::future::block_on(
            adapter.request_device(&wgpu::DeviceDescriptor::default()),
        ) else {
            return;
        };

        let mut renderer =
            GpuCanvasRenderer::new(&device, RendererConfig::new(wgpu::TextureFormat::Rgba8Unorm));
        let mut scene = build_scene(512);
        let _ = renderer.sync(&device, &queue, &scene);

        c.bench_function("gpu_canvas_wgpu/sync_camera_pan_1024", |b| {
            let mut step = 1.0_f32;
            b.iter(|| {
                step = -step;
                scene.pan_by_screen([step, 0.0]);
                black_box(renderer.sync(&device, &queue, &scene))
            });
        });
    }

    criterion_group!(benches, bench_gpu_canvas_sync);
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native::benches);
