//! Desktop `wgpu` offscreen renderer (`GpuCanvasRenderer`) with automatic CPU-SDF fallback and
//! `GpuSurfaceFrameHub` external-texture publishing for `GpuSurfaceSkiaSystem`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use nativeview_gpu_canvas::{
    GpuScene2D, dist_to_quad_bezier, sdf_circle, sdf_rounded_rect, smoothstep,
};
use nativeview_gpu_canvas_skia::{
    CosmicGlyphRasterizer, GpuSurfaceFrameHub, cpu_rgba_lease,
};
use nativeview_gpu_canvas_wgpu::{GpuCanvasRenderer, RenderStats, RendererConfig};

use crate::state::{PickedInfo, SceneController, VIEWPORT_HEIGHT, VIEWPORT_WIDTH};

static NEXT_SURFACE_ID: AtomicU32 = AtomicU32::new(1);

/// Allocates a monotonic, non-zero producer surface identifier for [`GpuSurfaceFrameHub`].
#[must_use]
pub fn allocate_surface_id() -> u32 {
    loop {
        let id = NEXT_SURFACE_ID.fetch_add(1, Ordering::Relaxed);
        if id != 0 {
            return id;
        }
    }
}

/// Removes a showcase instance's published frame slot and metrics from shared registries.
pub fn unregister_surface(surface_id: u32) -> bool {
    DesktopSurfaceProducer::shared()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .metrics_by_surface
        .remove(&surface_id);
    GpuSurfaceFrameHub::shared().remove_surface(surface_id)
}

/// Raster width in logical pixels for the desktop GPU surface.
pub const SURFACE_WIDTH: u32 = VIEWPORT_WIDTH as u32;
/// Raster height in logical pixels for the desktop GPU surface.
pub const SURFACE_HEIGHT: u32 = VIEWPORT_HEIGHT as u32;
/// Supersampling scale factor for hardware `wgpu` offscreen rendering (2x HiDPI for crisp glyphs).
const GPU_SUPERSAMPLE: u32 = 2;

/// Summary of one published desktop GPU canvas frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DesktopRenderMetrics {
    pub renderer_kind: &'static str,
    pub frame_rev: u32,
    pub frames_rendered: u64,
    pub geometry_uploads: u64,
    pub last_geometry_uploaded: bool,
    pub last_glyph_count: u32,
}

struct WgpuOffscreen {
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

impl WgpuOffscreen {
    fn try_new(width: u32, height: u32) -> Option<Self> {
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
        .ok()?;

        let format = wgpu::TextureFormat::Rgba8Unorm;
        let renderer = GpuCanvasRenderer::new(&device, RendererConfig::new(format));
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nv_gpu_canvas_showcase_rt"),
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
            label: Some("nv_gpu_canvas_showcase_readback"),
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

    fn render_rgba(&mut self, scene: &GpuScene2D) -> Result<(Vec<u8>, RenderStats), String> {
        let stats = self.renderer.sync(&self.device, &self.queue, scene);
        let clear = scene.clear_color().0;
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nv_gpu_canvas_showcase_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(clear[0]),
                            g: f64::from(clear[1]),
                            b: f64::from(clear[2]),
                            a: f64::from(clear[3]),
                        }),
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
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .map_err(|e| format!("wgpu readback channel error: {e}"))?
            .map_err(|e| format!("wgpu map_async failed: {e:?}"))?;

        struct ReadbackUnmapGuard<'a>(&'a wgpu::Buffer);
        impl Drop for ReadbackUnmapGuard<'_> {
            fn drop(&mut self) {
                self.0.unmap();
            }
        }

        let _unmap_guard = ReadbackUnmapGuard(&self.readback);
        let tight = {
            let mapped = slice
                .get_mapped_range()
                .map_err(|e| format!("wgpu get_mapped_range failed: {e:?}"))?;
            let row_bytes = (self.width * 4) as usize;
            let stride = self.bytes_per_row as usize;
            let mut tight = vec![0u8; row_bytes * (self.height as usize)];
            for y in 0..(self.height as usize) {
                let src = &mapped[y * stride..y * stride + row_bytes];
                let dst = &mut tight[y * row_bytes..(y + 1) * row_bytes];
                dst.copy_from_slice(src);
            }
            tight
        };
        drop(_unmap_guard);
        Ok((tight, stats))
    }
}

enum BackendEngine {
    Wgpu(Box<WgpuOffscreen>),
    SoftwareSdf { uploaded_geo_gen: Option<u64> },
}

/// Shared desktop producer rendering [`GpuScene2D`] into [`GpuSurfaceFrameHub`].
pub struct DesktopSurfaceProducer {
    engine: BackendEngine,
    last_scene_id: Option<u64>,
    frame_seq: u64,
    metrics_by_surface: HashMap<u32, DesktopRenderMetrics>,
}

impl Default for DesktopSurfaceProducer {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopSurfaceProducer {
    /// Creates an isolated producer instance (dedicated device/fallback and metrics map).
    #[must_use]
    pub fn new() -> Self {
        let engine = match WgpuOffscreen::try_new(
            SURFACE_WIDTH * GPU_SUPERSAMPLE,
            SURFACE_HEIGHT * GPU_SUPERSAMPLE,
        ) {
            Some(offscreen) => BackendEngine::Wgpu(Box::new(offscreen)),
            None => BackendEngine::SoftwareSdf { uploaded_geo_gen: None },
        };
        Self {
            engine,
            last_scene_id: None,
            frame_seq: 0,
            metrics_by_surface: HashMap::new(),
        }
    }

    /// Returns the shared process-wide producer mutex.
    pub fn shared() -> &'static Mutex<Self> {
        static PRODUCER: OnceLock<Mutex<DesktopSurfaceProducer>> = OnceLock::new();
        PRODUCER.get_or_init(|| Mutex::new(DesktopSurfaceProducer::new()))
    }

    /// Returns the latest recorded render metrics for a specific `surface_id`.
    #[must_use]
    pub fn metrics_for(&self, surface_id: u32) -> Option<DesktopRenderMetrics> {
        self.metrics_by_surface.get(&surface_id).copied()
    }

    /// Renders `ctrl`'s scene with `CosmicGlyphRasterizer` labels, overlays pick reticle, and
    /// publishes the resulting RGBA8888 lease into `hub` under `surface_id`.
    pub fn publish(
        &mut self,
        surface_id: u32,
        ctrl: &mut SceneController,
        hub: &Arc<GpuSurfaceFrameHub>,
    ) -> DesktopRenderMetrics {
        let rasterizer = CosmicGlyphRasterizer::shared();
        ctrl.refresh_visibility_and_labels(Some(rasterizer.as_ref()));

        let scene_id = ctrl.scene_id();
        if self.last_scene_id != Some(scene_id) {
            match &mut self.engine {
                BackendEngine::Wgpu(offscreen) => offscreen.renderer.invalidate(),
                BackendEngine::SoftwareSdf { uploaded_geo_gen } => *uploaded_geo_gen = None,
            }
            self.last_scene_id = Some(scene_id);
        }

        let scene = ctrl.scene();
        let (mut rgba, tex_w, tex_h, stats, renderer_kind) = match &mut self.engine {
            BackendEngine::Wgpu(offscreen) => match offscreen.render_rgba(scene) {
                Ok((pixels, stats)) => (pixels, offscreen.width, offscreen.height, stats, "wgpu"),
                Err(_) => {
                    offscreen.renderer.invalidate();
                    let pixels = render_scene_software_sdf(scene, SURFACE_WIDTH, SURFACE_HEIGHT);
                    let stats = RenderStats {
                        circle_count: scene.circles().len() as u32,
                        rect_count: scene.rects().len() as u32,
                        edge_count: scene.edges().len() as u32,
                        glyph_count: scene.glyph_quads().len() as u32,
                        geometry_uploaded: true,
                        glyphs_uploaded: true,
                        atlas_uploaded: false,
                    };
                    (pixels, SURFACE_WIDTH, SURFACE_HEIGHT, stats, "cpu-sdf")
                }
            },
            BackendEngine::SoftwareSdf { uploaded_geo_gen } => {
                let geo_gen = scene.geometry_generation();
                let geo_up = *uploaded_geo_gen != Some(geo_gen);
                *uploaded_geo_gen = Some(geo_gen);
                let pixels = render_scene_software_sdf(scene, SURFACE_WIDTH, SURFACE_HEIGHT);
                let stats = RenderStats {
                    circle_count: scene.circles().len() as u32,
                    rect_count: scene.rects().len() as u32,
                    edge_count: scene.edges().len() as u32,
                    glyph_count: scene.glyph_quads().len() as u32,
                    geometry_uploaded: geo_up,
                    glyphs_uploaded: true,
                    atlas_uploaded: false,
                };
                (pixels, SURFACE_WIDTH, SURFACE_HEIGHT, stats, "cpu-sdf")
            }
        };

        if let Some(picked) = ctrl.picked() {
            draw_pick_reticle(&mut rgba, tex_w, tex_h, scene, picked);
        }

        self.frame_seq = self.frame_seq.wrapping_add(1).max(1);
        let (frames_rendered, geometry_uploads) = ctrl.record_published_frame(stats.geometry_uploaded);
        let frame_rev = (self.frame_seq as u32).max(1);

        if let Ok(lease) = cpu_rgba_lease(surface_id, tex_w, tex_h, self.frame_seq, rgba) {
            let _ = hub.publish_surface(surface_id, lease);
        }

        let metrics = DesktopRenderMetrics {
            renderer_kind,
            frame_rev,
            frames_rendered,
            geometry_uploads,
            last_geometry_uploaded: stats.geometry_uploaded,
            last_glyph_count: stats.glyph_count,
        };
        self.metrics_by_surface.insert(surface_id, metrics);
        metrics
    }
}

/// Publishes `ctrl`'s current [`GpuScene2D`] into [`GpuSurfaceFrameHub::shared()`] under `surface_id`.
pub fn publish_showcase_frame(surface_id: u32, ctrl: &mut SceneController) -> DesktopRenderMetrics {
    let hub = GpuSurfaceFrameHub::shared();
    match DesktopSurfaceProducer::shared().lock() {
        Ok(mut guard) => guard.publish(surface_id, ctrl, &hub),
        Err(poisoned) => poisoned.into_inner().publish(surface_id, ctrl, &hub),
    }
}

fn draw_pick_reticle(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    scene: &GpuScene2D,
    picked: &PickedInfo,
) {
    let sx = (width as f32) / VIEWPORT_WIDTH;
    let sy = (height as f32) / VIEWPORT_HEIGHT;
    let sp = scene.camera().world_to_screen(picked.world_pos);
    let cx = (sp[0] * sx).round() as i32;
    let cy = (sp[1] * sy).round() as i32;
    let scale = sx.round().max(1.0) as i32;
    let col = [251u8, 191, 36, 255];

    // Crosshair + outer target ring
    let outer = 18 * scale;
    let inner = 7 * scale;
    for d in -outer..=outer {
        if d.abs() >= inner {
            for t in 0..(2 * scale) {
                put_pixel(rgba, width, height, cx + d, cy + t, col);
                put_pixel(rgba, width, height, cx + t, cy + d, col);
            }
        }
    }
    let ring = 14 * scale;
    let r_min = (12 * scale) * (12 * scale);
    let r_max = (14 * scale) * (14 * scale);
    for dy in -ring..=ring {
        for dx in -ring..=ring {
            let r2 = dx * dx + dy * dy;
            if (r_min..=r_max).contains(&r2) {
                put_pixel(rgba, width, height, cx + dx, cy + dy, col);
            }
        }
    }
}

#[inline]
fn put_pixel(rgba: &mut [u8], width: u32, height: u32, x: i32, y: i32, col: [u8; 4]) {
    if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
        return;
    }
    let idx = ((y as u32 * width + x as u32) as usize) * 4;
    if idx + 3 < rgba.len() {
        rgba[idx..idx + 4].copy_from_slice(&col);
    }
}

#[inline]
fn blend_pixel(rgba: &mut [u8], idx: usize, col: [f32; 4], alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.002 || idx + 3 >= rgba.len() {
        return;
    }
    let inv = 1.0 - a;
    rgba[idx] = ((col[0] * 255.0) * a + f32::from(rgba[idx]) * inv).clamp(0.0, 255.0) as u8;
    rgba[idx + 1] =
        ((col[1] * 255.0) * a + f32::from(rgba[idx + 1]) * inv).clamp(0.0, 255.0) as u8;
    rgba[idx + 2] =
        ((col[2] * 255.0) * a + f32::from(rgba[idx + 2]) * inv).clamp(0.0, 255.0) as u8;
    rgba[idx + 3] = 255;
}

/// Deterministic CPU-SDF fallback renderer using `nativeview-gpu-canvas` SDF math when no hardware
/// `wgpu` adapter is available on a headless runner.
fn render_scene_software_sdf(scene: &GpuScene2D, width: u32, height: u32) -> Vec<u8> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let clear = scene.clear_color().0;
    let c0 = [
        (clear[0] * 255.0).clamp(0.0, 255.0) as u8,
        (clear[1] * 255.0).clamp(0.0, 255.0) as u8,
        (clear[2] * 255.0).clamp(0.0, 255.0) as u8,
        255,
    ];
    let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
    for px in rgba.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&c0);
    }

    let cam = scene.camera();
    let inv_z = 1.0 / cam.zoom.max(cam.min_zoom);
    let half_aa = 0.5 * inv_z;

    for e in scene.edges() {
        let b = e.bounds();
        let s0 = cam.world_to_screen(b.min);
        let s1 = cam.world_to_screen(b.max);
        if s1[0] < -2.0 || s0[0] > width as f32 + 2.0 || s1[1] < -2.0 || s0[1] > height as f32 + 2.0
        {
            continue;
        }
        let x0 = (s0[0].floor() as i32 - 2).clamp(0, width as i32 - 1);
        let x1 = (s1[0].ceil() as i32 + 2).clamp(0, width as i32 - 1);
        let y0 = (s0[1].floor() as i32 - 2).clamp(0, height as i32 - 1);
        let y1 = (s1[1].ceil() as i32 + 2).clamp(0, height as i32 - 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let wp = cam.screen_to_world([x as f32 + 0.5, y as f32 + 0.5]);
                let d = dist_to_quad_bezier(wp, e.p0, e.p1, e.p2) - 0.5 * e.width;
                let cov = 1.0 - smoothstep(-half_aa, half_aa, d);
                if cov > 0.002 {
                    let idx = ((y as u32 * width + x as u32) as usize) * 4;
                    blend_pixel(&mut rgba, idx, e.color, e.color[3] * e.opacity * cov);
                }
            }
        }
    }

    for r in scene.rects() {
        let b = r.bounds();
        let s0 = cam.world_to_screen(b.min);
        let s1 = cam.world_to_screen(b.max);
        if s1[0] < -2.0 || s0[0] > width as f32 + 2.0 || s1[1] < -2.0 || s0[1] > height as f32 + 2.0
        {
            continue;
        }
        let x0 = (s0[0].floor() as i32 - 2).clamp(0, width as i32 - 1);
        let x1 = (s1[0].ceil() as i32 + 2).clamp(0, width as i32 - 1);
        let y0 = (s0[1].floor() as i32 - 2).clamp(0, height as i32 - 1);
        let y1 = (s1[1].ceil() as i32 + 2).clamp(0, height as i32 - 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let wp = cam.screen_to_world([x as f32 + 0.5, y as f32 + 0.5]);
                let d = sdf_rounded_rect(wp, r) + 0.5 * r.stroke_width;
                let fill_cov = 1.0 - smoothstep(-half_aa, half_aa, d);
                let idx = ((y as u32 * width + x as u32) as usize) * 4;
                if fill_cov > 0.002 {
                    blend_pixel(&mut rgba, idx, r.fill, r.fill[3] * fill_cov);
                }
                if r.stroke_width > 0.0 && r.stroke[3] > 0.0 {
                    let sd = d.abs() - 0.5 * r.stroke_width;
                    let s_cov = 1.0 - smoothstep(-half_aa, half_aa, sd);
                    if s_cov > 0.002 {
                        blend_pixel(&mut rgba, idx, r.stroke, r.stroke[3] * s_cov);
                    }
                }
            }
        }
    }

    for c in scene.circles() {
        let b = c.bounds();
        let s0 = cam.world_to_screen(b.min);
        let s1 = cam.world_to_screen(b.max);
        if s1[0] < -2.0 || s0[0] > width as f32 + 2.0 || s1[1] < -2.0 || s0[1] > height as f32 + 2.0
        {
            continue;
        }
        let x0 = (s0[0].floor() as i32 - 2).clamp(0, width as i32 - 1);
        let x1 = (s1[0].ceil() as i32 + 2).clamp(0, width as i32 - 1);
        let y0 = (s0[1].floor() as i32 - 2).clamp(0, height as i32 - 1);
        let y1 = (s1[1].ceil() as i32 + 2).clamp(0, height as i32 - 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let wp = cam.screen_to_world([x as f32 + 0.5, y as f32 + 0.5]);
                let d = sdf_circle(wp, c) + 0.5 * c.stroke_width;
                let fill_cov = 1.0 - smoothstep(-half_aa, half_aa, d);
                let idx = ((y as u32 * width + x as u32) as usize) * 4;
                if fill_cov > 0.002 {
                    blend_pixel(&mut rgba, idx, c.fill, c.fill[3] * fill_cov);
                }
                if c.stroke_width > 0.0 && c.stroke[3] > 0.0 {
                    let sd = d.abs() - 0.5 * c.stroke_width;
                    let s_cov = 1.0 - smoothstep(-half_aa, half_aa, sd);
                    if s_cov > 0.002 {
                        blend_pixel(&mut rgba, idx, c.stroke, c.stroke[3] * s_cov);
                    }
                }
            }
        }
    }

    rgba
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_gpu_canvas::{
        Camera2D, CircleInstance, ColorRgba32, EdgeInstance, PrimitiveId, RoundedRectInstance,
    };
    use crate::state::ScenePreset;

    #[test]
    fn distinct_controllers_at_same_geo_gen_upload_without_aliasing() {
        let hub = Arc::new(GpuSurfaceFrameHub::new());
        let mut ctrl_a = SceneController::new();
        let mut ctrl_b = SceneController::new();
        assert_eq!(
            ctrl_a.scene().geometry_generation(),
            ctrl_b.scene().geometry_generation(),
            "test precondition: both fresh controllers share identical geometry_generation"
        );
        assert_ne!(ctrl_a.scene_id(), ctrl_b.scene_id());

        let sid_a = allocate_surface_id();
        let sid_b = allocate_surface_id();
        assert_ne!(sid_a, sid_b);

        let mut producer = DesktopSurfaceProducer::new();
        let m_a = producer.publish(sid_a, &mut ctrl_a, &hub);
        assert!(m_a.last_geometry_uploaded, "initial publish of ctrl_a must upload geometry");
        assert_eq!((m_a.frames_rendered, m_a.geometry_uploads), (1, 1));

        let m_b = producer.publish(sid_b, &mut ctrl_b, &hub);
        assert!(m_b.last_geometry_uploaded, "distinct ctrl_b at identical geo_gen must re-upload");
        assert_eq!((m_b.frames_rendered, m_b.geometry_uploads), (1, 1));

        ctrl_b.zoom_center(1.2);
        let m_b_cam = producer.publish(sid_b, &mut ctrl_b, &hub);
        assert!(!m_b_cam.last_geometry_uploaded, "O(1) camera move must not re-upload geometry");
        assert_eq!((m_b_cam.frames_rendered, m_b_cam.geometry_uploads), (2, 1));

        // Switching ctrl_b to a different preset updates sid_b without stomping sid_a.
        ctrl_b.load_preset(ScenePreset::ChipTopology);
        let m_b_chip = producer.publish(sid_b, &mut ctrl_b, &hub);
        assert!(m_b_chip.last_geometry_uploaded);
        assert_eq!((m_b_chip.frames_rendered, m_b_chip.geometry_uploads), (3, 2));
        assert_eq!(producer.metrics_for(sid_a), Some(m_a));
        assert_eq!(producer.metrics_for(sid_b), Some(m_b_chip));

        let lease_a = hub.acquire_latest_surface(sid_a).expect("slot a present");
        let lease_b = hub.acquire_latest_surface(sid_b).expect("slot b present");
        assert_ne!(lease_a.frame().frame_seq, lease_b.frame().frame_seq);
        let px_a = lease_a.map_cpu().expect("map a");
        let px_b = lease_b.map_cpu().expect("map b");
        assert_ne!(
            px_a.plane(0),
            px_b.plane(0),
            "distinct surface slots must preserve independent frames without stomping"
        );
        drop((px_a, px_b));
        drop((lease_a, lease_b));
        assert!(hub.remove_surface(sid_a));
        assert!(hub.remove_surface(sid_b));
        assert!(hub.acquire_latest_surface(sid_a).is_none());
        assert!(hub.acquire_latest_surface(sid_b).is_none());
    }

    #[test]
    fn software_sdf_skips_fully_offscreen_primitives() {
        let mut scene = GpuScene2D::new(Camera2D::new([64.0, 48.0]));
        scene.set_clear_color(ColorRgba32::from_hex(0x0B1120, 1.0));
        let red = ColorRgba32::new(1.0, 0.0, 0.0, 1.0);

        // Camera2D centers world [0, 0] at screen [32, 24], so +/-120 is strictly off-screen on all 4 sides.
        for [cx, cy] in [[-120.0, 0.0], [120.0, 0.0], [0.0, -120.0], [0.0, 120.0]] {
            scene.push_circle(CircleInstance::new(PrimitiveId(1), [cx, cy], 10.0, red, red, 2.0));
            scene.push_rounded_rect(RoundedRectInstance::new(
                PrimitiveId(2),
                [cx - 8.0, cy - 8.0],
                [16.0, 16.0],
                2.0,
                red,
                red,
                2.0,
            ));
            scene.push_edge(EdgeInstance::quad_bezier(
                PrimitiveId(3),
                [cx - 10.0, cy],
                [cx, cy - 5.0],
                [cx + 10.0, cy],
                4.0,
                red,
                1.0,
            ));
        }

        let rgba = render_scene_software_sdf(&scene, 64, 48);
        let clear_px = [0x0Bu8, 0x11, 0x20, 0xFF];
        assert!(
            rgba.as_chunks::<4>().0.iter().all(|px| px == &clear_px),
            "fully off-screen primitives must not paint border pixels"
        );
    }
}
