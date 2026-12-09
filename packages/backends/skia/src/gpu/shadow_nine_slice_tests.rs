//! Unit tests for 9-slice cached `Alpha8` outer box-shadow masks: cache hit/miss & quantization,
//! color-agnostic reuse, GPU-canvas bypass, pixel parity against direct `MaskFilter::blur`,
//! fallback conditions, entry/byte cap eviction, and memory-pressure trimming.

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use skia_safe::{surfaces, BlurStyle, ClipOp, Color, MaskFilter, Paint, PaintStyle, RRect, Rect};

use super::renderer_cache::{SkiaRendererCaches, MAX_SHADOW_TILES, MAX_SHADOW_TILE_BYTES};
use super::shadow_geometry::{plan_shadow_nine_slice, MAX_SHADOW_TILE_SIDE};
use super::skia_primitives::{draw_shadow_cached, FramePaints, ShadowDrawParams};
use super::skia_renderer::to_skia_color;
use super::{CpuSkiaSurface, MemoryPressureLevel};
use crate::{DisplayList, PaintOp};

fn read_surface_rgba(surface: &mut skia_safe::Surface, w: i32, h: i32) -> Vec<u8> {
    let info = skia_safe::ImageInfo::new(
        (w, h),
        skia_safe::ColorType::RGBA8888,
        skia_safe::AlphaType::Premul,
        None,
    );
    let row_bytes = (w as usize) * 4;
    let mut pixels = vec![0u8; row_bytes * (h as usize)];
    assert!(surface.read_pixels(&info, &mut pixels, row_bytes, (0, 0)));
    pixels
}

fn max_channel_delta_at(a: &[u8], b: &[u8], w: usize) -> (u8, usize, usize, [u8; 4], [u8; 4]) {
    assert_eq!(a.len(), b.len());
    let mut best = (0u8, 0usize, 0usize, [0u8; 4], [0u8; 4]);
    let (a_px, _) = a.as_chunks::<4>();
    let (b_px, _) = b.as_chunks::<4>();
    for (idx, (&pa, &pb)) in a_px.iter().zip(b_px.iter()).enumerate() {
        let d = pa.iter().zip(pb.iter()).map(|(&x, &y)| x.abs_diff(y)).max().unwrap_or(0);
        if d > best.0 {
            best = (d, idx % w, idx / w, pa, pb);
        }
    }
    best
}

#[test]
fn nine_slice_shadow_cache_reuses_alpha8_tile_across_sizes_colors_and_noise() {
    let mut surface = CpuSkiaSurface::new(256, 256).expect("cpu surface");
    let dl1 = DisplayList {
        ops: vec![
            PaintOp::DrawShadow {
                rect: LayoutRect { x: 20.0, y: 20.0, width: 100.0, height: 60.0 },
                radius: 8.0,
                offset_x: 0.0,
                offset_y: 4.0,
                blur_radius: 8.0,
                spread_radius: 0.0,
                color: ColorRgba::rgba(0, 0, 0, 140),
                border_width: 0.0,
                inset: false,
                corner_curve: nativeview_tables::tables::CornerCurve::Circular,
            },
            // Different position, size, color, and tiny float noise within 0.25 px quantization:
            // Alpha8 mask is color-agnostic so this must hit the same cached tile.
            PaintOp::DrawShadow {
                rect: LayoutRect { x: 40.0, y: 110.0, width: 180.0, height: 80.0 },
                radius: 8.05,
                offset_x: 2.0,
                offset_y: 6.0,
                blur_radius: 8.04,
                spread_radius: 0.0,
                color: ColorRgba::rgba(15, 23, 42, 220),
                border_width: 0.0,
                inset: false,
                corner_curve: nativeview_tables::tables::CornerCurve::Circular,
            },
        ],
    };
    surface
        .render_cached_with_plugins(&dl1, 1.0, ColorRgba::WHITE, None)
        .expect("render");
    let s1 = surface.cache_stats();
    assert_eq!(s1.shadow_tile_misses, 1);
    assert_eq!(s1.shadow_tile_hits, 1);
    assert_eq!(s1.shadow_tile_entries, 1);
    // 1-bpp Alpha8 byte accounting: tile_side = 2*(2*13 + 8) + 1 = 69 -> 4761 bytes.
    assert_eq!(s1.shadow_tile_bytes, 69 * 69);
    assert_eq!(s1.mask_filter_misses, 0);

    // Different blur radius beyond quantization creates a second cached entry.
    let dl2 = DisplayList {
        ops: vec![PaintOp::DrawShadow {
            rect: LayoutRect { x: 20.0, y: 20.0, width: 120.0, height: 80.0 },
            radius: 8.0,
            offset_x: 0.0,
            offset_y: 4.0,
            blur_radius: 12.0,
            spread_radius: 0.0,
            color: ColorRgba::rgba(0, 0, 0, 140),
            border_width: 0.0,
            inset: false,
            corner_curve: nativeview_tables::tables::CornerCurve::Circular,
        }],
    };
    surface
        .render_cached_with_plugins(&dl2, 1.0, ColorRgba::WHITE, None)
        .expect("render 2");
    let s2 = surface.cache_stats();
    assert_eq!(s2.shadow_tile_misses, 2);
    assert_eq!(s2.shadow_tile_entries, 2);

    surface.renderer().clear_caches();
    let s3 = surface.cache_stats();
    assert_eq!(s3.shadow_tile_entries, 0);
    assert_eq!(s3.shadow_tile_bytes, 0);
}

#[test]
fn nine_slice_shadow_matches_direct_blur_within_tight_tolerance() {
    struct Case {
        name: &'static str,
        scale: f32,
        translate: (f32, f32),
        clip: Option<Rect>,
        max_delta: u8,
        rect: LayoutRect,
        radius: f32,
        offset_x: f32,
        offset_y: f32,
        blur_radius: f32,
        spread_radius: f32,
        color: ColorRgba,
    }
    let cases = [
        Case {
            name: "rounded_1x",
            scale: 1.0,
            translate: (0.0, 0.0),
            clip: None,
            max_delta: 2,
            rect: LayoutRect { x: 32.0, y: 32.0, width: 120.0, height: 70.0 },
            radius: 10.0,
            offset_x: 2.0,
            offset_y: 4.0,
            blur_radius: 8.0,
            spread_radius: 0.0,
            color: ColorRgba::rgba(0, 0, 0, 180),
        },
        Case {
            name: "sharp_rect_1x_translucent",
            scale: 1.0,
            translate: (0.0, 0.0),
            clip: None,
            max_delta: 2,
            rect: LayoutRect { x: 30.0, y: 30.0, width: 110.0, height: 64.0 },
            radius: 0.0,
            offset_x: 0.0,
            offset_y: 6.0,
            blur_radius: 10.0,
            spread_radius: 2.0,
            color: ColorRgba::rgba(15, 23, 42, 160),
        },
        Case {
            name: "rounded_hidpi_2x_opaque",
            scale: 2.0,
            translate: (0.0, 0.0),
            clip: None,
            max_delta: 2,
            rect: LayoutRect { x: 24.0, y: 24.0, width: 96.0, height: 56.0 },
            radius: 8.0,
            offset_x: 1.5,
            offset_y: 3.0,
            blur_radius: 6.0,
            spread_radius: 0.0,
            color: ColorRgba::rgba(30, 64, 175, 255),
        },
        Case {
            name: "fractional_hidpi_1_5x_translucent",
            scale: 1.5,
            translate: (0.0, 0.0),
            clip: None,
            max_delta: 2,
            rect: LayoutRect { x: 28.0, y: 28.0, width: 110.0, height: 68.0 },
            radius: 8.0,
            offset_x: 2.0,
            offset_y: 4.0,
            blur_radius: 8.0,
            spread_radius: 0.0,
            color: ColorRgba::rgba(220, 38, 38, 96),
        },
        Case {
            name: "active_clip_rect_translucent",
            scale: 1.0,
            translate: (4.0, 6.0),
            clip: Some(Rect::from_xywh(16.0, 18.0, 140.0, 90.0)),
            max_delta: 2,
            rect: LayoutRect { x: 24.0, y: 24.0, width: 120.0, height: 70.0 },
            radius: 10.0,
            offset_x: 1.0,
            offset_y: 3.0,
            blur_radius: 8.0,
            spread_radius: 0.0,
            color: ColorRgba::rgba(16, 185, 129, 128),
        },
        // Skia's CPU `MaskFilter::blur` snaps `devRRect` bounds via `roundOut()` while
        // `draw_image_nine` with `FilterMode::Linear` preserves subpixel translation smoothly.
        Case {
            name: "fractional_ctm_translate",
            scale: 1.0,
            translate: (3.3, 5.7),
            clip: None,
            max_delta: 12,
            rect: LayoutRect { x: 24.0, y: 24.0, width: 120.0, height: 70.0 },
            radius: 10.0,
            offset_x: 1.0,
            offset_y: 3.0,
            blur_radius: 8.0,
            spread_radius: 0.0,
            color: ColorRgba::rgba(16, 185, 129, 128),
        },
    ];

    for c in cases {
        let w = (220.0 * c.scale) as i32;
        let h = (160.0 * c.scale) as i32;

        // 1. Nine-slice path via `draw_shadow_cached`.
        let mut s_nine = surfaces::raster_n32_premul((w, h)).expect("nine surface");
        s_nine.canvas().clear(Color::WHITE);
        s_nine.canvas().scale((c.scale, c.scale));
        s_nine.canvas().translate(c.translate);
        if let Some(clip) = c.clip {
            s_nine.canvas().clip_rect(clip, ClipOp::Intersect, true);
        }
        let mut caches = SkiaRendererCaches::new();
        let mut paints = FramePaints::new();
        draw_shadow_cached(
            s_nine.canvas(),
            &mut caches,
            &mut paints.shadow,
            &ShadowDrawParams {
                rect: c.rect,
                radius: c.radius,
                offset_x: c.offset_x,
                offset_y: c.offset_y,
                blur_radius: c.blur_radius,
                spread_radius: c.spread_radius,
                color: c.color,
                corner_curve: nativeview_tables::tables::CornerCurve::Circular,
            },
            true,
        );
        assert_eq!(
            caches.stats().shadow_tile_misses,
            1,
            "case `{}` must take 9-slice path",
            c.name
        );

        // 2. Direct `MaskFilter::blur` reference path.
        let mut s_ref = surfaces::raster_n32_premul((w, h)).expect("ref surface");
        s_ref.canvas().clear(Color::WHITE);
        s_ref.canvas().scale((c.scale, c.scale));
        s_ref.canvas().translate(c.translate);
        if let Some(clip) = c.clip {
            s_ref.canvas().clip_rect(clip, ClipOp::Intersect, true);
        }
        let sw = c.rect.width + c.spread_radius * 2.0;
        let sh = c.rect.height + c.spread_radius * 2.0;
        let sx = c.rect.x + c.offset_x - c.spread_radius;
        let sy = c.rect.y + c.offset_y - c.spread_radius;
        let clamped_r = if c.radius > 0.01 {
            (c.radius + c.spread_radius).max(0.0).min(sw * 0.5).min(sh * 0.5)
        } else {
            0.0
        };
        let mut ref_paint = Paint::default();
        ref_paint.set_anti_alias(true);
        ref_paint.set_style(PaintStyle::Fill);
        ref_paint.set_color(to_skia_color(c.color));
        ref_paint.set_mask_filter(MaskFilter::blur(
            BlurStyle::Normal,
            c.blur_radius * 0.5,
            true,
        ));
        s_ref.canvas().draw_rrect(
            RRect::new_rect_xy(Rect::from_xywh(sx, sy, sw, sh), clamped_r, clamped_r),
            &ref_paint,
        );

        let px_nine = read_surface_rgba(&mut s_nine, w, h);
        let px_ref = read_surface_rgba(&mut s_ref, w, h);
        let (delta, wx, wy, pa, pb) = max_channel_delta_at(&px_nine, &px_ref, w as usize);
        assert!(
            delta <= c.max_delta,
            "case `{}` max channel delta {delta} at ({wx},{wy}) nine={pa:?} ref={pb:?} exceeded tolerance {}",
            c.name,
            c.max_delta
        );

        // Exact exterior (top-left corner) and interior (shadow center) match.
        assert_eq!(&px_nine[0..4], &px_ref[0..4], "case `{}` exterior mismatch", c.name);
        if c.clip.is_none() {
            let cx = ((sx + sw * 0.5 + c.translate.0) * c.scale) as usize;
            let cy = ((sy + sh * 0.5 + c.translate.1) * c.scale) as usize;
            let idx = (cy * (w as usize) + cx) * 4;
            assert_eq!(
                &px_nine[idx..idx + 4],
                &px_ref[idx..idx + 4],
                "case `{}` interior center mismatch",
                c.name
            );
        }
    }
}

#[test]
fn nine_slice_shadow_falls_back_on_gpu_crisp_rotated_skewed_nonuniform_tiny_and_huge() {
    let color = ColorRgba::rgba(0, 0, 0, 150);
    let rect = LayoutRect { x: 20.0, y: 20.0, width: 120.0, height: 80.0 };

    // Unit checks on `plan_shadow_nine_slice`:
    assert!(plan_shadow_nine_slice(&[1.0, 0.0, 0.0, 1.0, 0.0, 0.0], false, 120.0, 80.0, 8.0, 0.0).is_none());
    assert!(plan_shadow_nine_slice(&[0.866, 0.5, -0.5, 0.866, 0.0, 0.0], false, 120.0, 80.0, 8.0, 8.0).is_none());
    assert!(plan_shadow_nine_slice(&[1.0, 0.0, 0.2, 1.0, 0.0, 0.0], false, 120.0, 80.0, 8.0, 8.0).is_none());
    assert!(plan_shadow_nine_slice(&[2.0, 0.0, 0.0, 1.0, 0.0, 0.0], false, 120.0, 80.0, 8.0, 8.0).is_none());
    assert!(plan_shadow_nine_slice(&[1.0, 0.0, 0.0, 1.0, 0.0, 0.0], true, 120.0, 80.0, 8.0, 8.0).is_none());
    // Tiny rect smaller than 2 * (pad + corner) + 1.
    assert!(plan_shadow_nine_slice(&[1.0, 0.0, 0.0, 1.0, 0.0, 0.0], false, 20.0, 20.0, 8.0, 8.0).is_none());
    // Huge blur exceeding MAX_SHADOW_TILE_SIDE (512).
    assert!(plan_shadow_nine_slice(&[1.0, 0.0, 0.0, 1.0, 0.0, 0.0], false, 1000.0, 1000.0, 8.0, 120.0).is_none());
    // Valid case succeeds and respects MAX_SHADOW_TILE_SIDE.
    let valid = plan_shadow_nine_slice(&[1.0, 0.0, 0.0, 1.0, 0.0, 0.0], false, 120.0, 80.0, 8.0, 8.0).expect("valid plan");
    assert!(valid.tile_side <= MAX_SHADOW_TILE_SIDE);

    // End-to-end canvas fallback checks: GPU flag false, rotated, tiny, and huge never insert tiles.
    let mut surface = surfaces::raster_n32_premul((200, 200)).expect("surface");
    let mut caches = SkiaRendererCaches::new();
    let mut paints = FramePaints::new();

    let shadow = |r, rad, oy, blur| ShadowDrawParams {
        rect: r,
        radius: rad,
        offset_x: 0.0,
        offset_y: oy,
        blur_radius: blur,
        spread_radius: 0.0,
        color,
        corner_curve: nativeview_tables::tables::CornerCurve::Circular,
    };

    // GPU canvas bypass (`use_nine_slice_cache = false`):
    draw_shadow_cached(surface.canvas(), &mut caches, &mut paints.shadow, &shadow(rect, 8.0, 4.0, 8.0), false);
    assert_eq!(caches.stats().shadow_tile_entries, 0);
    assert_eq!(caches.stats().shadow_tile_misses, 0);
    assert_eq!(caches.stats().mask_filter_misses, 1);

    surface.canvas().save();
    surface.canvas().rotate(15.0, None);
    draw_shadow_cached(surface.canvas(), &mut caches, &mut paints.shadow, &shadow(rect, 8.0, 4.0, 8.0), true);
    surface.canvas().restore();

    let tiny = LayoutRect { x: 20.0, y: 20.0, width: 16.0, height: 16.0 };
    draw_shadow_cached(surface.canvas(), &mut caches, &mut paints.shadow, &shadow(tiny, 4.0, 2.0, 8.0), true);

    let huge = LayoutRect { x: 0.0, y: 0.0, width: 800.0, height: 800.0 };
    draw_shadow_cached(surface.canvas(), &mut caches, &mut paints.shadow, &shadow(huge, 8.0, 0.0, 120.0), true);

    let st = caches.stats();
    assert_eq!(st.shadow_tile_entries, 0);
    assert_eq!(st.shadow_tile_misses, 0);
    assert!(st.mask_filter_misses >= 2, "fallback paths must use MaskFilter blur");
}

#[test]
fn nine_slice_shadow_cache_trims_on_memory_pressure() {
    let mut surface = CpuSkiaSurface::new(600, 600).expect("cpu surface");
    // Populate > MAX_SHADOW_TILE_BYTES / 2 (1 MiB) but < MAX_SHADOW_TILE_BYTES (2 MiB) of
    // 1-bpp Alpha8 tiles (8 large tiles, ~160–220 KiB each) so Moderate trim must evict.
    let mut ops = Vec::new();
    for i in 0..8u8 {
        ops.push(PaintOp::DrawShadow {
            rect: LayoutRect { x: 20.0, y: 20.0, width: 480.0, height: 480.0 },
            radius: 16.0 + f32::from(i) * 2.0,
            offset_x: 0.0,
            offset_y: 4.0,
            blur_radius: 56.0 + f32::from(i) * 2.0,
            spread_radius: 0.0,
            color: ColorRgba::rgba(0, 0, 0, 140),
            border_width: 0.0,
            inset: false,
            corner_curve: nativeview_tables::tables::CornerCurve::Circular,
        });
    }
    let dl = DisplayList { ops };
    surface
        .render_cached_with_plugins(&dl, 1.0, ColorRgba::WHITE, None)
        .expect("render");
    let before = surface.cache_stats();
    assert_eq!(before.shadow_tile_entries, 8);
    assert!(
        before.shadow_tile_bytes > MAX_SHADOW_TILE_BYTES / 2,
        "precondition: live shadow tile bytes ({}) must exceed Moderate trim cap ({})",
        before.shadow_tile_bytes,
        MAX_SHADOW_TILE_BYTES / 2
    );

    surface.trim_memory(MemoryPressureLevel::Moderate);
    let after_mod = surface.cache_stats();
    assert!(after_mod.shadow_tile_bytes <= MAX_SHADOW_TILE_BYTES / 2);
    assert!(after_mod.shadow_tile_bytes < before.shadow_tile_bytes);
    assert!(after_mod.shadow_tile_entries < before.shadow_tile_entries);

    surface.trim_memory(MemoryPressureLevel::Background);
    assert_eq!(surface.cache_stats().shadow_tile_entries, 0);
    assert_eq!(surface.cache_stats().shadow_tile_bytes, 0);

    // Re-populate and verify Critical also clears.
    surface
        .render_cached_with_plugins(&dl, 1.0, ColorRgba::WHITE, None)
        .expect("re-render");
    assert_eq!(surface.cache_stats().shadow_tile_entries, 8);
    surface.trim_memory(MemoryPressureLevel::Critical);
    assert_eq!(surface.cache_stats().shadow_tile_entries, 0);
    assert_eq!(surface.cache_stats().shadow_tile_bytes, 0);
}

#[test]
fn nine_slice_shadow_cache_enforces_entry_and_byte_caps() {
    let ctm = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

    // 1. Entry cap (`MAX_SHADOW_TILES`): insert MAX_SHADOW_TILES + 20 small distinct tiles
    //    (varying blur × radius on a grid so total bytes stay well below `MAX_SHADOW_TILE_BYTES`).
    let mut entry_caches = SkiaRendererCaches::new();
    let total = MAX_SHADOW_TILES + 20;
    for i in 0..total {
        let blur = 2.0 + ((i % 16) as f32) * 0.5;
        let radius = 1.0 + ((i / 16) as f32) * 1.0;
        let plan = plan_shadow_nine_slice(&ctm, false, 200.0, 200.0, radius, blur)
            .expect("small tile plan");
        assert!(entry_caches.get_or_create_shadow_tile(&plan).is_some());
    }
    let st_entry = entry_caches.stats();
    assert_eq!(st_entry.shadow_tile_entries, MAX_SHADOW_TILES);
    assert!(st_entry.shadow_tile_bytes <= MAX_SHADOW_TILE_BYTES);
    assert!(st_entry.evictions >= 20);

    // 2. Byte cap (`MAX_SHADOW_TILE_BYTES`): insert large ~220 KiB tiles exceeding 2 MiB
    //    while staying well below `MAX_SHADOW_TILES`.
    let mut byte_caches = SkiaRendererCaches::new();
    for i in 0..16u32 {
        let radius = 8.0 + (i as f32) * 2.0;
        let plan = plan_shadow_nine_slice(&ctm, false, 600.0, 600.0, radius, 70.0)
            .expect("large tile plan");
        assert!(byte_caches.get_or_create_shadow_tile(&plan).is_some());
    }
    let st_byte = byte_caches.stats();
    assert!(st_byte.shadow_tile_bytes <= MAX_SHADOW_TILE_BYTES);
    assert!(st_byte.shadow_tile_entries < 16, "byte cap must evict older large tiles");
    assert!(st_byte.evictions >= 1);
}
