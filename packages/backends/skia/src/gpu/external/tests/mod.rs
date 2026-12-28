//! CPU and live macOS Metal (`IOSurface` BGRA8 + bi-planar NV12) verification tests for the
//! generic external-texture seam, rounded-corner clipping, translucent overlay compositing,
//! CPU↔Metal pixel parity, and 3-round GPU context-loss recovery with zero leaked frame leases.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_resources::external_frame::{
    CpuFrameDesc, ExternalFrameHub, ExternalFrameLease, ExternalFrameSource, ExternalTextureId,
    FrameSourceId,
    FrameColorRange, FrameColorSpace, FramePixelFormat, FrameTransfer, NvFramePlane,
    NV_VIDEO_FRAME_MAX_PLANES,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Rgba, TableSlot};
use nativeview_tables::tables::{Layout, Position, Visual};

use super::ExternalTextureCache;
use crate::gpu::{CpuSkiaSurface, GpuSurfaceBackend};
use crate::{
    ExternalMirrorMode, ExternalTextureBinding, ExternalTextureQuery, PixelBuffer, PluginCanvas,
    SkiaBackend, SkiaTableSystem, TextureFilter, TextureRects,
};

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "nv.test.ext_surface", storage = "sparse", flags = "publish")]
struct TestExtSurface {
    #[effect(realize, paint)]
    #[default(0u32)]
    stream_id: u32,
    #[effect(paint)]
    #[default(0u8)]
    fit_code: u8,
    /// `0` = Auto, `1` = Never, `2` = Always.
    #[effect(paint)]
    #[default(0u8)]
    mirror_mode: u8,
    /// `0` = Auto (`None`), `1..=4` = `Some(code - 1)`.
    #[effect(paint)]
    #[default(0u8)]
    quarter_turns_mode: u8,
    /// `0` = Auto, `1` = Nearest, `2` = Linear, `3` = Mipmap.
    #[effect(paint)]
    #[default(0u8)]
    sampling_code: u8,
}

fn compute_test_rects(rect: LayoutRect, src_w: u32, src_h: u32, fit_code: u8) -> TextureRects {
    let (sw, sh) = (src_w as f32, src_h as f32);
    let (bx, by, bw, bh) = (rect.x, rect.y, rect.width, rect.height);
    if sw <= 0.0 || sh <= 0.0 || bw <= 0.0 || bh <= 0.0 {
        return TextureRects {
            src: [0.0, 0.0, sw.max(0.0), sh.max(0.0)],
            dst: [bx, by, bw.max(0.0), bh.max(0.0)],
        };
    }
    match fit_code {
        1 => {
            // Contain
            let s = (bw / sw).min(bh / sh);
            let dw = sw * s;
            let dh = sh * s;
            TextureRects {
                src: [0.0, 0.0, sw, sh],
                dst: [bx + (bw - dw) * 0.5, by + (bh - dh) * 0.5, dw, dh],
            }
        }
        2 => {
            // Fill
            TextureRects {
                src: [0.0, 0.0, sw, sh],
                dst: [bx, by, bw, bh],
            }
        }
        _ => {
            // Cover
            let s = (bw / sw).max(bh / sh);
            let crop_w = bw / s;
            let crop_h = bh / s;
            TextureRects {
                src: [(sw - crop_w) * 0.5, (sh - crop_h) * 0.5, crop_w, crop_h],
                dst: [bx, by, bw, bh],
            }
        }
    }
}

struct TestExtSystem;

impl crate::CompositorTableSystem for TestExtSystem {
    fn slot(&self) -> TableSlot {
        TestExtSurface::slot()
    }
}

impl SkiaTableSystem for TestExtSystem {
    fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool {
        false
    }

    fn is_external_texture_system(&self) -> bool {
        true
    }

    fn external_texture(
        &self,
        store: &NodeStore,
        node: NodeId,
        rect: LayoutRect,
        query: &mut ExternalTextureQuery<'_>,
    ) -> Option<ExternalTextureBinding> {
        let row = store.try_row::<TestExtSurface>(node)?;
        let id = u64::from(row.stream_id());
        if id == 0 {
            return None;
        }
        let texture_id = ExternalTextureId::new(id);
        let mirror = match row.mirror_mode() {
            1 => ExternalMirrorMode::Never,
            2 => ExternalMirrorMode::Always,
            _ => ExternalMirrorMode::Auto,
        };
        let quarter_turns = match row.quarter_turns_mode() {
            1..=4 => Some(row.quarter_turns_mode() - 1),
            _ => None,
        };
        let (eff_w, eff_h) = query.acquire_oriented_size(texture_id, quarter_turns)?;
        let rects = compute_test_rects(rect, eff_w, eff_h, row.fit_code());
        let filter = match row.sampling_code() {
            1 => TextureFilter::Nearest,
            2 => TextureFilter::Linear,
            3 => TextureFilter::Mipmap,
            _ => TextureFilter::Auto,
        };
        Some(ExternalTextureBinding {
            texture_id,
            rects,
            filter,
            mirror,
            quarter_turns,
        })
    }
}

/// Known 4-quadrant RGB colors (TL=Red, TR=Green, BL=Blue, BR=White).
const QUAD_TL: (u8, u8, u8) = (230, 35, 35);
const QUAD_TR: (u8, u8, u8) = (35, 215, 45);
const QUAD_BL: (u8, u8, u8) = (35, 65, 230);
const QUAD_BR: (u8, u8, u8) = (240, 240, 240);

fn quadrant_rgb(x: u32, y: u32, w: u32, h: u32) -> (u8, u8, u8) {
    match (x < w / 2, y < h / 2) {
        (true, true) => QUAD_TL,
        (false, true) => QUAD_TR,
        (true, false) => QUAD_BL,
        (false, false) => QUAD_BR,
    }
}

/// Converts RGB `(r, g, b)` to Rec.601 full-range (JPEG) Y, Cb, Cr matching `YUVColorSpace::JPEG_Full`.
fn rgb_to_rec601_full_yuv(r: u8, g: u8, b: u8) -> (u8, u8, u8) {
    let (rf, gf, bf) = (f32::from(r), f32::from(g), f32::from(b));
    let y = (0.299 * rf + 0.587 * gf + 0.114 * bf).round().clamp(0.0, 255.0) as u8;
    let cb = (128.0 - 0.168_736 * rf - 0.331_264 * gf + 0.5 * bf)
        .round()
        .clamp(0.0, 255.0) as u8;
    let cr = (128.0 + 0.5 * rf - 0.418_688 * gf - 0.081_312 * bf)
        .round()
        .clamp(0.0, 255.0) as u8;
    (y, cb, cr)
}

fn assert_rgb_close(actual: (u8, u8, u8), expected: (u8, u8, u8), tol: u8, label: &str) {
    let dr = actual.0.abs_diff(expected.0);
    let dg = actual.1.abs_diff(expected.1);
    let db = actual.2.abs_diff(expected.2);
    assert!(
        dr <= tol && dg <= tol && db <= tol,
        "{label}: actual={actual:?} expected={expected:?} (tol={tol})"
    );
}

fn make_cpu_nv12_quadrant_frame(w: u32, h: u32, seq: u64) -> ExternalFrameLease {
    let y_stride = w;
    let uv_stride = w.div_ceil(2) * 2;
    let y_len = (y_stride * h) as usize;
    let uv_h = h.div_ceil(2);
    let uv_len = (uv_stride * uv_h) as usize;
    let mut data = vec![0u8; y_len + uv_len];
    for y in 0..h {
        for x in 0..w {
            let (r, g, b) = quadrant_rgb(x, y, w, h);
            let (luma, _, _) = rgb_to_rec601_full_yuv(r, g, b);
            data[(y * y_stride + x) as usize] = luma;
        }
    }
    for cy in 0..uv_h {
        for cx in 0..w.div_ceil(2) {
            let (r, g, b) = quadrant_rgb(cx * 2, cy * 2, w, h);
            let (_, cb, cr) = rgb_to_rec601_full_yuv(r, g, b);
            let idx = y_len + (cy * uv_stride + cx * 2) as usize;
            data[idx] = cb;
            data[idx + 1] = cr;
        }
    }
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane {
        offset: 0,
        stride_bytes: y_stride,
        pixel_stride: 1,
        _pad: 0,
    };
    planes[1] = NvFramePlane {
        offset: y_len as u32,
        stride_bytes: uv_stride,
        pixel_stride: 2,
        _pad: 0,
    };
    ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: w,
            height: h,
            pixel_format: FramePixelFormat::Nv12,
            color_space: FrameColorSpace::Rec601,
            transfer: FrameTransfer::Srgb,
            color_range: FrameColorRange::Full,
            rotation_deg: 0,
            mirrored: false,
            source_id: FrameSourceId(1),
            timestamp_ns: seq * 16_666_667,
            frame_seq: seq,
            planes,
        },
        data.into_boxed_slice(),
    )
    .expect("valid CPU NV12 lease")
}

fn rgb_to_rec709_limited_yuv(r: u8, g: u8, b: u8) -> (u8, u8, u8) {
    let (rf, gf, bf) = (f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0);
    let y_n = 0.2126 * rf + 0.7152 * gf + 0.0722 * bf;
    let cb_n = (bf - y_n) / 1.8556;
    let cr_n = (rf - y_n) / 1.5748;
    let y = (16.0 + 219.0 * y_n).round().clamp(16.0, 235.0) as u8;
    let cb = (128.0 + 224.0 * cb_n).round().clamp(16.0, 240.0) as u8;
    let cr = (128.0 + 224.0 * cr_n).round().clamp(16.0, 240.0) as u8;
    (y, cb, cr)
}

fn make_cpu_bgra_quadrant_frame(
    w: u32,
    h: u32,
    seq: u64,
    rotation_deg: u16,
    mirrored: bool,
) -> ExternalFrameLease {
    let stride = w * 4;
    let mut data = vec![0u8; (stride * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let (r, g, b) = quadrant_rgb(x, y, w, h);
            let px = (y * stride + x * 4) as usize;
            data[px] = b;
            data[px + 1] = g;
            data[px + 2] = r;
            data[px + 3] = 255;
        }
    }
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane {
        offset: 0,
        stride_bytes: stride,
        pixel_stride: 4,
        _pad: 0,
    };
    ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: w,
            height: h,
            pixel_format: FramePixelFormat::Bgra8,
            color_space: FrameColorSpace::Srgb,
            transfer: FrameTransfer::Srgb,
            color_range: FrameColorRange::Full,
            rotation_deg,
            mirrored,
            source_id: FrameSourceId(1),
            timestamp_ns: seq * 16_666_667,
            frame_seq: seq,
            planes,
        },
        data.into_boxed_slice(),
    )
    .expect("valid CPU BGRA8 lease")
}

fn build_scene_with_ext_node_and_overlay(
    stream_id: u32,
    fit_code: u8,
    mirror_mode: u8,
    quarter_turns_mode: u8,
    border_radius: f32,
) -> (NodeStore, SkiaBackend, Arc<ExternalFrameHub>) {
    let mut store = NodeStore::new();
    let mut backend = SkiaBackend::new();
    let hub = Arc::new(ExternalFrameHub::new());
    backend.register_table_system(TestExtSystem);
    backend.register_external_frame_source(Arc::clone(&hub) as Arc<dyn ExternalFrameSource>);

    let mut tx = store.tx();
    let preview = tx.create();
    let overlay = tx.create();
    tx.set_children(NodeId::ROOT, &[preview, overlay]);
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(160.0))
        .height(Length::points(160.0));
    tx.edit::<Layout>(preview)
        .position(Position::Absolute)
        .inset_left(Length::points(0.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(160.0))
        .height(Length::points(160.0));
    tx.edit::<Visual>(preview).border_radius(border_radius);
    tx.edit::<TestExtSurface>(preview)
        .stream_id(stream_id)
        .fit_code(fit_code)
        .mirror_mode(mirror_mode)
        .quarter_turns_mode(quarter_turns_mode);

    // Translucent dark-cyan badge composited above the bottom-right quadrant (white background).
    tx.edit::<Layout>(overlay)
        .position(Position::Absolute)
        .inset_left(Length::points(100.0))
        .inset_top(Length::points(100.0))
        .width(Length::points(40.0))
        .height(Length::points(40.0));
    tx.edit::<Visual>(overlay).background(Rgba::new(0, 120, 200, 128));

    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 160.0,
            height: 160.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");
    (store, backend, hub)
}


mod cpu;
#[cfg(all(feature = "skia-metal", target_os = "macos"))]
mod metal;
