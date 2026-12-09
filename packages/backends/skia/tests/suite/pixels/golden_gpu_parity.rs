//! Native `CpuSkiaSurface` and real macOS Metal GPU (`--features skia-metal`)
//! RGBA alpha readback & deterministic golden diff parity tests.

use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{CpuSkiaSurface, DisplayList, GpuSurfaceBackend, PaintOp, PixelBuffer};
use nativeview_engine::LayoutRect;
use nativeview_golden::{decode_png, encode_png};

use crate::golden_support::rgba;

fn build_alpha_preservation_display_list() -> DisplayList {
    DisplayList {
        ops: vec![
            // Semi-transparent blue rectangle (alpha = 128).
            PaintOp::FillRoundedRect {
                rect: LayoutRect {
                    x: 16.0,
                    y: 16.0,
                    width: 64.0,
                    height: 64.0,
                },
                radius: 0.0,
                color: ColorRgba::rgba(37, 99, 235, 128),
            },
            // Opaque emerald rectangle (alpha = 255).
            PaintOp::FillRoundedRect {
                rect: LayoutRect {
                    x: 96.0,
                    y: 16.0,
                    width: 64.0,
                    height: 64.0,
                },
                radius: 0.0,
                color: ColorRgba::rgba(16, 185, 129, 255),
            },
        ],
    }
}

#[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
fn build_rich_overlap_display_list() -> DisplayList {
    use nativeview_tables::paint::{BackgroundFill, GradientStop, LinearGradient};

    DisplayList {
        ops: vec![
            PaintOp::DrawShadow {
                rect: LayoutRect {
                    x: 20.0,
                    y: 20.0,
                    width: 140.0,
                    height: 90.0,
                },
                radius: 12.0,
                offset_x: 0.0,
                offset_y: 4.0,
                blur_radius: 10.0,
                spread_radius: 0.0,
                color: ColorRgba::rgba(0, 0, 0, 96),
                border_width: 0.0,
                inset: false,
                corner_curve: nativeview_tables::tables::CornerCurve::Circular,
            },
            PaintOp::FillRoundedRectGradient {
                rect: LayoutRect {
                    x: 20.0,
                    y: 20.0,
                    width: 140.0,
                    height: 90.0,
                },
                radius: 12.0,
                gradient: BackgroundFill::Linear(LinearGradient {
                    angle_deg: 135.0,
                    stops: vec![
                        GradientStop::new(0.0, ColorRgba::rgba(37, 99, 235, 255)),
                        GradientStop::new(1.0, ColorRgba::rgba(139, 92, 246, 255)),
                    ]
                    .into(),
                }),
                corner_curve: nativeview_tables::tables::CornerCurve::Circular,
            },
            // Overlapping isolated opacity group (tested strictly on CPU Skia vs Metal GPU).
            PaintOp::SaveOpacity(0.65),
            PaintOp::FillRoundedRect {
                rect: LayoutRect {
                    x: 70.0,
                    y: 40.0,
                    width: 80.0,
                    height: 55.0,
                },
                radius: 10.0,
                color: ColorRgba::rgba(244, 63, 94, 255),
            },
            PaintOp::FillRoundedRect {
                rect: LayoutRect {
                    x: 100.0,
                    y: 55.0,
                    width: 80.0,
                    height: 55.0,
                },
                radius: 10.0,
                color: ColorRgba::rgba(250, 204, 21, 255),
            },
            PaintOp::Restore,
        ],
    }
}

#[test]
fn cpu_skia_surface_preserves_rgba_alpha_and_golden_png_roundtrip() {
    let dl = build_alpha_preservation_display_list();
    let mut cpu = CpuSkiaSurface::new(180, 96).expect("CpuSkiaSurface");
    cpu.render_cached_with_plugins(&dl, 1.0, ColorRgba::TRANSPARENT, None)
        .expect("render alpha dl");

    let mut fb = PixelBuffer::new_transparent_rgba(180, 96);
    cpu.copy_to_pixel_buffer(&mut fb).expect("readback");

    // Transparent corner -> alpha == 0.
    assert_eq!(fb.get_alpha(4, 4), Some(0));
    // Semi-transparent blue card center -> alpha == 128 (within +-1 unpremul rounding).
    let semi_a = fb.get_alpha(48, 48).expect("semi alpha");
    assert!(
        semi_a.abs_diff(128) <= 1,
        "expected semi-transparent alpha ~128, got {semi_a}"
    );
    let semi_rgb = fb.get_rgb(48, 48).expect("semi rgb");
    assert!(
        semi_rgb.0.abs_diff(37) <= 2
            && semi_rgb.1.abs_diff(99) <= 2
            && semi_rgb.2.abs_diff(235) <= 2,
        "expected unpremul RGB ~(37,99,235), got {semi_rgb:?}"
    );
    // Opaque emerald card center -> alpha == 255.
    assert_eq!(fb.get_alpha(128, 48), Some(255));
    assert_eq!(fb.get_rgb(128, 48), Some((16, 185, 129)));

    // Lossless RGBA PNG round-trip.
    let image = rgba(&fb);
    let decoded = decode_png(&encode_png(image.view()).expect("encode RGBA PNG")).expect("decode");
    assert_eq!(decoded, image, "RGBA PNG roundtrip must be exact");
}

#[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
#[test]
fn metal_gpu_preserves_rgba_alpha_and_matches_cpu_skia_golden_parity() {
    use nativeview_backend_skia::gpu::{GpuBackendKind, GpuSurface, GpuSurfaceConfig};
    use nativeview_golden::{GoldenDiffConfig, diff_rgba};

    let make_metal = |w: u32, h: u32| {
        let surface = GpuSurface::new(GpuSurfaceConfig {
            width: w,
            height: h,
            scale_factor: 1.0,
            preferred_backend: GpuBackendKind::Metal,
            allow_cpu_fallback: false,
            vsync: false,
            swapchain_image_count: 2,
        })
        .expect("real macOS Metal offscreen surface");
        assert_eq!(surface.kind(), GpuBackendKind::Metal);
        surface
    };

    // 1. Alpha preservation parity between CpuSkiaSurface and real Metal GPU (`GaneshPresenter`).
    let alpha_dl = build_alpha_preservation_display_list();
    let mut cpu_alpha = CpuSkiaSurface::new(180, 96).expect("cpu alpha");
    cpu_alpha
        .render_cached_with_plugins(&alpha_dl, 1.0, ColorRgba::TRANSPARENT, None)
        .expect("cpu alpha render");
    let mut cpu_alpha_fb = PixelBuffer::new_transparent_rgba(180, 96);
    cpu_alpha
        .copy_to_pixel_buffer(&mut cpu_alpha_fb)
        .expect("cpu alpha readback");

    let mut metal_alpha = make_metal(180, 96);
    metal_alpha
        .render_cached_with_plugins(&alpha_dl, 1.0, ColorRgba::TRANSPARENT, None)
        .expect("metal alpha render");
    let mut metal_alpha_fb = PixelBuffer::new_transparent_rgba(180, 96);
    metal_alpha
        .copy_to_pixel_buffer(&mut metal_alpha_fb)
        .expect("metal alpha readback");

    assert_eq!(metal_alpha_fb.get_alpha(4, 4), Some(0));
    let metal_semi_a = metal_alpha_fb.get_alpha(48, 48).expect("metal semi alpha");
    assert!(
        metal_semi_a.abs_diff(128) <= 1,
        "Metal GPU must preserve semi-transparent alpha ~128, got {metal_semi_a}"
    );
    assert_eq!(metal_alpha_fb.get_alpha(128, 48), Some(255));

    let alpha_rep = diff_rgba(
        rgba(&cpu_alpha_fb).view(),
        rgba(&metal_alpha_fb).view(),
        &GoldenDiffConfig::strict().with_max_channel_delta(1),
        None,
    )
    .expect("cpu vs metal alpha diff");
    assert!(
        alpha_rep.passed,
        "CPU Skia vs Metal GPU alpha readback must match within <=1 LSB: {alpha_rep:?}"
    );

    // 2. Overlapping isolated opacity groups + shadow + rounded gradient golden parity.
    let rich_dl = build_rich_overlap_display_list();
    let mut cpu_rich = CpuSkiaSurface::new(200, 140).expect("cpu rich");
    cpu_rich
        .render_cached_with_plugins(&rich_dl, 1.0, ColorRgba::TRANSPARENT, None)
        .expect("cpu rich render");
    let mut cpu_rich_fb = PixelBuffer::new_transparent_rgba(200, 140);
    cpu_rich
        .copy_to_pixel_buffer(&mut cpu_rich_fb)
        .expect("cpu rich readback");

    let mut metal_rich = make_metal(200, 140);
    metal_rich
        .render_cached_with_plugins(&rich_dl, 1.0, ColorRgba::TRANSPARENT, None)
        .expect("metal rich render");
    let mut metal_rich_fb = PixelBuffer::new_transparent_rgba(200, 140);
    metal_rich
        .copy_to_pixel_buffer(&mut metal_rich_fb)
        .expect("metal rich readback");

    // Ganesh and the CPU rasterizer compute different coverage for a couple of rounded-corner
    // anti-aliasing pixels that the 3x3 AA detector cannot classify (measured: 2 px at the
    // yellow card's bottom-left corner), so this parity check opts into an explicit 4 px budget.
    let rich_rep = diff_rgba(
        rgba(&cpu_rich_fb).view(),
        rgba(&metal_rich_fb).view(),
        &GoldenDiffConfig::cross_os_perceptual().with_max_mismatch_pixels(4),
        None,
    )
    .expect("cpu vs metal rich diff");
    assert!(
        rich_rep.passed,
        "CPU Skia vs Metal GPU rich overlap scene must pass perceptual golden parity: {rich_rep:?}"
    );
}
