//! CPU and live macOS Metal (`IOSurface` BGRA8 + bi-planar NV12) verification tests for the
//! generic external-texture seam, rounded-corner clipping, translucent overlay compositing,
//! CPU↔Metal pixel parity, and 3-round GPU context-loss recovery with zero leaked frame leases.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_resources::external_frame::{
    CpuFrameDesc, ExternalFrameHub, ExternalFrameLease, ExternalFrameSource, ExternalTextureId,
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

impl SkiaTableSystem for TestExtSystem {
    fn slot(&self) -> TableSlot {
        TestExtSurface::slot()
    }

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
            source_id: 1,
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
            source_id: 1,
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

#[test]
fn external_texture_cpu_nv12_rotation_mirror_clip_overlay_and_bypasses_picture_cache() {
    let (store, backend, hub) = build_scene_with_ext_node_and_overlay(7, 2, 0, 0, 24.0);
    hub.publish(
        ExternalTextureId::new(7),
        make_cpu_nv12_quadrant_frame(160, 160, 1),
    );

    let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu surface");
    let (scene, registry) = backend.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(
        scene,
        1.0,
        ColorRgba::rgb(12, 16, 24),
        Some((&store, registry)),
    )
    .expect("cpu render");

    // External textures MUST bypass PluginPictureCache completely.
    let stats = cpu.cache_stats();
    assert_eq!(stats.plugin_entries, 0, "must not enter PluginPictureCache");
    assert_eq!(stats.plugin_recordings, 0, "must not record a plugin picture");

    let mut buf = PixelBuffer::new(160, 160);
    cpu.copy_to_pixel_buffer(&mut buf).expect("cpu readback");

    // 4 quadrants decoded cleanly from NV12.
    assert_rgb_close(buf.get_rgb(40, 40).expect("TL"), QUAD_TL, 4, "CPU NV12 TL");
    assert_rgb_close(buf.get_rgb(120, 40).expect("TR"), QUAD_TR, 4, "CPU NV12 TR");
    assert_rgb_close(buf.get_rgb(40, 120).expect("BL"), QUAD_BL, 4, "CPU NV12 BL");
    assert_rgb_close(buf.get_rgb(150, 150).expect("BR outside overlay"), QUAD_BR, 4, "CPU NV12 BR");

    // Rounded corner outside radius (2, 2) must show clear background, not quadrant Red.
    assert_eq!(buf.get_rgb(2, 2), Some((12, 16, 24)), "rounded corner clip");

    // Translucent overlay at (120, 120) composites rgba(0, 120, 200, 128) over QUAD_BR (~240, 240, 240).
    let ov = buf.get_rgb(120, 120).expect("overlay pixel");
    assert_rgb_close(ov, (120, 180, 220), 6, "translucent overlay over NV12");

    // Verify horizontal mirror (Always = 2) flips TL <-> TR.
    let (store_m, backend_m, hub_m) = build_scene_with_ext_node_and_overlay(8, 2, 2, 0, 0.0);
    hub_m.publish(
        ExternalTextureId::new(8),
        make_cpu_nv12_quadrant_frame(160, 160, 1),
    );
    let mut cpu_m = CpuSkiaSurface::new(160, 160).expect("cpu mirror");
    let (scene_m, reg_m) = backend_m.scene_paint_parts();
    cpu_m
        .render_scene_cached_with_plugins(scene_m, 1.0, ColorRgba::BLACK, Some((&store_m, reg_m)))
        .expect("cpu mirror render");
    let mut buf_m = PixelBuffer::new(160, 160);
    cpu_m.copy_to_pixel_buffer(&mut buf_m).expect("readback");
    assert_rgb_close(buf_m.get_rgb(40, 40).expect("mirrored TL"), QUAD_TR, 4, "mirrored TL=TR");
    assert_rgb_close(buf_m.get_rgb(120, 40).expect("mirrored TR"), QUAD_TL, 4, "mirrored TR=TL");

    // Verify 90° CW quarter turn (mode 2 = Some(1)) rotates TL(Red) -> TR and BL(Blue) -> TL.
    let (store_r, backend_r, hub_r) = build_scene_with_ext_node_and_overlay(9, 2, 0, 2, 0.0);
    hub_r.publish(
        ExternalTextureId::new(9),
        make_cpu_nv12_quadrant_frame(160, 160, 1),
    );
    let mut cpu_r = CpuSkiaSurface::new(160, 160).expect("cpu rot");
    let (scene_r, reg_r) = backend_r.scene_paint_parts();
    cpu_r
        .render_scene_cached_with_plugins(scene_r, 1.0, ColorRgba::BLACK, Some((&store_r, reg_r)))
        .expect("cpu rot render");
    let mut buf_r = PixelBuffer::new(160, 160);
    cpu_r.copy_to_pixel_buffer(&mut buf_r).expect("readback");
    assert_rgb_close(buf_r.get_rgb(120, 40).expect("rot90 TR"), QUAD_TL, 4, "rot90 TL->TR");
    assert_rgb_close(buf_r.get_rgb(40, 40).expect("rot90 TL"), QUAD_BL, 4, "rot90 BL->TL");

    // Avoid unused warning on LayoutRect import when metal feature is off.
    let _ = LayoutRect::default();
}

#[test]
fn external_texture_non_square_rotation_90_and_270_with_cover_and_contain() {
    let clear = ColorRgba::rgb(10, 20, 30);
    // 160x80 landscape frame rotated 90° CW becomes 80x160 portrait -> Contain leaves 40px sidebars.
    let (store_c90, backend_c90, hub_c90) = build_scene_with_ext_node_and_overlay(20, 1, 0, 2, 0.0);
    hub_c90.publish(
        ExternalTextureId::new(20),
        make_cpu_bgra_quadrant_frame(160, 80, 1, 0, false),
    );
    let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu");
    let (scene, reg) = backend_c90.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store_c90, reg)))
        .expect("render");
    let mut buf = PixelBuffer::new(160, 160);
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    // Left/right letterbox margins must be untouched clear color.
    assert_eq!(buf.get_rgb(10, 80), Some((10, 20, 30)), "90° Contain left margin");
    assert_eq!(buf.get_rgb(150, 80), Some((10, 20, 30)), "90° Contain right margin");
    // Inside x=[40..120], 90° CW puts BL(Blue) at top-left (60, 40) and TL(Red) at top-right (100, 40).
    assert_rgb_close(buf.get_rgb(60, 40).expect("90° TL"), QUAD_BL, 4, "90° Contain BL->TL");
    assert_rgb_close(buf.get_rgb(100, 40).expect("90° TR"), QUAD_TL, 4, "90° Contain TL->TR");

    // 160x80 rotated 270° CW (mode 4 = Some(3)) with Cover (fit_code = 0) fills full 160x160.
    let (store_v270, backend_v270, hub_v270) =
        build_scene_with_ext_node_and_overlay(21, 0, 0, 4, 0.0);
    hub_v270.publish(
        ExternalTextureId::new(21),
        make_cpu_bgra_quadrant_frame(160, 80, 1, 0, false),
    );
    let (scene, reg) = backend_v270.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store_v270, reg)))
        .expect("render");
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    // 270° CW puts TR(Green) on left and BR(White) on right near center band, filling x=10 and x=150.
    assert_rgb_close(buf.get_rgb(10, 40).expect("270° Cover left"), QUAD_TR, 4, "270° Cover left");
    assert_rgb_close(buf.get_rgb(150, 40).expect("270° Cover right"), QUAD_BR, 4, "270° Cover right");
}

#[test]
fn external_texture_mirror_modes_and_orientation_override() {
    let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu");
    let mut buf = PixelBuffer::new(160, 160);
    // `frame.is_mirrored() == true` across Auto (0), Never (1), Always (2).
    for (mode, exp_tl, exp_tr, label) in [
        (0u8, QUAD_TR, QUAD_TL, "Auto+mirrored"),
        (1u8, QUAD_TL, QUAD_TR, "Never+mirrored"),
        (2u8, QUAD_TR, QUAD_TL, "Always+mirrored (no XOR cancel)"),
    ] {
        let (store, backend, hub) = build_scene_with_ext_node_and_overlay(30 + u32::from(mode), 2, mode, 0, 0.0);
        hub.publish(
            ExternalTextureId::new(30 + u64::from(mode)),
            make_cpu_bgra_quadrant_frame(64, 64, 1, 0, true),
        );
        let (scene, reg) = backend.scene_paint_parts();
        cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
            .expect("render");
        cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
        assert_rgb_close(buf.get_rgb(40, 40).expect("TL"), exp_tl, 4, &format!("{label} TL"));
        assert_rgb_close(buf.get_rgb(120, 40).expect("TR"), exp_tr, 4, &format!("{label} TR"));
    }

    // Explicit Portrait lock (`Some(0)`, mode 1) overrides `frame.rotation_deg == 90`, while Auto (mode 0) follows it.
    let (store_auto, backend_auto, hub_auto) = build_scene_with_ext_node_and_overlay(35, 2, 0, 0, 0.0);
    hub_auto.publish(ExternalTextureId::new(35), make_cpu_bgra_quadrant_frame(64, 64, 1, 90, false));
    let (scene, reg) = backend_auto.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store_auto, reg)))
        .expect("render auto rot");
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_rgb_close(buf.get_rgb(40, 40).expect("auto rot90 TL"), QUAD_BL, 4, "Auto follows frame rotation 90°");

    let (store_lock, backend_lock, hub_lock) = build_scene_with_ext_node_and_overlay(36, 2, 0, 1, 0.0);
    hub_lock.publish(ExternalTextureId::new(36), make_cpu_bgra_quadrant_frame(64, 64, 1, 90, false));
    let (scene, reg) = backend_lock.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store_lock, reg)))
        .expect("render portrait lock");
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_rgb_close(buf.get_rgb(40, 40).expect("lock0 TL"), QUAD_TL, 4, "Explicit Portrait lock overrides rotation");
}

#[test]
fn external_texture_visual_opacity_odd_nv12_3x3_and_rec709_limited() {
    // 1. Visual::opacity(0.5) blends external texture over solid clear background.
    let (mut store, mut backend, hub) = build_scene_with_ext_node_and_overlay(40, 2, 0, 0, 0.0);
    let preview = store.children(NodeId::ROOT)[0];
    let mut tx = store.tx();
    tx.edit::<Visual>(preview).opacity(0.5);
    let mut cs = ChangeSet::default();
    tx.commit_into(&mut cs);
    backend.commit(&store, &cs).expect("commit opacity");
    hub.publish(ExternalTextureId::new(40), make_cpu_bgra_quadrant_frame(64, 64, 1, 0, false));

    let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu");
    let (scene, reg) = backend.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::rgb(20, 40, 60), Some((&store, reg)))
        .expect("render opacity");
    let mut buf = PixelBuffer::new(160, 160);
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    // 0.5 * QUAD_TL(230,35,35) + 0.5 * (20,40,60) = (125, 38, 48).
    assert_rgb_close(buf.get_rgb(40, 40).expect("opacity TL"), (125, 38, 48), 5, "Visual::opacity(0.5)");

    // 2. Odd 3x3 NV12 dimensions decode cleanly without OOB.
    let (store_odd, backend_odd, hub_odd) = build_scene_with_ext_node_and_overlay(41, 2, 0, 0, 0.0);
    hub_odd.publish(ExternalTextureId::new(41), make_cpu_nv12_quadrant_frame(3, 3, 1));
    let (scene, reg) = backend_odd.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store_odd, reg)))
        .expect("render 3x3 NV12");
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_rgb_close(buf.get_rgb(10, 10).expect("3x3 TL"), QUAD_TL, 8, "3x3 odd NV12 TL");
    assert_rgb_close(buf.get_rgb(150, 150).expect("3x3 BR"), QUAD_BR, 8, "3x3 odd NV12 BR");

    // 3. Rec.709 limited-range (video range) NV12 CPU decoding.
    let (w, h) = (64u32, 64u32);
    let y_len = (w * h) as usize;
    let uv_stride = w;
    let mut data = vec![0u8; y_len + (uv_stride * (h / 2)) as usize];
    for y in 0..h {
        for x in 0..w {
            let (r, g, b) = quadrant_rgb(x, y, w, h);
            let (luma, _, _) = rgb_to_rec709_limited_yuv(r, g, b);
            data[(y * w + x) as usize] = luma;
        }
    }
    for cy in 0..(h / 2) {
        for cx in 0..(w / 2) {
            let (r, g, b) = quadrant_rgb(cx * 2, cy * 2, w, h);
            let (_, cb, cr) = rgb_to_rec709_limited_yuv(r, g, b);
            let idx = y_len + (cy * uv_stride + cx * 2) as usize;
            data[idx] = cb;
            data[idx + 1] = cr;
        }
    }
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane { offset: 0, stride_bytes: w, pixel_stride: 1, _pad: 0 };
    planes[1] = NvFramePlane { offset: y_len as u32, stride_bytes: uv_stride, pixel_stride: 2, _pad: 0 };
    let rec709 = ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: w,
            height: h,
            pixel_format: FramePixelFormat::Nv12,
            color_space: FrameColorSpace::Rec709,
            transfer: FrameTransfer::Srgb,
            color_range: FrameColorRange::Video,
            rotation_deg: 0,
            mirrored: false,
            source_id: 1,
            timestamp_ns: 1,
            frame_seq: 1,
            planes,
        },
        data.into_boxed_slice(),
    )
    .expect("valid Rec.709 video-range NV12 lease");
    let (store_709, backend_709, hub_709) = build_scene_with_ext_node_and_overlay(42, 2, 0, 0, 0.0);
    hub_709.publish(ExternalTextureId::new(42), rec709);
    let (scene, reg) = backend_709.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store_709, reg)))
        .expect("render Rec.709 limited");
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_rgb_close(buf.get_rgb(40, 40).expect("709 TL"), QUAD_TL, 5, "Rec.709 limited TL");
    assert_rgb_close(buf.get_rgb(120, 40).expect("709 TR"), QUAD_TR, 5, "Rec.709 limited TR");
    assert_rgb_close(buf.get_rgb(40, 120).expect("709 BL"), QUAD_BL, 5, "Rec.709 limited BL");
}

#[test]
fn external_texture_coexists_with_paint_plugin_and_evicts_on_remove_or_unseen_sweep() {
    #[allow(dead_code)]
    #[derive(NvTable)]
    #[nv_table(name = "nv.test.ext_badge_paint", storage = "sparse", flags = "publish")]
    struct BadgePaintTable {
        #[effect(realize, paint)]
        #[default(false)]
        enabled: bool,
    }

    struct BadgePaintSystem;
    impl SkiaTableSystem for BadgePaintSystem {
        fn slot(&self) -> TableSlot {
            BadgePaintTable::slot()
        }
        fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
            if !store.try_row::<BadgePaintTable>(node).is_some_and(|r| r.enabled()) {
                return false;
            }
            crate::table_system::fill_test_rect(
                target,
                (0.0, 0.0, 24.0, 24.0),
                ColorRgba::rgb(250, 220, 10),
            );
            true
        }
    }

    let (mut store, mut backend, hub) = build_scene_with_ext_node_and_overlay(50, 2, 0, 0, 0.0);
    backend.register_table_system(BadgePaintSystem);
    let preview = store.children(NodeId::ROOT)[0];
    let mut tx = store.tx();
    tx.edit::<BadgePaintTable>(preview).enabled(true);
    let mut cs = ChangeSet::default();
    tx.commit_into(&mut cs);
    backend.commit(&store, &cs).expect("commit dual plugin");
    hub.publish(ExternalTextureId::new(50), make_cpu_bgra_quadrant_frame(64, 64, 1, 0, false));

    let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu");
    let (scene, reg) = backend.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
        .expect("render dual plugin");
    let mut buf = PixelBuffer::new(160, 160);
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    // Top-left (10,10) painted by BadgePaintSystem; (120,40) painted by TestExtSystem!
    assert_eq!(buf.get_rgb(10, 10), Some((250, 220, 10)), "paint() plugin must not be skipped");
    assert_rgb_close(buf.get_rgb(120, 40).expect("ext TR"), QUAD_TR, 4, "external texture painted");

    // Remove from hub -> next render sees `acquire_latest == None` and leaves background clear.
    let tex = ExternalTextureId::new(50);
    assert!(hub.remove(tex));
    let (scene, reg) = backend.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::rgb(5, 6, 7), Some((&store, reg)))
        .expect("render after remove");
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_eq!(buf.get_rgb(120, 40), Some((5, 6, 7)), "removed stream must not draw stale frame");

    // Non-Metal cache lifecycle verification: insert, evict_texture, and 2-frame sweep_unseen.
    let mut cache = ExternalTextureCache::new();
    let resolve_cpu = |c: &mut ExternalTextureCache, id: ExternalTextureId, seq: u64| {
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        return c.resolve_texture(id, make_cpu_bgra_quadrant_frame(8, 8, seq, 0, false), 0, true, false, None);
        #[cfg(not(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d")))]
        return c.resolve_texture(id, make_cpu_bgra_quadrant_frame(8, 8, seq, 0, false), 0, true, false);
    };
    cache.begin_frame();
    assert!(resolve_cpu(&mut cache, tex, 1).is_some());
    assert_eq!(cache.entries_len(), 1);
    assert!(cache.has_texture(tex));
    cache.evict_texture(tex);
    assert_eq!(cache.entries_len(), 0, "evict_texture must remove cached entry immediately");

    // Re-insert and verify 2-frame unseen sweep evicts the unrendered entry.
    cache.begin_frame();
    assert!(resolve_cpu(&mut cache, tex, 2).is_some());
    assert_eq!(cache.entries_len(), 1);
    cache.begin_frame();
    cache.sweep_unseen();
    assert_eq!(cache.entries_len(), 1, "1 unseen frame is tolerated");
    cache.begin_frame();
    cache.sweep_unseen();
    assert_eq!(cache.entries_len(), 0, "2 unseen frames must sweep cached entry");
}

#[test]
fn external_texture_combined_rotation_and_mirroring_and_lru_cap() {
    let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu");
    let mut buf = PixelBuffer::new(160, 160);

    // 90° CW (`mode = 2` -> `Some(1)`) + Always mirror (`mode = 2`):
    // Canvas applies scale(-1, 1) BEFORE rotate(+90°):
    //   source TL(Red, -,-) -> rot90 (+,-) -> mirror (-,-) => stays TL!
    //   source BL(Blue, -,+) -> rot90 (-,-) -> mirror (+,-) => lands at TR!
    //   source TR(Green, +,-) -> rot90 (+,+) -> mirror (-,+) => lands at BL!
    let (s90, b90, h90) = build_scene_with_ext_node_and_overlay(60, 2, 2, 2, 0.0);
    h90.publish(ExternalTextureId::new(60), make_cpu_bgra_quadrant_frame(64, 64, 1, 0, false));
    let (scene, reg) = b90.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&s90, reg)))
        .expect("render 90+mirror");
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_rgb_close(buf.get_rgb(40, 40).expect("90+m TL"), QUAD_TL, 4, "90°+mirror TL=Red");
    assert_rgb_close(buf.get_rgb(120, 40).expect("90+m TR"), QUAD_BL, 4, "90°+mirror TR=Blue");
    assert_rgb_close(buf.get_rgb(40, 120).expect("90+m BL"), QUAD_TR, 4, "90°+mirror BL=Green");

    // 270° CW (`mode = 4` -> `Some(3)`) + Always mirror (`mode = 2`):
    //   source BR(White, +,+) -> rot270 (+,-) -> mirror (-,-) => lands at TL!
    //   source TR(Green, +,-) -> rot270 (-,-) -> mirror (+,-) => lands at TR!
    //   source BL(Blue, -,+) -> rot270 (+,+) -> mirror (-,+) => lands at BL!
    let (s270, b270, h270) = build_scene_with_ext_node_and_overlay(61, 2, 2, 4, 0.0);
    h270.publish(ExternalTextureId::new(61), make_cpu_bgra_quadrant_frame(64, 64, 1, 0, false));
    let (scene, reg) = b270.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&s270, reg)))
        .expect("render 270+mirror");
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_rgb_close(buf.get_rgb(40, 40).expect("270+m TL"), QUAD_BR, 4, "270°+mirror TL=White");
    assert_rgb_close(buf.get_rgb(120, 40).expect("270+m TR"), QUAD_TR, 4, "270°+mirror TR=Green");
    assert_rgb_close(buf.get_rgb(40, 120).expect("270+m BL"), QUAD_BL, 4, "270°+mirror BL=Blue");

    // Verify true LRU eviction at MAX_EXTERNAL_TEXTURES = 32 (not FIFO!).
    let mut cache = ExternalTextureCache::new();
    cache.begin_frame();
    let resolve_cpu = |c: &mut ExternalTextureCache, id: ExternalTextureId, seq: u64| {
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        return c.resolve_texture(id, make_cpu_bgra_quadrant_frame(4, 4, seq, 0, false), 0, true, false, None);
        #[cfg(not(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d")))]
        return c.resolve_texture(id, make_cpu_bgra_quadrant_frame(4, 4, seq, 0, false), 0, true, false);
    };
    for i in 1..=32u64 {
        assert!(resolve_cpu(&mut cache, ExternalTextureId::new(i), 1).is_some());
    }
    assert_eq!(cache.entries_len(), 32);
    // Touch id=1 so id=2 becomes the least-recently-used entry.
    assert!(resolve_cpu(&mut cache, ExternalTextureId::new(1), 1).is_some());
    // Insert id=33 -> MUST evict id=2 (LRU), keeping id=1!
    assert!(resolve_cpu(&mut cache, ExternalTextureId::new(33), 1).is_some());
    assert_eq!(cache.entries_len(), 32);
    assert!(cache.has_texture(ExternalTextureId::new(1)), "recently touched id=1 must survive LRU eviction");
    assert!(!cache.has_texture(ExternalTextureId::new(2)), "least-recently-used id=2 must be evicted");
    assert!(cache.has_texture(ExternalTextureId::new(33)));
}

#[cfg(all(feature = "skia-metal", target_os = "macos"))]
mod metal_iosurface_tests {
    use std::ffi::c_void;
    use std::ptr;
    use std::sync::atomic::{fence, AtomicIsize, AtomicUsize, Ordering};
    use std::sync::Arc;

    use nativeview_abi::ColorRgba;
    use nativeview_resources::external_frame::{
        ExternalFrame, ExternalFrameLease, ExternalTextureId, FrameBackingKind, FrameColorRange,
        FrameColorSpace, FramePixelFormat, FrameTransfer, NvFramePlane, NvMappedPlane,
        NV_FRAME_FLAG_CPU_MAPPABLE, NV_FRAME_FLAG_GPU_BACKED, NV_VIDEO_FRAME_MAX_PLANES,
        NV_VIDEO_FRAME_VERSION,
    };

    use super::{
        assert_rgb_close, build_scene_with_ext_node_and_overlay, quadrant_rgb,
        rgb_to_rec601_full_yuv, QUAD_BL, QUAD_BR, QUAD_TL, QUAD_TR,
    };
    use crate::gpu::metal::MetalSwapchain;
    use crate::gpu::{
        CpuSkiaSurface, GpuBackendKind, GpuContextLossReason, GpuSurface, GpuSurfaceBackend,
        GpuSurfaceConfig,
    };
    use crate::PixelBuffer;

    const PIX_FMT_32_BGRA: u32 = u32::from_be_bytes(*b"BGRA");
    const PIX_FMT_420F: u32 = u32::from_be_bytes(*b"420f");
    const PIX_FMT_420V: u32 = u32::from_be_bytes(*b"420v");
    const PIX_FMT_X420: u32 = u32::from_be_bytes(*b"x420");
    const PIX_FMT_XF20: u32 = u32::from_be_bytes(*b"xf20");
    const IOSURFACE_LOCK_READ_ONLY: u32 = 1;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFBooleanTrue: *const c_void;
        static kCFTypeDictionaryKeyCallBacks: c_void;
        static kCFTypeDictionaryValueCallBacks: c_void;
        fn CFDictionaryCreate(
            allocator: *const c_void,
            keys: *const *const c_void,
            values: *const *const c_void,
            num_values: isize,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> *mut c_void;
        fn CFGetRetainCount(cf: *const c_void) -> isize;
        fn CFRetain(cf: *const c_void) -> *const c_void;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "CoreVideo", kind = "framework")]
    unsafe extern "C" {
        static kCVPixelBufferIOSurfacePropertiesKey: *const c_void;
        static kCVPixelBufferMetalCompatibilityKey: *const c_void;
        fn CVPixelBufferCreate(
            allocator: *const c_void,
            width: usize,
            height: usize,
            pixel_format_type: u32,
            pixel_buffer_attributes: *const c_void,
            pixel_buffer_out: *mut *mut c_void,
        ) -> i32;
        fn CVPixelBufferGetIOSurface(pixel_buffer: *mut c_void) -> *mut c_void;
    }

    #[link(name = "IOSurface", kind = "framework")]
    unsafe extern "C" {
        fn IOSurfaceLock(buffer: *mut c_void, options: u32, seed: *mut u32) -> i32;
        fn IOSurfaceUnlock(buffer: *mut c_void, options: u32, seed: *mut u32) -> i32;
        fn IOSurfaceGetBaseAddress(buffer: *mut c_void) -> *mut u8;
        fn IOSurfaceGetBytesPerRow(buffer: *mut c_void) -> usize;
        fn IOSurfaceGetHeight(buffer: *mut c_void) -> usize;
        fn IOSurfaceGetBaseAddressOfPlane(buffer: *mut c_void, plane: usize) -> *mut u8;
        fn IOSurfaceGetBytesPerRowOfPlane(buffer: *mut c_void, plane: usize) -> usize;
        fn IOSurfaceGetHeightOfPlane(buffer: *mut c_void, plane: usize) -> usize;
    }

    struct TrackedIosurfaceCtx {
        surface: *mut c_void,
        plane_count: u32,
        refs: AtomicUsize,
        live_counter: Arc<AtomicIsize>,
    }

    unsafe extern "C" fn iosurface_retain(ctx: *mut c_void) {
        // SAFETY: `ctx` is a live `Box::into_raw` pointer to `TrackedIosurfaceCtx`.
        let st = unsafe { &*(ctx as *const TrackedIosurfaceCtx) };
        st.refs.fetch_add(1, Ordering::Relaxed);
        st.live_counter.fetch_add(1, Ordering::Relaxed);
        // SAFETY: `st.surface` is a live `IOSurfaceRef`.
        unsafe { CFRetain(st.surface.cast()) };
    }

    unsafe extern "C" fn iosurface_release(ctx: *mut c_void) {
        // SAFETY: `ctx` is a live `Box::into_raw` pointer to `TrackedIosurfaceCtx`.
        let st = unsafe { &*(ctx as *const TrackedIosurfaceCtx) };
        st.live_counter.fetch_sub(1, Ordering::AcqRel);
        // SAFETY: paired with initial `CFRetain` or `iosurface_retain`.
        unsafe { CFRelease(st.surface.cast()) };
        if st.refs.fetch_sub(1, Ordering::Release) == 1 {
            fence(Ordering::Acquire);
            // SAFETY: last ref dropped; reclaim `TrackedIosurfaceCtx`.
            drop(unsafe { Box::from_raw(ctx as *mut TrackedIosurfaceCtx) });
        }
    }

    unsafe extern "C" fn iosurface_map_cpu(
        ctx: *mut c_void,
        out_planes: *mut NvMappedPlane,
        max_planes: u32,
        out_plane_count: *mut u32,
    ) -> bool {
        if ctx.is_null() || out_planes.is_null() || out_plane_count.is_null() {
            return false;
        }
        // SAFETY: `ctx` is a live `TrackedIosurfaceCtx`.
        let st = unsafe { &*(ctx as *const TrackedIosurfaceCtx) };
        // SAFETY: `st.surface` is a live `IOSurfaceRef`.
        if unsafe { IOSurfaceLock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) } != 0 {
            return false;
        }
        let count = st.plane_count.min(max_planes);
        for i in 0..count as usize {
            // SAFETY: `st.surface` is locked for read.
            let (base, stride, height) = unsafe {
                if st.plane_count == 1 {
                    (
                        IOSurfaceGetBaseAddress(st.surface),
                        IOSurfaceGetBytesPerRow(st.surface),
                        IOSurfaceGetHeight(st.surface),
                    )
                } else {
                    (
                        IOSurfaceGetBaseAddressOfPlane(st.surface, i),
                        IOSurfaceGetBytesPerRowOfPlane(st.surface, i),
                        IOSurfaceGetHeightOfPlane(st.surface, i),
                    )
                }
            };
            // SAFETY: caller provides `out_planes` with capacity `max_planes >= count`.
            unsafe {
                *out_planes.add(i) = NvMappedPlane {
                    data: base.cast_const(),
                    len: stride * height,
                    stride_bytes: stride as u32,
                    pixel_stride: if st.plane_count == 1 {
                        4
                    } else if i == 0 {
                        1
                    } else {
                        2
                    },
                    _pad: 0,
                };
            }
        }
        // SAFETY: caller provides valid `out_plane_count`.
        unsafe { *out_plane_count = count };
        true
    }

    unsafe extern "C" fn iosurface_unmap_cpu(ctx: *mut c_void) {
        if ctx.is_null() {
            return;
        }
        // SAFETY: paired 1-to-1 with `iosurface_map_cpu`.
        let st = unsafe { &*(ctx as *const TrackedIosurfaceCtx) };
        // SAFETY: `st.surface` was locked in `iosurface_map_cpu`.
        unsafe { IOSurfaceUnlock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) };
    }

    fn create_iosurface_quadrant_lease(
        w: u32,
        h: u32,
        pixel_format: FramePixelFormat,
        seq: u64,
        live_counter: Arc<AtomicIsize>,
    ) -> ExternalFrameLease {
        let cv_fmt = match pixel_format {
            FramePixelFormat::Bgra8 => PIX_FMT_32_BGRA,
            FramePixelFormat::Nv12 => PIX_FMT_420F,
            _ => unreachable!("only BGRA8 and NV12 supported in Metal IOSurface helper"),
        };
        // SAFETY: CoreFoundation dictionary creation with standard callbacks and CoreVideo keys.
        let (pb, iosurface) = unsafe {
            let empty_dict = CFDictionaryCreate(
                ptr::null(),
                ptr::null(),
                ptr::null(),
                0,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            );
            assert!(!empty_dict.is_null());
            let keys = [
                kCVPixelBufferIOSurfacePropertiesKey,
                kCVPixelBufferMetalCompatibilityKey,
            ];
            let vals = [empty_dict.cast_const(), kCFBooleanTrue];
            let attrs = CFDictionaryCreate(
                ptr::null(),
                keys.as_ptr(),
                vals.as_ptr(),
                2,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            );
            assert!(!attrs.is_null());
            let mut pb = ptr::null_mut();
            let status = CVPixelBufferCreate(
                ptr::null(),
                w as usize,
                h as usize,
                cv_fmt,
                attrs.cast_const(),
                &mut pb,
            );
            CFRelease(attrs.cast());
            CFRelease(empty_dict.cast());
            assert_eq!(status, 0, "CVPixelBufferCreate failed: {status}");
            assert!(!pb.is_null());
            let surface = CVPixelBufferGetIOSurface(pb);
            assert!(!surface.is_null(), "CVPixelBuffer must be IOSurface-backed");
            CFRetain(surface.cast());
            (pb, surface)
        };

        let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
        // SAFETY: lock real `IOSurface` for CPU write, populate quadrant pixels, then unlock.
        unsafe {
            assert_eq!(IOSurfaceLock(iosurface, 0, ptr::null_mut()), 0);
            match pixel_format {
                FramePixelFormat::Bgra8 => {
                    let base = IOSurfaceGetBaseAddress(iosurface);
                    let stride = IOSurfaceGetBytesPerRow(iosurface);
                    assert!(!base.is_null());
                    for y in 0..h as usize {
                        let row = std::slice::from_raw_parts_mut(base.add(y * stride), stride);
                        for x in 0..w as usize {
                            let (r, g, b) = quadrant_rgb(x as u32, y as u32, w, h);
                            let px = x * 4;
                            row[px] = b;
                            row[px + 1] = g;
                            row[px + 2] = r;
                            row[px + 3] = 255;
                        }
                    }
                    planes[0] = NvFramePlane {
                        offset: 0,
                        stride_bytes: stride as u32,
                        pixel_stride: 4,
                        _pad: 0,
                    };
                }
                FramePixelFormat::Nv12 => {
                    let y_base = IOSurfaceGetBaseAddressOfPlane(iosurface, 0);
                    let y_stride = IOSurfaceGetBytesPerRowOfPlane(iosurface, 0);
                    let uv_base = IOSurfaceGetBaseAddressOfPlane(iosurface, 1);
                    let uv_stride = IOSurfaceGetBytesPerRowOfPlane(iosurface, 1);
                    assert!(!y_base.is_null() && !uv_base.is_null());
                    for y in 0..h as usize {
                        let row = std::slice::from_raw_parts_mut(y_base.add(y * y_stride), y_stride);
                        for (x, slot) in row.iter_mut().enumerate().take(w as usize) {
                            let (r, g, b) = quadrant_rgb(x as u32, y as u32, w, h);
                            let (luma, _, _) = rgb_to_rec601_full_yuv(r, g, b);
                            *slot = luma;
                        }
                    }
                    let uv_h = (h as usize).div_ceil(2);
                    let uv_w = (w as usize).div_ceil(2);
                    for cy in 0..uv_h {
                        let row =
                            std::slice::from_raw_parts_mut(uv_base.add(cy * uv_stride), uv_stride);
                        for cx in 0..uv_w {
                            let (r, g, b) = quadrant_rgb((cx * 2) as u32, (cy * 2) as u32, w, h);
                            let (_, cb, cr) = rgb_to_rec601_full_yuv(r, g, b);
                            row[cx * 2] = cb;
                            row[cx * 2 + 1] = cr;
                        }
                    }
                    planes[0] = NvFramePlane {
                        offset: 0,
                        stride_bytes: y_stride as u32,
                        pixel_stride: 1,
                        _pad: 0,
                    };
                    planes[1] = NvFramePlane {
                        offset: 0,
                        stride_bytes: uv_stride as u32,
                        pixel_stride: 2,
                        _pad: 0,
                    };
                }
                _ => {}
            }
            assert_eq!(IOSurfaceUnlock(iosurface, 0, ptr::null_mut()), 0);
            // Release temporary CVPixelBuffer now that we hold our own retain on `iosurface`.
            CFRelease(pb.cast());
        }

        let plane_count = pixel_format.plane_count();
        live_counter.fetch_add(1, Ordering::Relaxed);
        let ctx = Box::into_raw(Box::new(TrackedIosurfaceCtx {
            surface: iosurface,
            plane_count: u32::from(plane_count),
            refs: AtomicUsize::new(1),
            live_counter,
        })) as *mut c_void;

        let frame = ExternalFrame {
            version: NV_VIDEO_FRAME_VERSION,
            plane_count,
            pixel_format: pixel_format as u8,
            color_space: if pixel_format == FramePixelFormat::Nv12 {
                FrameColorSpace::Rec601 as u8
            } else {
                FrameColorSpace::Srgb as u8
            },
            transfer: FrameTransfer::Srgb as u8,
            color_range: FrameColorRange::Full as u8,
            flags: NV_FRAME_FLAG_GPU_BACKED | NV_FRAME_FLAG_CPU_MAPPABLE,
            _pad0: 0,
            width: w,
            height: h,
            rotation_deg: 0,
            _pad1: 0,
            source_id: 1,
            timestamp_ns: seq * 16_666_667,
            frame_seq: seq,
            planes,
            backing_kind: FrameBackingKind::Iosurface as u8,
            _pad2: [0; 3],
            raw_handle: iosurface as usize as u64,
            aux_handle: 0,
            lease_ctx: ctx,
            retain_fn: Some(iosurface_retain),
            release_fn: Some(iosurface_release),
            map_cpu_fn: Some(iosurface_map_cpu),
            unmap_cpu_fn: Some(iosurface_unmap_cpu),
            _reserved_ptr: ptr::null_mut(),
        };
        // SAFETY: `frame` transfers one live retain on `TrackedIosurfaceCtx` + `iosurface`.
        unsafe { ExternalFrameLease::from_raw_owned(frame) }.expect("valid IOSurface lease")
    }

    fn metal_gpu_surface() -> GpuSurface {
        let surface = GpuSurface::new(GpuSurfaceConfig {
            width: 160,
            height: 160,
            scale_factor: 1.0,
            preferred_backend: GpuBackendKind::Metal,
            allow_cpu_fallback: false,
            ..Default::default()
        })
        .expect("live Metal offscreen GpuSurface");
        assert_eq!(surface.kind(), GpuBackendKind::Metal);
        surface
    }

    #[test]
    fn external_texture_metal_bgra8_and_nv12_iosurface_quadrants_clip_overlay_and_cpu_parity() {
        let live_refs = Arc::new(AtomicIsize::new(0));
        let clear = ColorRgba::rgb(12, 16, 24);
        let (store, backend, hub) = build_scene_with_ext_node_and_overlay(42, 2, 0, 0, 24.0);
        let tex_id = ExternalTextureId::new(42);

        for (seq, fmt, label) in [
            (1u64, FramePixelFormat::Bgra8, "Metal IOSurface BGRA8"),
            (2u64, FramePixelFormat::Nv12, "Metal IOSurface NV12"),
        ] {
            let lease = create_iosurface_quadrant_lease(160, 160, fmt, seq, Arc::clone(&live_refs));
            hub.publish(tex_id, lease);

            let mut gpu = metal_gpu_surface();
            let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu surface");
            let (scene, registry) = backend.scene_paint_parts();

            gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, registry)))
                .expect("Metal render");
            cpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, registry)))
                .expect("CPU render");

            assert_eq!(gpu.cache_stats().plugin_entries, 0, "{label}: no PluginPictureCache entry");
            assert_eq!(gpu.cache_stats().plugin_recordings, 0, "{label}: no plugin recording");

            let mut gpu_buf = PixelBuffer::new(160, 160);
            let mut cpu_buf = PixelBuffer::new(160, 160);
            gpu.copy_to_pixel_buffer(&mut gpu_buf).expect("Metal readback");
            cpu.copy_to_pixel_buffer(&mut cpu_buf).expect("CPU readback");

            assert_rgb_close(gpu_buf.get_rgb(40, 40).expect("TL"), QUAD_TL, 4, &format!("{label} TL"));
            assert_rgb_close(gpu_buf.get_rgb(120, 40).expect("TR"), QUAD_TR, 4, &format!("{label} TR"));
            assert_rgb_close(gpu_buf.get_rgb(40, 120).expect("BL"), QUAD_BL, 4, &format!("{label} BL"));
            assert_rgb_close(gpu_buf.get_rgb(150, 150).expect("BR"), QUAD_BR, 4, &format!("{label} BR"));

            // Rounded corner outside border_radius=24 must match clear color, not preview pixels.
            assert_eq!(gpu_buf.get_rgb(2, 2), Some((12, 16, 24)), "{label}: rounded corner");

            // Translucent badge overlay composited above the live external texture.
            let ov = gpu_buf.get_rgb(120, 120).expect("overlay");
            assert_rgb_close(ov, (120, 180, 220), 6, &format!("{label} overlay"));

            // CPU <-> Metal parity across all quadrants, corners, and overlay.
            for (x, y) in [(2, 2), (40, 40), (120, 40), (40, 120), (120, 120), (150, 150)] {
                assert_rgb_close(
                    gpu_buf.get_rgb(x, y).expect("gpu px"),
                    cpu_buf.get_rgb(x, y).expect("cpu px"),
                    4,
                    &format!("{label} CPU<->Metal parity at ({x},{y})"),
                );
            }

            // Drop GPU surface and clear hub; live IOSurface ref count must return to exact 0.
            drop(gpu);
            hub.clear();
            assert_eq!(
                live_refs.load(Ordering::Acquire),
                0,
                "{label}: zero leaked IOSurface refs after presenter drop"
            );
        }
    }

    #[test]
    fn external_texture_metal_context_loss_3_rounds_zero_leaked_leases() {
        let live_refs = Arc::new(AtomicIsize::new(0));
        let clear = ColorRgba::rgb(12, 16, 24);
        let cfg = GpuSurfaceConfig {
            width: 160,
            height: 160,
            scale_factor: 1.0,
            preferred_backend: GpuBackendKind::Metal,
            allow_cpu_fallback: false,
            ..Default::default()
        };
        let (store, backend, hub) = build_scene_with_ext_node_and_overlay(77, 2, 0, 0, 24.0);
        let tex_id = ExternalTextureId::new(77);

        let lease = create_iosurface_quadrant_lease(
            160,
            160,
            FramePixelFormat::Nv12,
            1,
            Arc::clone(&live_refs),
        );
        hub.publish(tex_id, lease);
        assert_eq!(live_refs.load(Ordering::Acquire), 1, "hub holds 1 lease");

        let (scene, registry) = backend.scene_paint_parts();

        let mut sw0 = MetalSwapchain::new_offscreen(cfg).expect("baseline MetalSwapchain");
        sw0.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, registry)))
            .expect("baseline Metal render");
        let mut baseline = PixelBuffer::new(160, 160);
        sw0.copy_to_pixel_buffer(&mut baseline).expect("baseline readback");
        assert!(
            live_refs.load(Ordering::Acquire) >= 2,
            "live GPU external texture cache must retain ExternalFrameLease"
        );

        let mut sw = sw0;
        for round in 1..=3 {
            // Abandon the live Ganesh DirectContext directly, then evict & abandon for loss.
            sw.inner_mut().direct_context_mut().abandon();
            assert!(sw.is_context_lost(), "round {round}: detect abandon");
            sw.evict_and_abandon_for_loss(GpuContextLossReason::ContextAbandoned);
            assert_eq!(
                live_refs.load(Ordering::Acquire),
                1,
                "round {round}: evict_and_abandon_for_loss must release GPU-held ExternalFrameLease immediately"
            );
            assert!(
                sw.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, registry)))
                    .is_err_and(|e| e.is_context_lost()),
                "round {round}: lost swapchain refuses render"
            );
            drop(sw);

            // Rebuild fresh Metal swapchain and re-render identical pixels.
            sw = MetalSwapchain::new_offscreen(cfg).expect("rebuilt MetalSwapchain");
            sw.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, registry)))
                .expect("post-recovery Metal render");
            let mut recovered = PixelBuffer::new(160, 160);
            sw.copy_to_pixel_buffer(&mut recovered).expect("post-recovery readback");
            assert_eq!(
                recovered.pixels(),
                baseline.pixels(),
                "round {round}: post-recovery pixels must match baseline identically"
            );
        }

        drop(sw);
        hub.clear();
        assert_eq!(
            live_refs.load(Ordering::Acquire),
            0,
            "all ExternalFrameLease refs must balance to exact 0 after 3 recovery rounds"
        );
    }

    fn create_cv_pixel_buffer_quadrant_lease(
        w: u32,
        h: u32,
        pixel_format: FramePixelFormat,
        color_space: FrameColorSpace,
        color_range: FrameColorRange,
        seq: u64,
        live_counter: Arc<AtomicIsize>,
    ) -> ExternalFrameLease {
        let cv_fmt = match (pixel_format, color_range) {
            (FramePixelFormat::Bgra8, _) => PIX_FMT_32_BGRA,
            (FramePixelFormat::Nv12, FrameColorRange::Video) => PIX_FMT_420V,
            (FramePixelFormat::Nv12, _) => PIX_FMT_420F,
            _ => unreachable!("BGRA8 or NV12"),
        };
        // SAFETY: CoreFoundation + CoreVideo allocate a real Metal-compatible CVPixelBuffer.
        let (pb, iosurface) = unsafe {
            let empty_dict = CFDictionaryCreate(
                ptr::null(),
                ptr::null(),
                ptr::null(),
                0,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            );
            let keys = [
                kCVPixelBufferIOSurfacePropertiesKey,
                kCVPixelBufferMetalCompatibilityKey,
            ];
            let vals = [empty_dict.cast_const(), kCFBooleanTrue];
            let attrs = CFDictionaryCreate(
                ptr::null(),
                keys.as_ptr(),
                vals.as_ptr(),
                2,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            );
            let mut pb = ptr::null_mut();
            let status = CVPixelBufferCreate(
                ptr::null(),
                w as usize,
                h as usize,
                cv_fmt,
                attrs.cast_const(),
                &mut pb,
            );
            CFRelease(attrs.cast());
            CFRelease(empty_dict.cast());
            assert_eq!(status, 0);
            let surface = CVPixelBufferGetIOSurface(pb);
            assert!(!surface.is_null());
            (pb, surface)
        };

        let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
        // SAFETY: populate pixels via IOSurface backing of `pb`.
        unsafe {
            assert_eq!(IOSurfaceLock(iosurface, 0, ptr::null_mut()), 0);
            match pixel_format {
                FramePixelFormat::Bgra8 => {
                    let base = IOSurfaceGetBaseAddress(iosurface);
                    let stride = IOSurfaceGetBytesPerRow(iosurface);
                    for y in 0..h as usize {
                        let row = std::slice::from_raw_parts_mut(base.add(y * stride), stride);
                        for x in 0..w as usize {
                            let (r, g, b) = quadrant_rgb(x as u32, y as u32, w, h);
                            let px = x * 4;
                            row[px] = b;
                            row[px + 1] = g;
                            row[px + 2] = r;
                            row[px + 3] = 255;
                        }
                    }
                    planes[0] = NvFramePlane { offset: 0, stride_bytes: stride as u32, pixel_stride: 4, _pad: 0 };
                }
                FramePixelFormat::Nv12 => {
                    let y_base = IOSurfaceGetBaseAddressOfPlane(iosurface, 0);
                    let y_stride = IOSurfaceGetBytesPerRowOfPlane(iosurface, 0);
                    let uv_base = IOSurfaceGetBaseAddressOfPlane(iosurface, 1);
                    let uv_stride = IOSurfaceGetBytesPerRowOfPlane(iosurface, 1);
                    let conv = if color_space == FrameColorSpace::Rec709
                        && color_range == FrameColorRange::Video
                    {
                        super::rgb_to_rec709_limited_yuv
                    } else {
                        rgb_to_rec601_full_yuv
                    };
                    for y in 0..h as usize {
                        let row = std::slice::from_raw_parts_mut(y_base.add(y * y_stride), y_stride);
                        for (x, slot) in row.iter_mut().enumerate().take(w as usize) {
                            let (r, g, b) = quadrant_rgb(x as u32, y as u32, w, h);
                            *slot = conv(r, g, b).0;
                        }
                    }
                    for cy in 0..(h as usize).div_ceil(2) {
                        let row = std::slice::from_raw_parts_mut(uv_base.add(cy * uv_stride), uv_stride);
                        for cx in 0..(w as usize).div_ceil(2) {
                            let (r, g, b) = quadrant_rgb((cx * 2) as u32, (cy * 2) as u32, w, h);
                            let (_, cb, cr) = conv(r, g, b);
                            row[cx * 2] = cb;
                            row[cx * 2 + 1] = cr;
                        }
                    }
                    planes[0] = NvFramePlane { offset: 0, stride_bytes: y_stride as u32, pixel_stride: 1, _pad: 0 };
                    planes[1] = NvFramePlane { offset: 0, stride_bytes: uv_stride as u32, pixel_stride: 2, _pad: 0 };
                }
                _ => {}
            }
            assert_eq!(IOSurfaceUnlock(iosurface, 0, ptr::null_mut()), 0);
        }

        // Reuse TrackedIosurfaceCtx by retaining `pb` via CFRetain/CFRelease on `surface` slot
        // and mapping CPU via `iosurface` (`pb` stays alive via `CFRetain` until release!).
        struct TrackedCvPbCtx {
            pb: *mut c_void,
            surface: *mut c_void,
            plane_count: u32,
            refs: AtomicUsize,
            live_counter: Arc<AtomicIsize>,
        }
        unsafe extern "C" fn cvpb_retain(ctx: *mut c_void) {
            // SAFETY: `ctx` is a live `Box::into_raw` pointer to `TrackedCvPbCtx`.
            let st = unsafe { &*(ctx as *const TrackedCvPbCtx) };
            st.refs.fetch_add(1, Ordering::Relaxed);
            st.live_counter.fetch_add(1, Ordering::Relaxed);
            // SAFETY: `st.pb` is a live `CVPixelBufferRef`.
            unsafe { CFRetain(st.pb.cast()) };
        }
        unsafe extern "C" fn cvpb_release(ctx: *mut c_void) {
            // SAFETY: `ctx` is a live `Box::into_raw` pointer to `TrackedCvPbCtx`.
            let st = unsafe { &*(ctx as *const TrackedCvPbCtx) };
            st.live_counter.fetch_sub(1, Ordering::AcqRel);
            // SAFETY: paired with initial creation or `cvpb_retain`.
            unsafe { CFRelease(st.pb.cast()) };
            if st.refs.fetch_sub(1, Ordering::Release) == 1 {
                fence(Ordering::Acquire);
                // SAFETY: last reference dropped; reclaim `TrackedCvPbCtx`.
                drop(unsafe { Box::from_raw(ctx as *mut TrackedCvPbCtx) });
            }
        }
        unsafe extern "C" fn cvpb_map_cpu(
            ctx: *mut c_void,
            out_planes: *mut NvMappedPlane,
            max_planes: u32,
            out_plane_count: *mut u32,
        ) -> bool {
            // SAFETY: `ctx` is a live `TrackedCvPbCtx`.
            let st = unsafe { &*(ctx as *const TrackedCvPbCtx) };
            // SAFETY: `st.surface` is the backing `IOSurfaceRef` kept alive by `st.pb`.
            if unsafe { IOSurfaceLock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) } != 0 {
                return false;
            }
            let count = st.plane_count.min(max_planes);
            for i in 0..count as usize {
                // SAFETY: `st.surface` is locked read-only above.
                let (base, stride, height) = unsafe {
                    if st.plane_count == 1 {
                        (
                            IOSurfaceGetBaseAddress(st.surface),
                            IOSurfaceGetBytesPerRow(st.surface),
                            IOSurfaceGetHeight(st.surface),
                        )
                    } else {
                        (
                            IOSurfaceGetBaseAddressOfPlane(st.surface, i),
                            IOSurfaceGetBytesPerRowOfPlane(st.surface, i),
                            IOSurfaceGetHeightOfPlane(st.surface, i),
                        )
                    }
                };
                // SAFETY: caller provides `out_planes` with capacity `max_planes >= count`.
                unsafe {
                    *out_planes.add(i) = NvMappedPlane {
                        data: base.cast_const(),
                        len: stride * height,
                        stride_bytes: stride as u32,
                        pixel_stride: if st.plane_count == 1 { 4 } else if i == 0 { 1 } else { 2 },
                        _pad: 0,
                    };
                }
            }
            // SAFETY: caller provides valid writable `out_plane_count`.
            unsafe { *out_plane_count = count };
            true
        }
        unsafe extern "C" fn cvpb_unmap_cpu(ctx: *mut c_void) {
            // SAFETY: `ctx` is a live `TrackedCvPbCtx`.
            let st = unsafe { &*(ctx as *const TrackedCvPbCtx) };
            // SAFETY: paired 1-to-1 with `cvpb_map_cpu`.
            unsafe { IOSurfaceUnlock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) };
        }

        let plane_count = pixel_format.plane_count();
        live_counter.fetch_add(1, Ordering::Relaxed);
        let ctx = Box::into_raw(Box::new(TrackedCvPbCtx {
            pb,
            surface: iosurface,
            plane_count: u32::from(plane_count),
            refs: AtomicUsize::new(1),
            live_counter,
        })) as *mut c_void;

        let frame = ExternalFrame {
            version: NV_VIDEO_FRAME_VERSION,
            plane_count,
            pixel_format: pixel_format as u8,
            color_space: color_space as u8,
            transfer: FrameTransfer::Srgb as u8,
            color_range: color_range as u8,
            flags: NV_FRAME_FLAG_GPU_BACKED | NV_FRAME_FLAG_CPU_MAPPABLE,
            _pad0: 0,
            width: w,
            height: h,
            rotation_deg: 0,
            _pad1: 0,
            source_id: 1,
            timestamp_ns: seq * 16_666_667,
            frame_seq: seq,
            planes,
            backing_kind: FrameBackingKind::CvPixelBuffer as u8,
            _pad2: [0; 3],
            raw_handle: pb as usize as u64,
            aux_handle: 0,
            lease_ctx: ctx,
            retain_fn: Some(cvpb_retain),
            release_fn: Some(cvpb_release),
            map_cpu_fn: Some(cvpb_map_cpu),
            unmap_cpu_fn: Some(cvpb_unmap_cpu),
            _reserved_ptr: ptr::null_mut(),
        };
        // SAFETY: `frame` transfers one live retain on `TrackedCvPbCtx` + `CVPixelBufferRef`.
        unsafe { ExternalFrameLease::from_raw_owned(frame) }.expect("valid CVPixelBuffer lease")
    }

    #[test]
    fn external_texture_metal_cvpixelbuffer_rec709_limited_and_stale_lease_eviction() {
        let live_refs = Arc::new(AtomicIsize::new(0));
        let clear = ColorRgba::rgb(12, 16, 24);
        let (mut store, mut backend, hub) = build_scene_with_ext_node_and_overlay(88, 2, 0, 0, 20.0);
        let tex_id = ExternalTextureId::new(88);

        // 1. Direct `FrameBackingKind::CvPixelBuffer` + Rec.709 video-range NV12 Metal <-> CPU parity.
        let lease = create_cv_pixel_buffer_quadrant_lease(
            160,
            160,
            FramePixelFormat::Nv12,
            FrameColorSpace::Rec709,
            FrameColorRange::Video,
            1,
            Arc::clone(&live_refs),
        );
        hub.publish(tex_id, lease);
        assert_eq!(live_refs.load(Ordering::Acquire), 1);

        let mut gpu = metal_gpu_surface();
        let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu");
        let (scene, reg) = backend.scene_paint_parts();
        gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg)))
            .expect("Metal CVPixelBuffer render");
        cpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg)))
            .expect("CPU CVPixelBuffer render");

        assert_eq!(
            live_refs.load(Ordering::Acquire),
            2,
            "Metal GPU cache must retain CVPixelBuffer lease"
        );

        let mut gpu_buf = PixelBuffer::new(160, 160);
        let mut cpu_buf = PixelBuffer::new(160, 160);
        gpu.copy_to_pixel_buffer(&mut gpu_buf).expect("Metal readback");
        cpu.copy_to_pixel_buffer(&mut cpu_buf).expect("CPU readback");
        assert_rgb_close(gpu_buf.get_rgb(40, 40).expect("TL"), QUAD_TL, 5, "CVPB Rec.709 TL");
        assert_rgb_close(gpu_buf.get_rgb(120, 40).expect("TR"), QUAD_TR, 5, "CVPB Rec.709 TR");
        assert_rgb_close(gpu_buf.get_rgb(40, 120).expect("BL"), QUAD_BL, 5, "CVPB Rec.709 BL");
        for (x, y) in [(40, 40), (120, 40), (40, 120), (150, 150)] {
            assert_rgb_close(
                gpu_buf.get_rgb(x, y).expect("gpu"),
                cpu_buf.get_rgb(x, y).expect("cpu"),
                5,
                &format!("CVPB Rec.709 CPU<->Metal parity ({x},{y})"),
            );
        }

        // 2. Removing the stream from the hub MUST evict the GPU-held lease immediately on next frame.
        assert!(hub.remove(tex_id));
        assert_eq!(live_refs.load(Ordering::Acquire), 1, "only GPU cache holds lease before frame");
        gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg)))
            .expect("Metal render after hub.remove");
        assert_eq!(
            live_refs.load(Ordering::Acquire),
            0,
            "stale Metal lease must be evicted to exact 0 refs when acquire_latest returns None"
        );

        // 3. Re-publish, render, then unmount the preview node -> 2-frame unseen sweep evicts lease to 0!
        let lease2 = create_cv_pixel_buffer_quadrant_lease(
            160,
            160,
            FramePixelFormat::Bgra8,
            FrameColorSpace::Srgb,
            FrameColorRange::Full,
            2,
            Arc::clone(&live_refs),
        );
        hub.publish(tex_id, lease2);
        gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg)))
            .expect("Metal BGRA8 CVPB render");
        assert_eq!(live_refs.load(Ordering::Acquire), 2);
        assert!(hub.remove(tex_id));
        assert_eq!(live_refs.load(Ordering::Acquire), 1);

        // Unmount preview node so draw_plugin_op is no longer called for it at all.
        let mut tx = store.tx();
        tx.set_children(nativeview_store::NodeId::ROOT, &[]);
        let mut cs = nativeview_store::ChangeSet::default();
        tx.commit_into(&mut cs);
        use nativeview_engine::StoreBackend;
        backend.commit(&store, &cs).expect("commit unmount");
        let (scene2, reg2) = backend.scene_paint_parts();
        // Frame +1 (1 unseen frame): tolerated.
        gpu.render_scene_cached_with_plugins(scene2, 1.0, clear, Some((&store, reg2)))
            .expect("unseen frame 1");
        assert_eq!(live_refs.load(Ordering::Acquire), 1);
        // Frame +2 (2 unseen frames): swept immediately!
        gpu.render_scene_cached_with_plugins(scene2, 1.0, clear, Some((&store, reg2)))
            .expect("unseen frame 2");
        assert_eq!(
            live_refs.load(Ordering::Acquire),
            0,
            "unmounted node lease must be swept after 2 unseen frames (exact 0 leaked refs)"
        );
        drop(gpu);
    }

    #[test]
    fn external_texture_metal_async_retirement_ring_retains_until_ticket_completes() {
        let live_refs = Arc::new(AtomicIsize::new(0));
        let cfg = GpuSurfaceConfig {
            width: 160,
            height: 160,
            scale_factor: 1.0,
            preferred_backend: GpuBackendKind::Metal,
            allow_cpu_fallback: false,
            ..Default::default()
        };
        let mut sw = MetalSwapchain::new_offscreen(cfg).expect("MetalSwapchain");
        let tex_id = ExternalTextureId::new(91);
        let l1 = create_iosurface_quadrant_lease(160, 160, FramePixelFormat::Nv12, 1, Arc::clone(&live_refs));
        let l2 = create_iosurface_quadrant_lease(160, 160, FramePixelFormat::Nv12, 2, Arc::clone(&live_refs));
        assert_eq!(live_refs.load(Ordering::Acquire), 2);

        // Simulate async WindowLayer ticket 1 in flight (completed_ticket = 0).
        {
            let mut caches = sw.renderer.caches.borrow_mut();
            caches.external_textures.sync_gpu_frame(1, 0);
            caches.external_textures.begin_frame();
            let dc = sw.inner.direct_context_mut();
            let tag = caches.sync_gpu_context(Some(dc));
            assert!(caches.external_textures.resolve_texture(tex_id, l1, tag, true, false, Some(dc)).is_some());
            assert_eq!(caches.external_textures.retired_len(), 0);
        }
        // Frame 2 replaces `l1` with `l2` while ticket 1 is STILL in flight (`completed = 0`).
        {
            let mut caches = sw.renderer.caches.borrow_mut();
            caches.external_textures.sync_gpu_frame(2, 0);
            caches.external_textures.begin_frame();
            let dc = sw.inner.direct_context_mut();
            let tag = caches.sync_gpu_context(Some(dc));
            assert!(caches.external_textures.resolve_texture(tex_id, l2, tag, true, false, Some(dc)).is_some());
            assert_eq!(
                caches.external_textures.retired_len(),
                1,
                "replaced frame from in-flight ticket 1 must remain in retirement ring"
            );
        }
        // Both l1 (in retired) and l2 (active) must still be alive!
        assert_eq!(live_refs.load(Ordering::Acquire), 2);

        // Once GPU completes ticket 1, `finish_gpu_frame(1)` releases l1.
        sw.renderer.caches.borrow_mut().external_textures.finish_gpu_frame(1);
        assert_eq!(sw.renderer.caches.borrow().external_textures.retired_len(), 0);
        assert_eq!(live_refs.load(Ordering::Acquire), 1, "ticket 1 lease must be released");

        drop(sw);
        assert_eq!(live_refs.load(Ordering::Acquire), 0, "all leases released on drop");
    }

    #[test]
    fn external_texture_metal_cvpixelbuffer_dimension_mismatch_falls_back_to_cpu() {
        let live_refs = Arc::new(AtomicIsize::new(0));
        // Real 64x64 BGRA8 CVPixelBuffer, but declare `width=32, height=32` on ExternalFrame so
        // `import_metal_frame` rejects the dimension mismatch and falls back cleanly to CPU.
        let base_lease = create_cv_pixel_buffer_quadrant_lease(
            64,
            64,
            FramePixelFormat::Bgra8,
            FrameColorSpace::Srgb,
            FrameColorRange::Full,
            1,
            Arc::clone(&live_refs),
        );
        let mut bad_frame = *base_lease.frame();
        bad_frame.width = 32;
        bad_frame.height = 32;
        // Retain via the base lease's retain_fn so ownership is balanced cleanly.
        if let Some(retain) = bad_frame.retain_fn {
            // SAFETY: `bad_frame.lease_ctx` is live while `base_lease` is alive.
            unsafe { retain(bad_frame.lease_ctx) };
        }
        // SAFETY: paired retain above transfers one owned lease reference.
        let mismatched = unsafe { ExternalFrameLease::from_raw_owned(bad_frame) }
            .expect("structurally valid mismatched lease");
        drop(base_lease);

        let (store, backend, hub) = build_scene_with_ext_node_and_overlay(95, 2, 0, 0, 0.0);
        hub.publish(ExternalTextureId::new(95), mismatched);

        let mut gpu = metal_gpu_surface();
        let (scene, reg) = backend.scene_paint_parts();
        gpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
            .expect("Metal render falls back cleanly to CPU on CVPixelBuffer dimension mismatch");
        // CPU fallback copies pixels and releases its temporary lease immediately, so ONLY the hub
        // holds a reference (`live_refs == 1`, NOT 2 as on GPU zero-copy import).
        assert_eq!(
            live_refs.load(Ordering::Acquire),
            1,
            "dimension-mismatched CVPixelBuffer must fall back to CPU without GPU lease retention"
        );
        let mut buf = PixelBuffer::new(160, 160);
        gpu.copy_to_pixel_buffer(&mut buf).expect("readback");
        // Top-left 32x32 of the 64x64 quadrant image is entirely QUAD_TL (Red), so stretched to
        // 160x160 BOTH (40,40) AND (120,40) MUST be QUAD_TL (whereas full 64x64 would have QUAD_TR at (120,40)).
        assert_rgb_close(buf.get_rgb(40, 40).expect("fallback TL"), QUAD_TL, 4, "CPU fallback TL");
        assert_rgb_close(buf.get_rgb(120, 40).expect("fallback TR"), QUAD_TL, 4, "CPU fallback discriminating TR");

        drop(gpu);
        hub.clear();
        assert_eq!(live_refs.load(Ordering::Acquire), 0, "zero leaked refs after mismatch fallback");
    }

    #[test]
    fn external_texture_metal_cvpixelbuffer_fourcc_mismatch_falls_back_to_cpu() {
        let live_refs = Arc::new(AtomicIsize::new(0));
        // Real BGRA CVPixelBuffer, misdeclared as FramePixelFormat::Rgba8 (FourCC mismatch!).
        let base_lease = create_cv_pixel_buffer_quadrant_lease(
            64,
            64,
            FramePixelFormat::Bgra8,
            FrameColorSpace::Srgb,
            FrameColorRange::Full,
            1,
            Arc::clone(&live_refs),
        );
        let mut bad_frame = *base_lease.frame();
        bad_frame.pixel_format = FramePixelFormat::Rgba8 as u8;
        if let Some(retain) = bad_frame.retain_fn {
            // SAFETY: `bad_frame.lease_ctx` is live while `base_lease` is alive.
            unsafe { retain(bad_frame.lease_ctx) };
        }
        // SAFETY: paired retain above transfers one owned lease reference.
        let mismatched = unsafe { ExternalFrameLease::from_raw_owned(bad_frame) }
            .expect("valid Rgba8-declared lease");
        drop(base_lease);

        let (store, backend, hub) = build_scene_with_ext_node_and_overlay(96, 2, 0, 0, 0.0);
        hub.publish(ExternalTextureId::new(96), mismatched);

        let mut gpu = metal_gpu_surface();
        let (scene, reg) = backend.scene_paint_parts();
        gpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
            .expect("FourCC mismatch must fall back cleanly to CPU");
        assert_eq!(
            live_refs.load(Ordering::Acquire),
            1,
            "FourCC-mismatched CVPixelBuffer must NOT be retained by Metal zero-copy cache"
        );
        let mut buf = PixelBuffer::new(160, 160);
        gpu.copy_to_pixel_buffer(&mut buf).expect("readback");
        // BGRA bytes interpreted as RGBA swaps R<->B, so QUAD_TL(230,35,35) renders as (35,35,230).
        assert_rgb_close(buf.get_rgb(40, 40).expect("cpu rgba fallback"), (35, 35, 230), 4, "FourCC CPU fallback");

        drop(gpu);
        hub.clear();
        assert_eq!(live_refs.load(Ordering::Acquire), 0);
    }

    #[test]
    fn external_texture_metal_odd_3x3_nv12_iosurface_and_cvpb() {
        let live_refs = Arc::new(AtomicIsize::new(0));
        let (store, backend, hub) = build_scene_with_ext_node_and_overlay(97, 2, 0, 0, 0.0);
        let tex_id = ExternalTextureId::new(97);
        let (scene, reg) = backend.scene_paint_parts();

        for use_cvpb in [false, true] {
            let (label, lease) = if use_cvpb {
                (
                    "CVPixelBuffer 3x3 NV12",
                    create_cv_pixel_buffer_quadrant_lease(
                        3, 3, FramePixelFormat::Nv12, FrameColorSpace::Rec601, FrameColorRange::Full, 2,
                        Arc::clone(&live_refs),
                    ),
                )
            } else {
                (
                    "IOSurface 3x3 NV12",
                    create_iosurface_quadrant_lease(3, 3, FramePixelFormat::Nv12, 1, Arc::clone(&live_refs)),
                )
            };
            hub.publish(tex_id, lease);
            let mut gpu = metal_gpu_surface();
            gpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
                .expect("3x3 Metal NV12 render");
            let mut buf = PixelBuffer::new(160, 160);
            gpu.copy_to_pixel_buffer(&mut buf).expect("readback");
            assert_rgb_close(buf.get_rgb(10, 10).expect("TL"), QUAD_TL, 12, &format!("{label} TL"));
            assert_rgb_close(buf.get_rgb(150, 150).expect("BR"), QUAD_BR, 12, &format!("{label} BR"));
            drop(gpu);
            hub.clear();
            assert_eq!(live_refs.load(Ordering::Acquire), 0, "{label}: zero leaked refs");
        }
    }

    #[test]
    fn external_texture_metal_push_completion_prevents_backpressure_gate_deadlock() {
        use nativeview_resources::external_frame::{FrameBackpressureGate, OwnedFramePermit};
        use std::time::{Duration, Instant};

        struct GatedIosurfaceCtx {
            surface: *mut c_void,
            refs: AtomicUsize,
            live_counter: Arc<AtomicIsize>,
            _permit: OwnedFramePermit,
        }
        unsafe extern "C" fn gated_retain(ctx: *mut c_void) {
            // SAFETY: `ctx` is a live `GatedIosurfaceCtx`.
            let st = unsafe { &*(ctx as *const GatedIosurfaceCtx) };
            st.refs.fetch_add(1, Ordering::Relaxed);
            st.live_counter.fetch_add(1, Ordering::Relaxed);
            // SAFETY: `st.surface` is a live `IOSurfaceRef`.
            unsafe { CFRetain(st.surface.cast()) };
        }
        unsafe extern "C" fn gated_release(ctx: *mut c_void) {
            // SAFETY: `ctx` is a live `GatedIosurfaceCtx`.
            let st = unsafe { &*(ctx as *const GatedIosurfaceCtx) };
            st.live_counter.fetch_sub(1, Ordering::AcqRel);
            // SAFETY: paired with initial creation or `gated_retain`.
            unsafe { CFRelease(st.surface.cast()) };
            if st.refs.fetch_sub(1, Ordering::Release) == 1 {
                fence(Ordering::Acquire);
                // SAFETY: last ref dropped; dropping `GatedIosurfaceCtx` releases `OwnedFramePermit`.
                drop(unsafe { Box::from_raw(ctx as *mut GatedIosurfaceCtx) });
            }
        }

        let gate = Arc::new(FrameBackpressureGate::new(3));
        let live_refs = Arc::new(AtomicIsize::new(0));
        let make_gated_lease = |seq: u64, permit: OwnedFramePermit| -> ExternalFrameLease {
            let base = create_iosurface_quadrant_lease(
                64, 64, FramePixelFormat::Nv12, seq, Arc::new(AtomicIsize::new(0)),
            );
            let mut frame = *base.frame();
            let surf = frame.raw_handle as usize as *mut c_void;
            // SAFETY: retain `IOSurfaceRef` for `GatedIosurfaceCtx` before dropping `base`.
            unsafe { CFRetain(surf.cast()) };
            live_refs.fetch_add(1, Ordering::Relaxed);
            let ctx = Box::into_raw(Box::new(GatedIosurfaceCtx {
                surface: surf,
                refs: AtomicUsize::new(1),
                live_counter: Arc::clone(&live_refs),
                _permit: permit,
            })) as *mut c_void;
            frame.flags = NV_FRAME_FLAG_GPU_BACKED;
            frame.lease_ctx = ctx;
            frame.retain_fn = Some(gated_retain);
            frame.release_fn = Some(gated_release);
            frame.map_cpu_fn = None;
            frame.unmap_cpu_fn = None;
            drop(base);
            // SAFETY: transfers 1 live ref on `GatedIosurfaceCtx` + `IOSurfaceRef`.
            unsafe { ExternalFrameLease::from_raw_owned(frame) }.expect("valid gated lease")
        };

        let cfg = GpuSurfaceConfig {
            width: 64,
            height: 64,
            scale_factor: 1.0,
            preferred_backend: GpuBackendKind::Metal,
            allow_cpu_fallback: false,
            ..Default::default()
        };
        let mut sw = MetalSwapchain::new_offscreen(cfg).expect("MetalSwapchain");
        let tex_id = ExternalTextureId::new(98);

        // 3-frame async burst saturating `FrameBackpressureGate::new(3)` with ZERO UI polling!
        for seq in 1..=3u64 {
            let permit = gate.try_acquire_owned().expect("permit available for burst frame");
            let lease = make_gated_lease(seq, permit);
            let retired_batch = {
                let mut caches = sw.renderer.caches.borrow_mut();
                caches.external_textures.sync_gpu_frame(seq, 0);
                caches.external_textures.begin_frame();
                let dc = sw.inner.direct_context_mut();
                let tag = caches.sync_gpu_context(Some(dc));
                assert!(caches.external_textures.resolve_texture(tex_id, lease, tag, true, false, Some(dc)).is_some());
                caches.external_textures.drain_retired_for_commit()
            };
            // Push retired leases onto a real committed MTLCommandBuffer completion handler.
            sw.inner
                .commit_retired_on_gpu_for_test(retired_batch)
                .expect("commit Metal completion handler");
        }

        // Do NOT call any poll / render / finish_gpu_frame method on `sw`!
        // Metal's `addCompletedHandler` thread MUST release frames 1 & 2 asynchronously so frame 4
        // acquires a permit without deadlock.
        let deadline = Instant::now() + Duration::from_secs(3);
        let permit4 = loop {
            if let Some(p) = gate.try_acquire_owned() {
                break p;
            }
            assert!(
                Instant::now() < deadline,
                "FrameBackpressureGate deadlocked: Metal addCompletedHandler failed to release retired leases (in_flight={}, live_refs={})",
                gate.in_flight(),
                live_refs.load(Ordering::Acquire),
            );
            std::thread::sleep(Duration::from_millis(2));
        };
        drop(permit4);
        // Wait briefly for both retired frames (1 and 2) to complete -> only active frame 3 remains!
        let deadline2 = Instant::now() + Duration::from_secs(3);
        while live_refs.load(Ordering::Acquire) > 1 && Instant::now() < deadline2 {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(
            live_refs.load(Ordering::Acquire),
            1,
            "frames 1 & 2 must be dropped by Metal addCompletedHandler with only active frame 3 remaining"
        );
        assert_eq!(gate.in_flight(), 1);

        drop(sw);
        assert_eq!(live_refs.load(Ordering::Acquire), 0);
        assert_eq!(gate.in_flight(), 0);
    }

    fn rgb_to_p010_samples(
        r: u8,
        g: u8,
        b: u8,
        cs: FrameColorSpace,
        range: FrameColorRange,
    ) -> (u16, u16, u16) {
        let (rf, gf, bf) = (f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0);
        let (kr, kb) = match cs {
            FrameColorSpace::Rec709 => (0.2126, 0.0722),
            FrameColorSpace::Bt2020 => (0.2627, 0.0593),
            _ => (0.299, 0.114),
        };
        let kg = 1.0 - kr - kb;
        let y = kr * rf + kg * gf + kb * bf;
        let cb = (bf - y) / (2.0 * (1.0 - kb));
        let cr = (rf - y) / (2.0 * (1.0 - kr));
        let (y10, cb10, cr10) = if range == FrameColorRange::Full {
            (
                (y * 1023.0).round().clamp(0.0, 1023.0) as u16,
                (512.0 + cb * 1023.0).round().clamp(0.0, 1023.0) as u16,
                (512.0 + cr * 1023.0).round().clamp(0.0, 1023.0) as u16,
            )
        } else {
            (
                (64.0 + y * 876.0).round().clamp(64.0, 940.0) as u16,
                (512.0 + cb * 896.0).round().clamp(64.0, 960.0) as u16,
                (512.0 + cr * 896.0).round().clamp(64.0, 960.0) as u16,
            )
        };
        (y10 << 6, cb10 << 6, cr10 << 6)
    }

    #[test]
    fn external_texture_metal_p010_zero_copy_parity_and_exact_cf_retain_teardown() {
        let live_refs = Arc::new(AtomicIsize::new(0));
        let clear = ColorRgba::rgb(12, 16, 24);
        let (store, backend, hub) = build_scene_with_ext_node_and_overlay(99, 2, 0, 0, 20.0);
        let tex_id = ExternalTextureId::new(99);
        let (scene, reg) = backend.scene_paint_parts();

        for (seq, cs, range, cv_fmt, label) in [
            (1u64, FrameColorSpace::Bt2020, FrameColorRange::Video, PIX_FMT_X420, "P010 BT2020 Video"),
            (2u64, FrameColorSpace::Bt2020, FrameColorRange::Full, PIX_FMT_XF20, "P010 BT2020 Full"),
            (3u64, FrameColorSpace::Rec709, FrameColorRange::Video, PIX_FMT_X420, "P010 Rec709 Video"),
        ] {
            let (w, h) = (160u32, 160u32);
            // SAFETY: allocate real Metal-compatible 10-bit P010 CVPixelBuffer ('x420'/'xf20').
            let (pb, iosurface) = unsafe {
                let empty_dict = CFDictionaryCreate(
                    ptr::null(),
                    ptr::null(),
                    ptr::null(),
                    0,
                    &raw const kCFTypeDictionaryKeyCallBacks,
                    &raw const kCFTypeDictionaryValueCallBacks,
                );
                let keys = [
                    kCVPixelBufferIOSurfacePropertiesKey,
                    kCVPixelBufferMetalCompatibilityKey,
                ];
                let vals = [empty_dict.cast_const(), kCFBooleanTrue];
                let attrs = CFDictionaryCreate(
                    ptr::null(),
                    keys.as_ptr(),
                    vals.as_ptr(),
                    2,
                    &raw const kCFTypeDictionaryKeyCallBacks,
                    &raw const kCFTypeDictionaryValueCallBacks,
                );
                let mut pb = ptr::null_mut();
                let status = CVPixelBufferCreate(
                    ptr::null(),
                    w as usize,
                    h as usize,
                    cv_fmt,
                    attrs.cast_const(),
                    &mut pb,
                );
                CFRelease(attrs.cast());
                CFRelease(empty_dict.cast());
                assert_eq!(status, 0, "{label}: CVPixelBufferCreate failed ({status})");
                assert!(!pb.is_null());
                let surface = CVPixelBufferGetIOSurface(pb);
                assert!(!surface.is_null(), "{label}: CVPixelBuffer must be IOSurface-backed");
                // Extra observer retain so we can inspect exact `CFGetRetainCount(pb)` after drop.
                CFRetain(pb.cast());
                (pb, surface)
            };

            let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
            // SAFETY: lock IOSurface backing to write 10-bit MSB-aligned P010 quadrant samples.
            unsafe {
                assert_eq!(IOSurfaceLock(iosurface, 0, ptr::null_mut()), 0);
                let y_base = IOSurfaceGetBaseAddressOfPlane(iosurface, 0);
                let y_stride = IOSurfaceGetBytesPerRowOfPlane(iosurface, 0);
                let uv_base = IOSurfaceGetBaseAddressOfPlane(iosurface, 1);
                let uv_stride = IOSurfaceGetBytesPerRowOfPlane(iosurface, 1);
                for y in 0..h as usize {
                    let row = std::slice::from_raw_parts_mut(y_base.add(y * y_stride), y_stride);
                    for x in 0..w as usize {
                        let (r, g, b) = quadrant_rgb(x as u32, y as u32, w, h);
                        let (y16, _, _) = rgb_to_p010_samples(r, g, b, cs, range);
                        row[x * 2..x * 2 + 2].copy_from_slice(&y16.to_le_bytes());
                    }
                }
                for cy in 0..(h as usize).div_ceil(2) {
                    let row = std::slice::from_raw_parts_mut(uv_base.add(cy * uv_stride), uv_stride);
                    for cx in 0..(w as usize).div_ceil(2) {
                        let (r, g, b) = quadrant_rgb((cx * 2) as u32, (cy * 2) as u32, w, h);
                        let (_, cb16, cr16) = rgb_to_p010_samples(r, g, b, cs, range);
                        row[cx * 4..cx * 4 + 2].copy_from_slice(&cb16.to_le_bytes());
                        row[cx * 4 + 2..cx * 4 + 4].copy_from_slice(&cr16.to_le_bytes());
                    }
                }
                assert_eq!(IOSurfaceUnlock(iosurface, 0, ptr::null_mut()), 0);
                planes[0] = NvFramePlane { offset: 0, stride_bytes: y_stride as u32, pixel_stride: 2, _pad: 0 };
                planes[1] = NvFramePlane { offset: 0, stride_bytes: uv_stride as u32, pixel_stride: 4, _pad: 0 };
            }

            struct P010Ctx {
                pb: *mut c_void,
                surface: *mut c_void,
                refs: AtomicUsize,
                live: Arc<AtomicIsize>,
            }
            unsafe extern "C" fn p010_retain(ctx: *mut c_void) {
                // SAFETY: `ctx` is a live `P010Ctx`.
                let st = unsafe { &*(ctx as *const P010Ctx) };
                st.refs.fetch_add(1, Ordering::Relaxed);
                st.live.fetch_add(1, Ordering::Relaxed);
                // SAFETY: `st.pb` is a live `CVPixelBufferRef`.
                unsafe { CFRetain(st.pb.cast()) };
            }
            unsafe extern "C" fn p010_release(ctx: *mut c_void) {
                // SAFETY: `ctx` is a live `P010Ctx`.
                let st = unsafe { &*(ctx as *const P010Ctx) };
                st.live.fetch_sub(1, Ordering::AcqRel);
                // SAFETY: paired with initial creation or `p010_retain`.
                unsafe { CFRelease(st.pb.cast()) };
                if st.refs.fetch_sub(1, Ordering::Release) == 1 {
                    fence(Ordering::Acquire);
                    // SAFETY: last reference dropped.
                    drop(unsafe { Box::from_raw(ctx as *mut P010Ctx) });
                }
            }
            unsafe extern "C" fn p010_map(
                ctx: *mut c_void,
                out_planes: *mut NvMappedPlane,
                max_planes: u32,
                out_count: *mut u32,
            ) -> bool {
                // SAFETY: `ctx` is a live `P010Ctx`.
                let st = unsafe { &*(ctx as *const P010Ctx) };
                // SAFETY: `st.surface` is kept alive by `st.pb`.
                if unsafe { IOSurfaceLock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) } != 0 {
                    return false;
                }
                let count = 2u32.min(max_planes);
                for i in 0..count as usize {
                    // SAFETY: `st.surface` is locked read-only above.
                    let (base, stride, height) = unsafe {
                        (
                            IOSurfaceGetBaseAddressOfPlane(st.surface, i),
                            IOSurfaceGetBytesPerRowOfPlane(st.surface, i),
                            IOSurfaceGetHeightOfPlane(st.surface, i),
                        )
                    };
                    // SAFETY: `out_planes` has capacity `>= count`.
                    unsafe {
                        *out_planes.add(i) = NvMappedPlane {
                            data: base.cast_const(),
                            len: stride * height,
                            stride_bytes: stride as u32,
                            pixel_stride: if i == 0 { 2 } else { 4 },
                            _pad: 0,
                        };
                    }
                }
                // SAFETY: `out_count` is valid.
                unsafe { *out_count = count };
                true
            }
            unsafe extern "C" fn p010_unmap(ctx: *mut c_void) {
                // SAFETY: `ctx` is a live `P010Ctx`.
                let st = unsafe { &*(ctx as *const P010Ctx) };
                // SAFETY: paired 1-to-1 with `p010_map`.
                unsafe { IOSurfaceUnlock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) };
            }

            live_refs.fetch_add(1, Ordering::Relaxed);
            let ctx = Box::into_raw(Box::new(P010Ctx {
                pb,
                surface: iosurface,
                refs: AtomicUsize::new(1),
                live: Arc::clone(&live_refs),
            })) as *mut c_void;
            let frame = ExternalFrame {
                version: NV_VIDEO_FRAME_VERSION,
                plane_count: 2,
                pixel_format: FramePixelFormat::P010 as u8,
                color_space: cs as u8,
                transfer: FrameTransfer::Srgb as u8,
                color_range: range as u8,
                flags: NV_FRAME_FLAG_GPU_BACKED | NV_FRAME_FLAG_CPU_MAPPABLE,
                _pad0: 0,
                width: w,
                height: h,
                rotation_deg: 0,
                _pad1: 0,
                source_id: 1,
                timestamp_ns: seq * 16_666_667,
                frame_seq: seq,
                planes,
                backing_kind: FrameBackingKind::CvPixelBuffer as u8,
                _pad2: [0; 3],
                raw_handle: pb as usize as u64,
                aux_handle: 0,
                lease_ctx: ctx,
                retain_fn: Some(p010_retain),
                release_fn: Some(p010_release),
                map_cpu_fn: Some(p010_map),
                unmap_cpu_fn: Some(p010_unmap),
                _reserved_ptr: ptr::null_mut(),
            };
            // SAFETY: transfers 1 retain count on `pb` into `ExternalFrameLease`.
            let lease = unsafe { ExternalFrameLease::from_raw_owned(frame) }.expect("valid P010 lease");
            hub.publish(tex_id, lease);

            let mut gpu = metal_gpu_surface();
            let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu");
            gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg)))
                .expect("Metal P010 render");
            cpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg)))
                .expect("CPU P010 render");

            assert_eq!(
                live_refs.load(Ordering::Acquire),
                2,
                "{label}: zero-copy Metal P010 must retain lease in GPU cache (not CPU fallback)"
            );

            let mut gpu_buf = PixelBuffer::new(160, 160);
            let mut cpu_buf = PixelBuffer::new(160, 160);
            gpu.copy_to_pixel_buffer(&mut gpu_buf).expect("Metal readback");
            cpu.copy_to_pixel_buffer(&mut cpu_buf).expect("CPU readback");

            assert_rgb_close(gpu_buf.get_rgb(40, 40).expect("TL"), QUAD_TL, 6, &format!("{label} TL"));
            assert_rgb_close(gpu_buf.get_rgb(120, 40).expect("TR"), QUAD_TR, 6, &format!("{label} TR"));
            assert_rgb_close(gpu_buf.get_rgb(40, 120).expect("BL"), QUAD_BL, 6, &format!("{label} BL"));
            assert_rgb_close(gpu_buf.get_rgb(150, 150).expect("BR"), QUAD_BR, 6, &format!("{label} BR"));
            for (x, y) in [(2, 2), (40, 40), (120, 40), (40, 120), (120, 120), (150, 150)] {
                assert_rgb_close(
                    gpu_buf.get_rgb(x, y).expect("gpu px"),
                    cpu_buf.get_rgb(x, y).expect("cpu px"),
                    6,
                    &format!("{label} CPU<->Metal P010 parity at ({x},{y})"),
                );
            }

            drop(gpu);
            hub.clear();
            assert_eq!(live_refs.load(Ordering::Acquire), 0, "{label}: zero leaked leases");
            // SAFETY: observer still holds its 1 retain on `pb`; engine/Metal/cache retains must be 0.
            let remaining_cf_refs = unsafe { CFGetRetainCount(pb.cast()) };
            assert_eq!(
                remaining_cf_refs - 1,
                0,
                "{label}: Metal/Skia CFGetRetainCount delta must return to exact 0 after teardown"
            );
            // SAFETY: release observer's final retain on `pb`.
            unsafe { CFRelease(pb.cast()) };
        }
    }

    #[test]
    fn external_texture_metal_p010_hdr_pq_hlg_iosurface_odd_and_fourcc_mismatch() {
        let live_refs = Arc::new(AtomicIsize::new(0));
        let clear = ColorRgba::rgb(12, 16, 24);
        let (store, backend, hub) = build_scene_with_ext_node_and_overlay(105, 2, 0, 0, 0.0);
        let tex_id = ExternalTextureId::new(105);
        let (scene, reg) = backend.scene_paint_parts();

        // Helper creating a real Metal-compatible P010 CVPixelBuffer or IOSurface lease.
        let make_p010_lease = |w: u32,
                               h: u32,
                               backing: FrameBackingKind,
                               cv_fmt: u32,
                               cs: FrameColorSpace,
                               range: FrameColorRange,
                               transfer: FrameTransfer,
                               rgb: (u8, u8, u8),
                               seq: u64,
                               live: Arc<AtomicIsize>|
         -> ExternalFrameLease {
            // SAFETY: CoreFoundation + CoreVideo allocate a Metal-compatible pixel buffer.
            let (pb, iosurface) = unsafe {
                let empty_dict = CFDictionaryCreate(
                    ptr::null(), ptr::null(), ptr::null(), 0,
                    &raw const kCFTypeDictionaryKeyCallBacks,
                    &raw const kCFTypeDictionaryValueCallBacks,
                );
                let keys = [kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferMetalCompatibilityKey];
                let vals = [empty_dict.cast_const(), kCFBooleanTrue];
                let attrs = CFDictionaryCreate(
                    ptr::null(), keys.as_ptr(), vals.as_ptr(), 2,
                    &raw const kCFTypeDictionaryKeyCallBacks,
                    &raw const kCFTypeDictionaryValueCallBacks,
                );
                let mut pb = ptr::null_mut();
                assert_eq!(CVPixelBufferCreate(ptr::null(), w as usize, h as usize, cv_fmt, attrs.cast_const(), &mut pb), 0);
                CFRelease(attrs.cast());
                CFRelease(empty_dict.cast());
                let surface = CVPixelBufferGetIOSurface(pb);
                assert!(!surface.is_null());
                (pb, surface)
            };
            let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
            // SAFETY: lock IOSurface and fill Y/UV planes.
            unsafe {
                assert_eq!(IOSurfaceLock(iosurface, 0, ptr::null_mut()), 0);
                let y_base = IOSurfaceGetBaseAddressOfPlane(iosurface, 0);
                let y_stride = IOSurfaceGetBytesPerRowOfPlane(iosurface, 0);
                let uv_base = IOSurfaceGetBaseAddressOfPlane(iosurface, 1);
                let uv_stride = IOSurfaceGetBytesPerRowOfPlane(iosurface, 1);
                if cv_fmt == PIX_FMT_X420 || cv_fmt == PIX_FMT_XF20 {
                    let (y16, cb16, cr16) = rgb_to_p010_samples(rgb.0, rgb.1, rgb.2, cs, range);
                    for y in 0..h as usize {
                        let row = std::slice::from_raw_parts_mut(y_base.add(y * y_stride), y_stride);
                        for x in 0..w as usize {
                            row[x * 2..x * 2 + 2].copy_from_slice(&y16.to_le_bytes());
                        }
                    }
                    for cy in 0..(h as usize).div_ceil(2) {
                        let row = std::slice::from_raw_parts_mut(uv_base.add(cy * uv_stride), uv_stride);
                        for cx in 0..(w as usize).div_ceil(2) {
                            row[cx * 4..cx * 4 + 2].copy_from_slice(&cb16.to_le_bytes());
                            row[cx * 4 + 2..cx * 4 + 4].copy_from_slice(&cr16.to_le_bytes());
                        }
                    }
                    planes[0] = NvFramePlane { offset: 0, stride_bytes: y_stride as u32, pixel_stride: 2, _pad: 0 };
                    planes[1] = NvFramePlane { offset: 0, stride_bytes: uv_stride as u32, pixel_stride: 4, _pad: 0 };
                } else {
                    planes[0] = NvFramePlane { offset: 0, stride_bytes: y_stride as u32, pixel_stride: 1, _pad: 0 };
                    planes[1] = NvFramePlane { offset: 0, stride_bytes: uv_stride as u32, pixel_stride: 2, _pad: 0 };
                }
                assert_eq!(IOSurfaceUnlock(iosurface, 0, ptr::null_mut()), 0);
            }
            struct HdrCtx { pb: *mut c_void, surface: *mut c_void, refs: AtomicUsize, live: Arc<AtomicIsize> }
            unsafe extern "C" fn retain(ctx: *mut c_void) {
                // SAFETY: `ctx` is a live `HdrCtx` owned by `ExternalFrameLease`.
                let st = unsafe { &*(ctx as *const HdrCtx) };
                st.refs.fetch_add(1, Ordering::Relaxed);
                st.live.fetch_add(1, Ordering::Relaxed);
                // SAFETY: `st.pb` is a live `CVPixelBufferRef`.
                unsafe { CFRetain(st.pb.cast()) };
            }
            unsafe extern "C" fn release(ctx: *mut c_void) {
                // SAFETY: `ctx` is a live `HdrCtx` owned by `ExternalFrameLease`.
                let st = unsafe { &*(ctx as *const HdrCtx) };
                st.live.fetch_sub(1, Ordering::AcqRel);
                // SAFETY: paired with initial creation or `retain`.
                unsafe { CFRelease(st.pb.cast()) };
                if st.refs.fetch_sub(1, Ordering::Release) == 1 {
                    fence(Ordering::Acquire);
                    // SAFETY: last ref dropped; reclaim `HdrCtx`.
                    drop(unsafe { Box::from_raw(ctx as *mut HdrCtx) });
                }
            }
            unsafe extern "C" fn map_cpu(ctx: *mut c_void, out: *mut NvMappedPlane, max: u32, cnt: *mut u32) -> bool {
                // SAFETY: `ctx` is a live `HdrCtx` and `st.surface` is kept alive by `st.pb`.
                let st = unsafe { &*(ctx as *const HdrCtx) };
                // SAFETY: lock backing `IOSurfaceRef` for read-only CPU access.
                if unsafe { IOSurfaceLock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) } != 0 { return false; }
                let n = 2u32.min(max);
                for i in 0..n as usize {
                    // SAFETY: `st.surface` is locked read-only above.
                    let (b, s, h) = unsafe {
                        (IOSurfaceGetBaseAddressOfPlane(st.surface, i), IOSurfaceGetBytesPerRowOfPlane(st.surface, i), IOSurfaceGetHeightOfPlane(st.surface, i))
                    };
                    // SAFETY: caller provides `out` with capacity `>= n`.
                    unsafe { *out.add(i) = NvMappedPlane { data: b.cast_const(), len: s * h, stride_bytes: s as u32, pixel_stride: if i == 0 { 2 } else { 4 }, _pad: 0 }; }
                }
                // SAFETY: `cnt` is a valid writable output pointer.
                unsafe { *cnt = n };
                true
            }
            unsafe extern "C" fn unmap_cpu(ctx: *mut c_void) {
                // SAFETY: `ctx` is a live `HdrCtx`.
                let st = unsafe { &*(ctx as *const HdrCtx) };
                // SAFETY: paired 1-to-1 with `map_cpu`.
                unsafe { IOSurfaceUnlock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) };
            }
            live.fetch_add(1, Ordering::Relaxed);
            let ctx = Box::into_raw(Box::new(HdrCtx { pb, surface: iosurface, refs: AtomicUsize::new(1), live })) as *mut c_void;
            let raw_handle = if backing == FrameBackingKind::Iosurface { iosurface as usize as u64 } else { pb as usize as u64 };
            let frame = ExternalFrame {
                version: NV_VIDEO_FRAME_VERSION, plane_count: 2, pixel_format: FramePixelFormat::P010 as u8,
                color_space: cs as u8, transfer: transfer as u8, color_range: range as u8,
                flags: NV_FRAME_FLAG_GPU_BACKED | NV_FRAME_FLAG_CPU_MAPPABLE, _pad0: 0, width: w, height: h,
                rotation_deg: 0, _pad1: 0, source_id: 9, timestamp_ns: seq * 16_666_667, frame_seq: seq,
                planes, backing_kind: backing as u8, _pad2: [0; 3], raw_handle, aux_handle: 0, lease_ctx: ctx,
                retain_fn: Some(retain), release_fn: Some(release), map_cpu_fn: Some(map_cpu), unmap_cpu_fn: Some(unmap_cpu),
                _reserved_ptr: ptr::null_mut(),
            };
            // SAFETY: transfers 1 retain on `pb` into `ExternalFrameLease`.
            unsafe { ExternalFrameLease::from_raw_owned(frame) }.expect("valid P010 HDR lease")
        };

        // 1. HDR10 PQ & HLG P010: verify Skia CICP color management transforms PQ/HLG to sRGB
        //    (distinct from raw untagged code values!) while staying zero-copy (`live_refs == 2`).
        let mut gpu = metal_gpu_surface();
        let mut buf = PixelBuffer::new(160, 160);
        // PQ 0.50 code (~128 raw) = ~92 nits / 203 nits = 0.454 linear -> sRGB ~180 (not raw 128!).
        let pq_lease = make_p010_lease(
            160, 160, FrameBackingKind::CvPixelBuffer, PIX_FMT_X420,
            FrameColorSpace::Bt2020, FrameColorRange::Video, FrameTransfer::Pq,
            (128, 128, 128), 1, Arc::clone(&live_refs),
        );
        hub.publish(tex_id, pq_lease);
        gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg))).expect("PQ render");
        assert_eq!(live_refs.load(Ordering::Acquire), 2, "PQ P010 must stay zero-copy GPU-backed");
        gpu.copy_to_pixel_buffer(&mut buf).expect("PQ readback");
        let pq_px = buf.get_rgb(40, 40).expect("PQ pixel");
        assert!(
            pq_px.0 >= 165 && pq_px.1 >= 165 && pq_px.2 >= 165,
            "PQ 0.50 (~92 nits) must be color-managed to bright sRGB (~180), not washed-out raw ~128; got {pq_px:?}"
        );

        // HLG 0.75 code (~191 raw) = BT.2100 reference white -> color-managed near sRGB white (~245-255).
        let hlg_lease = make_p010_lease(
            160, 160, FrameBackingKind::CvPixelBuffer, PIX_FMT_X420,
            FrameColorSpace::Bt2020, FrameColorRange::Video, FrameTransfer::Hlg,
            (191, 191, 191), 2, Arc::clone(&live_refs),
        );
        hub.publish(tex_id, hlg_lease);
        gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg))).expect("HLG render");
        assert_eq!(live_refs.load(Ordering::Acquire), 2, "HLG P010 must stay zero-copy GPU-backed");
        gpu.copy_to_pixel_buffer(&mut buf).expect("HLG readback");
        let hlg_px = buf.get_rgb(40, 40).expect("HLG pixel");
        assert!(
            hlg_px.0 >= 230 && hlg_px.1 >= 230 && hlg_px.2 >= 230,
            "HLG 0.75 reference white must be color-managed near sRGB white (~255), not raw ~191; got {hlg_px:?}"
        );

        // 2. IOSurface-backed P010 + odd 3x3 dimensions: zero-copy import (`live_refs == 2`) + CPU parity.
        let iosurf_odd = make_p010_lease(
            3, 3, FrameBackingKind::Iosurface, PIX_FMT_X420,
            FrameColorSpace::Rec709, FrameColorRange::Video, FrameTransfer::Srgb,
            (210, 60, 90), 3, Arc::clone(&live_refs),
        );
        hub.publish(tex_id, iosurf_odd);
        gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg))).expect("IOSurface odd P010");
        assert_eq!(live_refs.load(Ordering::Acquire), 2, "IOSurface odd 3x3 P010 must be zero-copy");
        gpu.copy_to_pixel_buffer(&mut buf).expect("IOSurface odd P010 readback");
        assert_rgb_close(buf.get_rgb(40, 40).expect("odd P010 px"), (210, 60, 90), 8, "IOSurface odd 3x3 P010");

        // 3. FourCC mismatch (`'420v'` 8-bit buffer declared as `P010`): Metal zero-copy MUST reject
        //    and NOT retain a GPU lease (`live_refs == 1`).
        let bad_fourcc = make_p010_lease(
            16, 16, FrameBackingKind::CvPixelBuffer, PIX_FMT_420V,
            FrameColorSpace::Rec709, FrameColorRange::Video, FrameTransfer::Srgb,
            (100, 150, 200), 4, Arc::clone(&live_refs),
        );
        hub.publish(tex_id, bad_fourcc);
        gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg))).expect("mismatch fallback render");
        assert_eq!(
            live_refs.load(Ordering::Acquire),
            1,
            "FourCC mismatch ('420v' for P010) must reject zero-copy Metal import without retaining GPU lease"
        );

        drop(gpu);
        hub.clear();
        assert_eq!(live_refs.load(Ordering::Acquire), 0);
    }

    #[test]
    fn metal_external_texture_mipmap_upgrade_and_failure_latch() {
        use crate::gpu::metal::MetalSwapchain;
        use crate::gpu::{GpuBackendKind, GpuSurfaceConfig};

        let cfg = GpuSurfaceConfig {
            width: 64,
            height: 64,
            scale_factor: 1.0,
            preferred_backend: GpuBackendKind::Metal,
            allow_cpu_fallback: false,
            ..Default::default()
        };
        let mut sw = MetalSwapchain::new_offscreen(cfg).expect("MetalSwapchain");
        let tex_id = ExternalTextureId::new(909);
        let lease = super::make_cpu_bgra_quadrant_frame(64, 64, 1, 0, false);

        {
            let mut caches = sw.renderer.caches.borrow_mut();
            caches.external_textures.begin_frame();
            let dc = sw.inner.direct_context_mut();
            let tag = caches.sync_gpu_context(Some(dc));

            // 1. Initial resolve with `needs_mipmaps == false` allocates non-mipmapped GPU texture.
            let (img0, allow0) = caches
                .external_textures
                .resolve_texture(tex_id, lease.clone(), tag, false, false, Some(dc))
                .expect("initial resolve");
            assert!(allow0);
            assert!(!img0.has_mipmaps());
            assert_eq!(caches.external_textures.entry_flags(tex_id), Some((true, false, false, false)));

            // 2. Second resolve of the SAME `FrameStamp` with `needs_mipmaps == true` upgrades in-place!
            let (img1, allow1) = caches
                .external_textures
                .resolve_texture(tex_id, lease.clone(), tag, false, true, Some(dc))
                .expect("upgraded resolve");
            assert!(allow1);
            assert!(img1.has_mipmaps(), "single-plane GPU texture must upgrade to mipmapped in-place");
            assert_eq!(caches.external_textures.entry_flags(tex_id), Some((true, false, true, false)));

            // 3. Bi-planar Metal NV12 YUVA preserves `is_yuva == true` with `allow_mipmaps == true`
            //    (never flattened by `texture_from_image`).
            let yuva_refs = Arc::new(AtomicIsize::new(0));
            let yuva_id = ExternalTextureId::new(911);
            let nv12_lease = create_iosurface_quadrant_lease(
                64, 64, FramePixelFormat::Nv12, 1, Arc::clone(&yuva_refs),
            );
            let (_yuva_img, yuva_allow) = caches
                .external_textures
                .resolve_texture(yuva_id, nv12_lease, tag, false, true, Some(dc))
                .expect("NV12 YUVA resolve");
            assert!(yuva_allow);
            assert_eq!(caches.external_textures.entry_flags(yuva_id), Some((true, true, false, false)));

            // 4. `mipmap_upgrade_failed` latch: when upgrade returns `None`, it latches `true`,
            //    returns `allow_mipmaps == false`, and never retries on subsequent draws of the same stamp!
            let tex_id2 = ExternalTextureId::new(910);
            let (img2, allow2) = caches
                .external_textures
                .resolve_texture(tex_id2, lease.clone(), tag, false, false, Some(dc))
                .expect("second non-mipmapped resolve");
            assert!(allow2 && !img2.has_mipmaps());
            let mut attempts = 0usize;
            let first_attempt = caches.external_textures.try_upgrade_with_for_test(tex_id2, true, |_| {
                attempts += 1;
                None
            });
            assert_eq!(first_attempt, Some(false));
            assert_eq!(attempts, 1);
            assert_eq!(caches.external_textures.entry_flags(tex_id2), Some((true, false, false, true)));
            let second_attempt = caches.external_textures.try_upgrade_with_for_test(tex_id2, true, |_| {
                attempts += 1;
                None
            });
            assert_eq!(second_attempt, Some(false));
            assert_eq!(attempts, 1, "latched mipmap_upgrade_failed must suppress retries on same FrameStamp");
            let (_img2_cached, allow2_cached) = caches
                .external_textures
                .resolve_texture(tex_id2, lease.clone(), tag, false, true, Some(dc))
                .expect("latched cache hit");
            assert!(!allow2_cached, "cache hit with mipmap_upgrade_failed must downgrade to MipmapMode::None");

            // 5. Upgrade returning `Some(non_mipmapped_img)` (e.g. GPU without mipmap support)
            //    must also latch `mipmap_upgrade_failed = true` instead of retrying forever.
            let tex_id3 = ExternalTextureId::new(912);
            let (_img3, allow3) = caches
                .external_textures
                .resolve_texture(tex_id3, lease, tag, false, false, Some(dc))
                .expect("third non-mipmapped resolve");
            assert!(allow3);
            let mut non_mip_attempts = 0usize;
            let res3 = caches.external_textures.try_upgrade_with_for_test(tex_id3, true, |img| {
                non_mip_attempts += 1;
                Some(img.clone()) // still has_mipmaps() == false
            });
            assert_eq!(res3, Some(false));
            assert_eq!(non_mip_attempts, 1);
            assert_eq!(caches.external_textures.entry_flags(tex_id3), Some((true, false, false, true)));
            let res3_again = caches.external_textures.try_upgrade_with_for_test(tex_id3, true, |img| {
                non_mip_attempts += 1;
                Some(img.clone())
            });
            assert_eq!(res3_again, Some(false));
            assert_eq!(non_mip_attempts, 1);

            // 6. End-to-end Metal GPU draw of upgraded BGRA8 and NV12 YUVA textures with MipmapMode::Linear
            //    (verifies SkImage_GaneshYUVA::setupMipmapsForPlanes and upgraded BGRA8 sample cleanly).
            let mut off = skia_safe::gpu::surfaces::render_target(
                dc,
                skia_safe::gpu::Budgeted::Yes,
                &skia_safe::ImageInfo::new_n32_premul((16, 16), None),
                None,
                skia_safe::gpu::SurfaceOrigin::TopLeft,
                None,
                None,
                None,
            )
            .expect("metal render target");
            let samp = skia_safe::SamplingOptions::new(skia_safe::FilterMode::Linear, skia_safe::MipmapMode::Linear);
            off.canvas().clear(skia_safe::Color::BLACK);
            off.canvas().draw_image_rect_with_sampling_options(
                &img1,
                None,
                skia_safe::Rect::from_xywh(0.0, 0.0, 16.0, 16.0),
                samp,
                &skia_safe::Paint::default(),
            );
            off.canvas().draw_image_rect_with_sampling_options(
                &_yuva_img,
                None,
                skia_safe::Rect::from_xywh(0.0, 0.0, 16.0, 16.0),
                samp,
                &skia_safe::Paint::default(),
            );
            let _ = dc.flush_and_submit();
            let mut px = [0u8; 4];
            let read_ok = off.read_pixels(
                &skia_safe::ImageInfo::new((1, 1), skia_safe::ColorType::RGBA8888, skia_safe::AlphaType::Premul, None),
                &mut px,
                4,
                (2, 2),
            );
            assert!(read_ok && px[3] == 255 && (px[0] > 0 || px[1] > 0 || px[2] > 0), "Metal YUVA mipmapped draw readback failed: {px:?}");
        }
        drop(sw);
    }
}

#[test]
fn external_texture_downscale_resampling_auto_vs_nearest_vs_linear() {
    // High-frequency 1-px vertical stripe / checkerboard texture (128x128) alternating pure
    // black (0) and pure white (255), downscaled 4x into a 32x32 destination box.
    // - `Auto` (MipmapMode::Linear) anti-aliases to mid-gray (~128).
    // - `Nearest` aliases directly to extreme 0 or 255 pixels (zero mid-gray averaging).
    let (src_w, src_h) = (128u32, 128u32);
    let mut bgra = vec![0u8; (src_w * src_h * 4) as usize];
    for y in 0..src_h {
        for x in 0..src_w {
            let v = if ((x + y) & 1) == 0 { 255u8 } else { 0u8 };
            let off = ((y * src_w + x) * 4) as usize;
            bgra[off] = v;
            bgra[off + 1] = v;
            bgra[off + 2] = v;
            bgra[off + 3] = 255;
        }
    }

    let render_with_mode = |mode_code: u8| -> PixelBuffer {
        let mut backend = SkiaBackend::new();
        let hub = Arc::new(ExternalFrameHub::new());
        backend.register_table_system(TestExtSystem);
        let _handle =
            backend.register_external_frame_source(Arc::clone(&hub) as Arc<dyn ExternalFrameSource>);

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(32.0))
            .height(Length::points(32.0));
        tx.edit::<Layout>(node)
            .width(Length::points(32.0))
            .height(Length::points(32.0));
        tx.edit::<TestExtSurface>(node)
            .stream_id(77)
            .fit_code(2) // Fill
            .sampling_code(mode_code);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 32.0,
                height: 32.0,
                scale_factor: 1.0,
            },
        );
        backend.commit(&store, &changes).expect("commit");

        let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
        planes[0] = NvFramePlane {
            offset: 0,
            stride_bytes: src_w * 4,
            pixel_stride: 4,
            _pad: 0,
        };
        let lease = ExternalFrameLease::from_cpu_buffer(
            CpuFrameDesc {
                width: src_w,
                height: src_h,
                pixel_format: FramePixelFormat::Bgra8,
                color_space: FrameColorSpace::Srgb,
                color_range: FrameColorRange::Full,
                transfer: FrameTransfer::Srgb,
                rotation_deg: 0,
                mirrored: false,
                source_id: 1,
                timestamp_ns: 1,
                frame_seq: 1,
                planes,
            },
            bgra.clone().into_boxed_slice(),
        )
        .expect("checkerboard lease");
        hub.publish(ExternalTextureId::new(77), lease);

        let mut surface = CpuSkiaSurface::new(32, 32).expect("cpu surface");
        let (scene, reg) = backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(
                scene,
                1.0,
                ColorRgba::rgb(0, 0, 0),
                Some((&store, reg)),
            )
            .expect("render");
        let mut buf = PixelBuffer::new(32, 32);
        surface.copy_to_pixel_buffer(&mut buf).expect("readback");
        buf
    };

    let auto_buf = render_with_mode(0);
    let nearest_buf = render_with_mode(1);
    let linear_buf = render_with_mode(2);

    // Interior sample: Auto with mipmaps averages the 1px checkerboard to mid-gray (~127).
    let auto_mid = auto_buf.get_rgb(16, 16).expect("auto px");
    assert!(
        (100..=155).contains(&auto_mid.0)
            && (100..=155).contains(&auto_mid.1)
            && (100..=155).contains(&auto_mid.2),
        "Auto downscale of 1px checkerboard must anti-alias via mipmaps near ~127, got {auto_mid:?}"
    );

    // Nearest must alias directly to pure black (0) or pure white (255).
    let near_px = nearest_buf.get_rgb(16, 16).expect("nearest px");
    assert!(
        near_px == (0, 0, 0) || near_px == (255, 255, 255),
        "Nearest downscale must pick exact unblended black/white texel, got {near_px:?}"
    );

    // Linear (no mipmaps) must still produce valid pixels and differ from at least one extreme or stay valid.
    let lin_px = linear_buf.get_rgb(16, 16).expect("linear px");
    assert_eq!(lin_px.0, lin_px.1);
    assert_eq!(lin_px.1, lin_px.2);
}
