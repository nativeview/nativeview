//! Unit tests for `ContextOptions` tuning and live macOS Metal GPU cold-vs-warm PSO latency
//! verification.

use skia_safe::gpu::ganesh::context_options::Enable;

use super::{
    tuned_context_options, GLYPH_CACHE_TEXTURE_MAX_BYTES, RUNTIME_PROGRAM_CACHE_SIZE,
};

#[test]
fn tuned_context_options_sets_expected_ganesh_defaults() {
    let opts = tuned_context_options();
    assert_eq!(opts.reduce_ops_task_splitting, Enable::Yes);
    assert!(opts.allow_path_mask_caching);
    assert_eq!(opts.glyph_cache_texture_maximum_bytes, GLYPH_CACHE_TEXTURE_MAX_BYTES);
    assert_eq!(opts.allow_multiple_glyph_cache_textures, Enable::Yes);
    assert_eq!(opts.runtime_program_cache_size, RUNTIME_PROGRAM_CACHE_SIZE);
    assert!(opts.suppress_prints);
}

#[cfg(all(feature = "skia-metal", target_os = "macos"))]
mod metal_bench {
    use std::time::Instant;

    use nativeview_abi::ColorRgba;
    use nativeview_engine::LayoutRect;
    use nativeview_tables::paint::{BackgroundFill, GradientStop, LinearGradient};
    use nativeview_tables::tables::CornerCurve;

    use crate::gpu::metal::MetalSwapchain;
    use crate::gpu::{GpuBackendKind, GpuFramePresenter, GpuSurfaceConfig};
    use crate::{DisplayList, PaintOp, TextAlign};

    fn realistic_ui_display_list() -> DisplayList {
        let mut ops = Vec::with_capacity(64);
        // Header bar with linear gradient fill.
        ops.push(PaintOp::FillRoundedRectGradient {
            rect: LayoutRect { x: 0.0, y: 0.0, width: 800.0, height: 56.0 },
            radius: 0.0,
            gradient: BackgroundFill::Linear(LinearGradient {
                angle_deg: 90.0,
                stops: vec![
                    GradientStop { offset: 0.0, color: ColorRgba::rgb(30, 58, 138) },
                    GradientStop { offset: 1.0, color: ColorRgba::rgb(109, 40, 217) },
                ]
                .into(),
            }),
            corner_curve: CornerCurve::Circular,
        });
        ops.push(PaintOp::DrawText {
            rect: LayoutRect { x: 20.0, y: 14.0, width: 320.0, height: 28.0 },
            text: "NativeView Metal PSO Warmup Benchmark".to_string(),
            font_size: 18.0,
            font_weight: 600,
            text_align: TextAlign::Left,
            color: ColorRgba::WHITE,
        });

        // Grid of 6 cards with shadows, rounded fills, crisp borders, clipped opacity layers, and text.
        for idx in 0..6u32 {
            let col = (idx % 3) as f32;
            let row = (idx / 3) as f32;
            let x = 24.0 + col * 256.0;
            let y = 80.0 + row * 220.0;
            let card = LayoutRect { x, y, width: 236.0, height: 196.0 };

            ops.push(PaintOp::DrawShadow {
                rect: card,
                radius: 14.0,
                offset_x: 0.0,
                offset_y: 6.0,
                blur_radius: 16.0,
                spread_radius: 0.0,
                color: ColorRgba::rgba(0, 0, 0, 72),
                border_width: 0.0,
                inset: false,
                corner_curve: CornerCurve::Circular,
            });
            ops.push(PaintOp::FillRoundedRect {
                rect: card,
                radius: 14.0,
                color: ColorRgba::rgb(24, 28, 38),
            });
            ops.push(PaintOp::StrokeRoundedRect {
                rect: card,
                radius: 14.0,
                width: 1.5,
                color: ColorRgba::rgba(148, 163, 184, 96),
            });
            ops.push(PaintOp::PushClip { rect: card, radius: 14.0 });
            ops.push(PaintOp::SaveOpacity(0.85));
            ops.push(PaintOp::FillRoundedRectGradient {
                rect: LayoutRect { x: x + 16.0, y: y + 16.0, width: 204.0, height: 76.0 },
                radius: 8.0,
                gradient: BackgroundFill::Linear(LinearGradient {
                    angle_deg: 135.0,
                    stops: vec![
                        GradientStop { offset: 0.0, color: ColorRgba::rgb(37, 99, 235) },
                        GradientStop { offset: 1.0, color: ColorRgba::rgb(16, 185, 129) },
                    ]
                    .into(),
                }),
                corner_curve: CornerCurve::Circular,
            });
            ops.push(PaintOp::Restore);
            ops.push(PaintOp::DrawText {
                rect: LayoutRect { x: x + 16.0, y: y + 108.0, width: 204.0, height: 26.0 },
                text: format!("Card #{idx} — Metal Ganesh"),
                font_size: 15.0,
                font_weight: 500,
                text_align: TextAlign::Left,
                color: ColorRgba::rgb(241, 245, 249),
            });
            ops.push(PaintOp::DrawText {
                rect: LayoutRect { x: x + 16.0, y: y + 140.0, width: 204.0, height: 40.0 },
                text: "Rounded rect, border, gradient, blur shadow & clipped alpha.".to_string(),
                font_size: 12.0,
                font_weight: 400,
                text_align: TextAlign::Left,
                color: ColorRgba::rgb(148, 163, 184),
            });
            ops.push(PaintOp::PopClip);
        }

        DisplayList { ops }
    }

    fn measure_metal_presenter(warmup: bool, dl: &DisplayList) -> (u128, u128, Vec<u128>) {
        let cfg = GpuSurfaceConfig {
            width: 800,
            height: 600,
            scale_factor: 2.0,
            preferred_backend: GpuBackendKind::Metal,
            allow_cpu_fallback: false,
            ..Default::default()
        };
        let t_init = Instant::now();
        let mut sw = MetalSwapchain::new_offscreen_with_warmup(cfg, warmup)
            .expect("macOS Metal offscreen swapchain must initialize on hardware GPU");
        let init_us = t_init.elapsed().as_micros();

        let clear = ColorRgba::rgb(11, 15, 25);
        let t0 = Instant::now();
        sw.execute_frame(dl, 2.0, clear, None).expect("frame_0");
        let frame_0_us = t0.elapsed().as_micros();

        let mut warm = Vec::with_capacity(8);
        for _ in 0..8 {
            let t = Instant::now();
            sw.execute_frame(dl, 2.0, clear, None).expect("warm frame");
            warm.push(t.elapsed().as_micros());
        }
        (init_us, frame_0_us, warm)
    }

    fn median_u128(mut v: Vec<u128>) -> u128 {
        v.sort_unstable();
        let mid = v.len() / 2;
        if v.len() % 2 == 0 {
            (v[mid - 1] + v[mid]) / 2
        } else {
            v[mid]
        }
    }

    #[test]
    fn metal_pso_warmup_measures_cold_vs_warm_frame_latency() {
        let dl = realistic_ui_display_list();
        // One-time process init (Metal device, OS Metal shader binary cache, and CosmicText font
        // DB). The subsequent A/B/B/A trials measure Skia's per-`DirectContext` in-memory PSO
        // cache population after OS Metal shader binary cache warmup, using interleaved order to
        // cancel thermal/clock drift across trials.
        let _ = measure_metal_presenter(false, &dl);

        // Interleaved A/B/B/A schedule (2 pairs = 4 trials: cold, warm, warm, cold).
        let schedule = [false, true, true, false];
        let mut cold_inits = Vec::with_capacity(2);
        let mut cold_f0s = Vec::with_capacity(2);
        let mut cold_warms = Vec::with_capacity(2);
        let mut warm_inits = Vec::with_capacity(2);
        let mut warm_f0s = Vec::with_capacity(2);
        let mut warm_warms = Vec::with_capacity(2);

        for (trial, warmup) in schedule.into_iter().enumerate() {
            let (init_us, f0_us, steady) = measure_metal_presenter(warmup, &dl);
            let steady_med_us = median_u128(steady);
            let label = if warmup { "warm" } else { "cold" };
            eprintln!(
                "[metal-pso-bench] trial={trial} ({label}): init={init_us}us frame_0={f0_us}us warm_med={steady_med_us}us"
            );
            if warmup {
                warm_inits.push(init_us);
                warm_f0s.push(f0_us);
                warm_warms.push(steady_med_us);
            } else {
                cold_inits.push(init_us);
                cold_f0s.push(f0_us);
                cold_warms.push(steady_med_us);
            }
        }

        let cold_init_med = median_u128(cold_inits);
        let cold_f0_med = median_u128(cold_f0s);
        let cold_warm_med = median_u128(cold_warms);
        let warm_init_med = median_u128(warm_inits);
        let warm_f0_med = median_u128(warm_f0s);
        let warm_warm_med = median_u128(warm_warms);

        eprintln!(
            "[metal-pso-bench] A/B/B/A median cold(no warmup): init={cold_init_med}us frame_0={cold_f0_med}us warm_med={cold_warm_med}us"
        );
        eprintln!(
            "[metal-pso-bench] A/B/B/A median warm(warmup):    init={warm_init_med}us frame_0={warm_f0_med}us warm_med={warm_warm_med}us"
        );

        assert!(cold_f0_med > 0, "cold frame_0 must execute on Metal GPU");
        assert!(warm_f0_med > 0, "warmed frame_0 must execute on Metal GPU");
        assert!(warm_warm_med > 0, "steady-state frames must execute on Metal GPU");
    }
}
