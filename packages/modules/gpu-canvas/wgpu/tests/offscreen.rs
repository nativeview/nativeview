//! Offscreen `wgpu` rendering and O(1) camera-pan readback tests for `nativeview-gpu-canvas-wgpu`.

#![cfg(not(target_arch = "wasm32"))]

use nativeview_gpu_canvas::{
    Camera2D, CircleInstance, ColorRgba32, EdgeInstance, GpuScene2D, LabelInstance, PrimitiveId,
    RoundedRectInstance,
};
use nativeview_gpu_canvas_wgpu::{GpuCanvasRenderer, RenderStats, RendererConfig};

struct OffscreenHarness {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: GpuCanvasRenderer,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    readback: wgpu::Buffer,
    width: u32,
    height: u32,
    bytes_per_row: u32,
}

impl OffscreenHarness {
    fn new(width: u32, height: u32, label: &str) -> Option<Self> {
        let instance = wgpu::Instance::default();
        let adapter = futures_lite::future::block_on(instance.request_adapter(
            &wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            },
        ))
        .ok()?;
        let (device, queue) = futures_lite::future::block_on(
            adapter.request_device(&wgpu::DeviceDescriptor::default()),
        )
        .expect("request wgpu device");

        let format = wgpu::TextureFormat::Rgba8Unorm;
        let renderer = GpuCanvasRenderer::new(&device, RendererConfig::new(format));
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
            label: Some("offscreen_readback"),
            size: u64::from(bytes_per_row * height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Some(Self {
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

    fn render_once(&mut self, scene: &GpuScene2D) -> (Vec<u8>, RenderStats) {
        let stats = self.renderer.sync(&self.device, &self.queue, scene);
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("offscreen_pass"),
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
            self.renderer.render(&mut pass);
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
        (data, stats)
    }

    fn pixel(&self, buf: &[u8], x: u32, y: u32) -> [u8; 4] {
        let idx = (y * self.bytes_per_row + x * 4) as usize;
        [buf[idx], buf[idx + 1], buf[idx + 2], buf[idx + 3]]
    }

    fn yellow_centroid(&self, buf: &[u8]) -> (usize, f32) {
        let mut count = 0usize;
        let mut sum_x = 0.0f32;
        for y in 0..self.height {
            for x in 0..self.width {
                let p = self.pixel(buf, x, y);
                if p[0] > 200 && p[1] > 200 && p[2] < 40 {
                    count += 1;
                    sum_x += x as f32;
                }
            }
        }
        (count, if count > 0 { sum_x / (count as f32) } else { 0.0 })
    }
}

#[test]
fn wgpu_shaders_compile_render_offscreen_and_pan_without_geometry_reupload() {
    let Some(mut h) = OffscreenHarness::new(128, 128, "offscreen_primitives") else {
        // Headless CI without a GPU adapter: skip pixel readback cleanly.
        return;
    };

    let mut scene = GpuScene2D::new(Camera2D::new([128.0, 128.0]));
    scene.push_circle(CircleInstance::new(
        PrimitiveId(1),
        [0.0, 0.0],
        20.0,
        ColorRgba32::new(1.0, 0.0, 0.0, 1.0),
        ColorRgba32::TRANSPARENT,
        0.0,
    ));
    scene.push_rounded_rect(RoundedRectInstance::new(
        PrimitiveId(2),
        [-50.0, -50.0],
        [24.0, 24.0],
        4.0,
        ColorRgba32::new(0.0, 1.0, 0.0, 1.0),
        ColorRgba32::TRANSPARENT,
        0.0,
    ));
    scene.push_edge(EdgeInstance::line(
        PrimitiveId(3),
        [-40.0, 40.0],
        [40.0, 40.0],
        6.0,
        ColorRgba32::new(0.0, 0.0, 1.0, 1.0),
    ));

    let (pixels1, stats1) = h.render_once(&scene);
    assert!(stats1.geometry_uploaded, "first sync uploads retained geometry");

    let c_center = h.pixel(&pixels1, 64, 64);
    assert!(c_center[0] > 240 && c_center[1] < 10 && c_center[2] < 10, "got {c_center:?}");

    let c_rect = h.pixel(&pixels1, 26, 26);
    assert!(c_rect[1] > 240 && c_rect[0] < 10 && c_rect[2] < 10, "got {c_rect:?}");

    let c_edge = h.pixel(&pixels1, 64, 104);
    assert!(c_edge[2] > 240 && c_edge[0] < 10 && c_edge[1] < 10, "got {c_edge:?}");

    scene.pan_by_screen([32.0, 0.0]);
    let (pixels2, stats2) = h.render_once(&scene);
    assert!(!stats2.geometry_uploaded, "camera pan must NOT re-upload geometry buffers");
    let c_shifted = h.pixel(&pixels2, 96, 64);
    assert!(c_shifted[0] > 240 && c_shifted[1] < 10, "shifted circle got {c_shifted:?}");
    let c_old_center = h.pixel(&pixels2, 64, 64);
    assert!(c_old_center[0] < 10, "old center should be background, got {c_old_center:?}");
}

#[test]
fn wgpu_renders_sdf_glyph_labels_offscreen_and_pans_in_o1_without_reupload() {
    let Some(mut h) = OffscreenHarness::new(256, 128, "offscreen_labels") else {
        return;
    };

    let mut scene = GpuScene2D::new(Camera2D::new([256.0, 128.0]));
    scene.push_label(LabelInstance::new(
        PrimitiveId(42),
        [0.0, 0.0],
        "§88ÄÖ",
        24.0,
        ColorRgba32::new(1.0, 1.0, 0.0, 1.0),
    ));
    assert_eq!(scene.layout_labels(), 1);
    assert_eq!(scene.glyph_quads().len(), 5);

    let (pixels1, stats1) = h.render_once(&scene);
    assert_eq!(stats1.glyph_count, 5);
    assert!(stats1.glyphs_uploaded);
    assert!(stats1.atlas_uploaded);

    let (lit1, cx1) = h.yellow_centroid(&pixels1);
    assert!(lit1 > 200, "expected >200 lit glyph pixels, got {lit1}");
    assert!((cx1 - 128.0).abs() < 8.0, "expected centered label near x=128, got {cx1}");

    scene.pan_by_screen([40.0, 0.0]);
    let (pixels2, stats2) = h.render_once(&scene);
    assert!(!stats2.geometry_uploaded);
    assert!(!stats2.glyphs_uploaded);
    assert!(!stats2.atlas_uploaded);

    let (lit2, cx2) = h.yellow_centroid(&pixels2);
    assert!(lit2 > 200, "expected >200 lit glyph pixels after pan, got {lit2}");
    assert!(
        ((cx2 - cx1) - 40.0).abs() < 2.0,
        "expected glyph centroid shift of +40px, got {cx1} -> {cx2}"
    );
}
