//! Live `wgpu` Metal/GPU offscreen pixel verification and 10,000-box UI benchmark for
//! [`nativeview_gpu_canvas_wgpu::UiSdfRenderer`] + [`nativeview_compositor::SdfBatchSink`].

#![cfg(not(target_arch = "wasm32"))]

use std::time::Instant;

use nativeview_compositor::{
    CompositorScene, SDF_KIND_RECT, SDF_KIND_SHADOW, SceneSyncEnv, SdfBatchSink, SdfQuadInstance,
    SyncCommitParams, UNCLIPPED_RECT, replay_scene_into, replay_scene_into_clipped,
};
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{FlexDirection, FlexWrap, Layout, Visual};
use nativeview_gpu_canvas_wgpu::{RendererConfig, UiSdfRenderer, UiSdfStats, UiViewportUniform};

struct UiGpuHarness {
    adapter_name: String,
    backend: wgpu::Backend,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: UiSdfRenderer,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    readback: wgpu::Buffer,
    width: u32,
    height: u32,
    bytes_per_row: u32,
}

impl UiGpuHarness {
    fn new(width: u32, height: u32, label: &str) -> Option<Self> {
        let instance = wgpu::Instance::default();
        let adapter = futures_lite::future::block_on(instance.request_adapter(
            &wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            },
        ))
        .ok()?;
        let info = adapter.get_info();
        let (device, queue) = futures_lite::future::block_on(
            adapter.request_device(&wgpu::DeviceDescriptor::default()),
        )
        .expect("request wgpu device");

        let format = wgpu::TextureFormat::Rgba8Unorm;
        let renderer = UiSdfRenderer::new(&device, RendererConfig::new(format));
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bytes_per_row = (width * 4).div_ceil(256) * 256;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ui_sdf_readback"),
            size: u64::from(bytes_per_row * height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Some(Self {
            adapter_name: info.name,
            backend: info.backend,
            device,
            queue,
            renderer,
            texture,
            view,
            readback,
            width,
            height,
            bytes_per_row,
        })
    }

    fn render_and_readback(
        &mut self,
        clear: wgpu::Color,
        instances: &[SdfQuadInstance],
    ) -> (Vec<u8>, UiSdfStats) {
        let vp = UiViewportUniform::new(self.width as f32, self.height as f32, 1.0);
        let _sync_stats = self.renderer.sync(&self.device, &self.queue, vp, instances);

        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let render_stats;
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ui_sdf_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            render_stats = self.renderer.render(&mut pass);
        }
        enc.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.bytes_per_row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(enc.finish()));
        let slice = self.readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .expect("map_async channel")
            .expect("map_async readback ok");
        let data = slice.get_mapped_range().expect("mapped readback").to_vec();
        self.readback.unmap();
        (data, render_stats)
    }

    fn render_gpu_only(&mut self, instances: &[SdfQuadInstance]) -> UiSdfStats {
        let vp = UiViewportUniform::new(self.width as f32, self.height as f32, 1.0);
        let _ = self.renderer.sync(&self.device, &self.queue, vp, instances);
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let render_stats;
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ui_sdf_bench_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            render_stats = self.renderer.render(&mut pass);
        }
        self.queue.submit(Some(enc.finish()));
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        render_stats
    }

    fn pixel(&self, buf: &[u8], x: u32, y: u32) -> [u8; 4] {
        let idx = (y * self.bytes_per_row + x * 4) as usize;
        [buf[idx], buf[idx + 1], buf[idx + 2], buf[idx + 3]]
    }
}

#[test]
fn ui_sdf_pixel_verification_card_pill_clip_overlay_and_shadow() {
    let Some(mut h) = UiGpuHarness::new(256, 256, "ui_sdf_pixels") else {
        return;
    };

    let instances = [
        // 1. Drop shadow behind the rounded card at (20, 20, 80, 60) with blur=12
        SdfQuadInstance {
            bounds: [20.0, 28.0, 80.0, 60.0],
            clip_rect: UNCLIPPED_RECT,
            radii: [12.0; 4],
            fill_rgba: [0.0, 0.0, 0.0, 0.8],
            border_rgba: [0.0; 4],
            params: [0.0, 12.0, SDF_KIND_SHADOW, 0.0],
        },
        // 2. Solid red rounded card at (20, 20, 80, 60) with radius 12
        SdfQuadInstance {
            bounds: [20.0, 20.0, 80.0, 60.0],
            clip_rect: UNCLIPPED_RECT,
            radii: [12.0; 4],
            fill_rgba: [1.0, 0.0, 0.0, 1.0],
            border_rgba: [0.0; 4],
            params: [0.0, 0.0, SDF_KIND_RECT, 0.0],
        },
        // 3. Bordered pill at (130, 20, 100, 40) with blue fill + 4px green inner border
        SdfQuadInstance {
            bounds: [130.0, 20.0, 100.0, 40.0],
            clip_rect: UNCLIPPED_RECT,
            radii: [20.0; 4],
            fill_rgba: [0.0, 0.0, 1.0, 1.0],
            border_rgba: [0.0, 1.0, 0.0, 1.0],
            params: [4.0, 0.0, SDF_KIND_RECT, 0.0],
        },
        // 4. Clipped child: bounds [20..220, 130..170], clipped to [20..100, 130..170]
        SdfQuadInstance {
            bounds: [20.0, 130.0, 200.0, 40.0],
            clip_rect: [20.0, 130.0, 100.0, 170.0],
            radii: [0.0; 4],
            fill_rgba: [0.0, 1.0, 1.0, 1.0],
            border_rgba: [0.0; 4],
            params: [0.0, 0.0, SDF_KIND_RECT, 0.0],
        },
        // 5. Translucent yellow 50% overlay over the right half of the red card [60..100, 20..80]
        SdfQuadInstance {
            bounds: [60.0, 20.0, 40.0, 60.0],
            clip_rect: UNCLIPPED_RECT,
            radii: [0.0; 4],
            fill_rgba: [1.0, 1.0, 0.0, 0.5],
            border_rgba: [0.0; 4],
            params: [0.0, 0.0, SDF_KIND_RECT, 0.0],
        },
    ];

    // Clear to opaque white so shadow falloff darkens the background cleanly.
    let (pixels, stats) = h.render_and_readback(wgpu::Color::WHITE, &instances);
    assert_eq!(stats.draw_calls, 1, "all 5 heterogeneous UI quads must batch into 1 draw call");
    assert_eq!(stats.instance_count, 5);

    // Inside red rounded card (left half, no overlay): solid red
    let p_card = h.pixel(&pixels, 40, 50);
    assert!(
        p_card[0] > 245 && p_card[1] < 10 && p_card[2] < 10 && p_card[3] > 245,
        "card interior expected red, got {p_card:?}"
    );

    // Outside the rounded corner of the card at (21, 21): white (or slight shadow, not solid red)
    let p_corner = h.pixel(&pixels, 21, 21);
    assert!(
        p_corner[1] > 180 && p_corner[2] > 180,
        "rounded corner outside arc should not be solid red, got {p_corner:?}"
    );

    // Shadow falloff below card at (60, 92): darkened gray over white background
    let p_shadow = h.pixel(&pixels, 60, 92);
    assert!(
        p_shadow[0] < 230 && p_shadow[0] > 80 && p_shadow[1] == p_shadow[0],
        "expected smooth shadow falloff below card, got {p_shadow:?}"
    );

    // Translucent 50% yellow over solid red at (80, 50): R~255, G~128, B~0
    let p_overlay = h.pixel(&pixels, 80, 50);
    assert!(
        p_overlay[0] > 245 && (115..=140).contains(&p_overlay[1]) && p_overlay[2] < 10,
        "50% yellow over red expected ~(255,128,0,255), got {p_overlay:?}"
    );

    // Bordered pill interior at (180, 40): solid blue
    let p_pill_fill = h.pixel(&pixels, 180, 40);
    assert!(
        p_pill_fill[2] > 245 && p_pill_fill[0] < 10 && p_pill_fill[1] < 10,
        "pill interior expected blue, got {p_pill_fill:?}"
    );

    // Bordered pill top border at (180, 22): solid green (4px border covers y=20..24)
    let p_pill_border = h.pixel(&pixels, 180, 22);
    assert!(
        p_pill_border[1] > 245 && p_pill_border[0] < 10 && p_pill_border[2] < 10,
        "pill border expected green, got {p_pill_border:?}"
    );

    // Clipped child inside clip_rect at (60, 150): cyan
    let p_clip_in = h.pixel(&pixels, 60, 150);
    assert!(
        p_clip_in[0] < 10 && p_clip_in[1] > 245 && p_clip_in[2] > 245,
        "clipped child inside clip_rect expected cyan, got {p_clip_in:?}"
    );

    // Clipped child outside clip_rect at (150, 150): clipped to white background!
    let p_clip_out = h.pixel(&pixels, 150, 150);
    assert!(
        p_clip_out[0] > 245 && p_clip_out[1] > 245 && p_clip_out[2] > 245,
        "clipped child outside clip_rect must be white background, got {p_clip_out:?}"
    );
}

#[test]
fn ui_sdf_10k_box_live_metal_gpu_benchmark() {
    let Some(mut h) = UiGpuHarness::new(1000, 1000, "ui_sdf_10k_bench") else {
        return;
    };

    let viewport = Viewport {
        width: 1000.0,
        height: 1000.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(1000.0))
            .height(Length::points(1000.0))
            .flex_direction(FlexDirection::Row)
            .flex_wrap(FlexWrap::Wrap);
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));

        let mut children = Vec::with_capacity(10_000);
        for i in 0..10_000u32 {
            let child = tx.create();
            tx.edit::<Layout>(child)
                .width(Length::points(10.0))
                .height(Length::points(10.0));
            let r = ((i * 37) & 0xFF) as u8;
            let g = ((i * 73) & 0xFF) as u8;
            let b = ((i * 109) & 0xFF) as u8;
            tx.edit::<Visual>(child)
                .background(Rgba::rgb(r, g, b))
                .border_radius(2.0);
            children.push(child);
        }
        tx.set_children(NodeId::ROOT, &children);
        tx.commit_into(&mut changes);
    }

    let mut layout = LaidOutScene::new(TaffyStoreLayout::new());
    layout.set_viewport(viewport);
    layout.commit_frame(&store, &changes);

    let mut scene = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout, None);
    scene.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport,
            viewport_dirty: true,
            layout_ran: true,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );

    let mut sink = SdfBatchSink::with_capacity(10_016);
    // Warm up CPU sink & GPU pipeline/buffers.
    replay_scene_into(&scene, &mut sink);
    assert_eq!(sink.instances().len(), 10_001);
    let warm_stats = h.render_gpu_only(sink.instances());
    assert_eq!(warm_stats.draw_calls, 1);

    const ITERS: u32 = 20;

    // 1. Full 10,000-box frame: CPU compile + 1-draw-call GPU submit/poll
    let t_cpu = Instant::now();
    for _ in 0..ITERS {
        sink.clear();
        replay_scene_into(&scene, &mut sink);
    }
    let full_cpu_us = t_cpu.elapsed().as_secs_f64() * 1e6 / f64::from(ITERS);

    let t_gpu = Instant::now();
    for _ in 0..ITERS {
        let stats = h.render_gpu_only(sink.instances());
        assert_eq!(stats.draw_calls, 1);
    }
    let full_gpu_us = t_gpu.elapsed().as_secs_f64() * 1e6 / f64::from(ITERS);

    // 2. Damage-clipped single-edit frame (10x10 damage rect)
    let damage = LayoutRect {
        x: 500.0,
        y: 500.0,
        width: 10.0,
        height: 10.0,
    };
    let t_clip_cpu = Instant::now();
    for _ in 0..ITERS {
        sink.clear();
        replay_scene_into_clipped(&scene, damage, &mut sink);
    }
    let clipped_cpu_us = t_clip_cpu.elapsed().as_secs_f64() * 1e6 / f64::from(ITERS);
    let clipped_count = sink.instances().len();

    let t_clip_gpu = Instant::now();
    for _ in 0..ITERS {
        let stats = h.render_gpu_only(sink.instances());
        assert!(stats.draw_calls <= 1);
    }
    let clipped_gpu_us = t_clip_gpu.elapsed().as_secs_f64() * 1e6 / f64::from(ITERS);

    println!(
        "\n[UiSdfRenderer 10k-box GPU bench] adapter={} ({:?})\n  \
         full 10,001 quads (1 draw call): cpu_compile={:.1} us, gpu_sync_submit_poll={:.1} us\n  \
         damage-clipped ({} quads, 1 draw call): cpu_compile={:.1} us, gpu_sync_submit_poll={:.1} us",
        h.adapter_name,
        h.backend,
        full_cpu_us,
        full_gpu_us,
        clipped_count,
        clipped_cpu_us,
        clipped_gpu_us,
    );
}
