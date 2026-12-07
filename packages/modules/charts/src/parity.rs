//! Canonical `160x96` cross-host visual parity fixtures and pixel-probe verifiers shared by Skia,
//! Web SVG, Apple CoreGraphics, SwiftUI, Flutter, Android Views, Jetpack Compose, GTK4 Cairo,
//! Qt 6 QPainter, and Windows Direct2D.
//!
//! Each fixture uses [`ChartPalette::DEFAULT_DARK`], explicit bounds, and zero font-metric
//! dependent labels so every pixel across all 10 renderers is deterministic geometry + sRGB color
//! + Porter-Duff SrcOver blending.

use nativeview_store::Rgba;

use crate::{
    ChartColorSlot, ChartHeatmapCell, ChartPalette, ChartReferenceLine, ChartSeries, ChartSpec,
};

/// Canonical cross-host parity surface width in logical pixels.
pub const PARITY_WIDTH: u32 = 160;
/// Canonical cross-host parity surface height in logical pixels.
pub const PARITY_HEIGHT: u32 = 96;

/// Canonical palette shared across every host parity fixture (`ChartPalette::DEFAULT_DARK`).
#[inline]
pub const fn canonical_parity_palette() -> ChartPalette {
    ChartPalette::DEFAULT_DARK
}

/// Canonical 160x96 `StackedBar` fixture: 2 categories, 2 stacked series (`Series0`, `Series1`),
/// grid lines enabled, explicit `y ∈ [0, 100]`, and solid `Threshold` reference line at `y = 90`.
///
/// Plot rect on every host: `(10, 12, 134, 74)` (`bottom = 86`).
pub fn canonical_stacked_bar_spec() -> ChartSpec {
    ChartSpec::stacked_bar()
        .show_axes(false)
        .show_grid(true)
        .show_legend(false)
        .y_bounds(Some(0.0), Some(100.0))
        .series(ChartSeries::from_ys("", ChartColorSlot::Series0, [40.0, 20.0]))
        .series(ChartSeries::from_ys("", ChartColorSlot::Series1, [40.0, 60.0]))
        .reference_line(ChartReferenceLine {
            dashed: false,
            ..ChartReferenceLine::y_threshold(90.0, "")
        })
}

/// Canonical 160x96 `Area` fixture: single `Series0` curve `[20, 80, 80]` with `area_fill = true`,
/// explicit `y ∈ [0, 100]`, exercising translucent `0.16` polygon fill and 2px round-join polyline.
///
/// Plot rect on every host: `(10, 12, 134, 74)` (`bottom = 86`).
pub fn canonical_area_spec() -> ChartSpec {
    ChartSpec::area()
        .show_axes(false)
        .show_grid(false)
        .show_legend(false)
        .y_bounds(Some(0.0), Some(100.0))
        .series(ChartSeries::from_ys("", ChartColorSlot::Series0, [20.0, 80.0, 80.0]).area_fill(true))
}

/// Canonical 160x96 `Heatmap` fixture: 2x2 grid (`Series0`, `Series1`, `Series2`, `Series4`),
/// exercising `0.28` alpha cell fills, `0.80` strokes, `rx = 4` rounded rects, and 2px gaps.
///
/// Plot rect on every host: `(12, 12, 136, 72)`.
pub fn canonical_heatmap_spec() -> ChartSpec {
    ChartSpec::heatmap()
        .show_axes(false)
        .show_grid(false)
        .show_legend(false)
        .heatmap_cell(ChartHeatmapCell::new(0, 0, 1.0, ChartColorSlot::Series0))
        .heatmap_cell(ChartHeatmapCell::new(0, 1, 2.0, ChartColorSlot::Series1))
        .heatmap_cell(ChartHeatmapCell::new(1, 0, 3.0, ChartColorSlot::Series2))
        .heatmap_cell(ChartHeatmapCell::new(1, 1, 4.0, ChartColorSlot::Series4))
}

/// Source-over blends opaque `src` scaled by `alpha` over opaque `dst`.
#[inline]
pub fn blend_over(dst: Rgba, src: Rgba, alpha: f32) -> [u8; 4] {
    let a = ((255.0 * alpha).round().clamp(0.0, 255.0)) as u32;
    let inv = 255 - a;
    let mix = |s: u8, d: u8| -> u8 { ((u32::from(s) * a + u32::from(d) * inv + 127) / 255) as u8 };
    [mix(src.r(), dst.r()), mix(src.g(), dst.g()), mix(src.b(), dst.b()), 255]
}

#[inline]
fn rgba_arr(c: Rgba) -> [u8; 4] {
    [c.r(), c.g(), c.b(), c.a()]
}

fn check_probes(
    name: &str,
    rgba: &[u8],
    probes: &[(&str, u32, u32, [u8; 4])],
    tol: u8,
) -> Result<(), String> {
    let expected_len = (PARITY_WIDTH * PARITY_HEIGHT * 4) as usize;
    if rgba.len() != expected_len {
        return Err(format!("{name}: expected {expected_len} RGBA bytes, got {}", rgba.len()));
    }
    for &(label, x, y, exp) in probes {
        let idx = ((y * PARITY_WIDTH + x) * 4) as usize;
        let got = [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]];
        let ok = got[0].abs_diff(exp[0]) <= tol
            && got[1].abs_diff(exp[1]) <= tol
            && got[2].abs_diff(exp[2]) <= tol
            && got[3].abs_diff(exp[3]) <= tol;
        if !ok {
            return Err(format!(
                "{name} probe '{label}' at ({x},{y}): got rgba({},{},{},{}) expected rgba({},{},{},{}) +/-{tol}",
                got[0], got[1], got[2], got[3], exp[0], exp[1], exp[2], exp[3]
            ));
        }
    }
    Ok(())
}

/// Verifies an unpremultiplied `160x96` RGBA buffer against the canonical `StackedBar` probes.
pub fn verify_canonical_stacked_bar(rgba: &[u8], tol: u8) -> Result<(), String> {
    let p = canonical_parity_palette();
    let bg = rgba_arr(p.bg);
    let s0 = rgba_arr(p.series[0]);
    let s1 = rgba_arr(p.series[1]);
    let th = rgba_arr(p.threshold);
    check_probes(
        "stacked_bar_160x96",
        rgba,
        &[
            ("corner_transparent", 0, 0, [0, 0, 0, 0]),
            ("top_bg_strip", 80, 4, bg),
            ("sky_above_bars", 43, 15, bg),
            ("cat0_series0", 43, 71, s0),
            ("cat0_series1", 43, 41, s1),
            ("cat1_series0", 110, 79, s0),
            ("cat1_series1", 110, 49, s1),
            ("inter_bar_bg", 77, 60, bg),
            ("threshold_line", 110, 19, th),
        ],
        tol,
    )
}

/// Verifies an unpremultiplied `160x96` RGBA buffer against the canonical `Area` probes.
pub fn verify_canonical_area(rgba: &[u8], tol: u8) -> Result<(), String> {
    let p = canonical_parity_palette();
    let bg = rgba_arr(p.bg);
    let s0 = rgba_arr(p.series[0]);
    let fill = blend_over(p.bg, p.series[0], 0.16);
    check_probes(
        "area_160x96",
        rgba,
        &[
            ("corner_transparent", 0, 0, [0, 0, 0, 0]),
            ("top_bg_strip", 80, 4, bg),
            ("above_ramp_bg", 24, 20, bg),
            ("flat_top_stroke", 110, 26, s0),
            ("area_fill_interior", 110, 56, fill),
            ("below_plot_bg", 110, 91, bg),
        ],
        tol,
    )
}

/// Verifies an unpremultiplied `160x96` RGBA buffer against the canonical `Heatmap` probes.
pub fn verify_canonical_heatmap(rgba: &[u8], tol: u8) -> Result<(), String> {
    let p = canonical_parity_palette();
    let bg = rgba_arr(p.bg);
    check_probes(
        "heatmap_160x96",
        rgba,
        &[
            ("corner_transparent", 0, 0, [0, 0, 0, 0]),
            ("top_bg_strip", 80, 4, bg),
            ("cell_0_0_series0", 45, 29, blend_over(p.bg, p.series[0], 0.28)),
            ("cell_0_1_series1", 114, 29, blend_over(p.bg, p.series[1], 0.28)),
            ("cell_1_0_series2", 45, 66, blend_over(p.bg, p.series[2], 0.28)),
            ("cell_1_1_series4", 114, 66, blend_over(p.bg, p.series[4], 0.28)),
            ("center_gap_bg", 79, 47, bg),
        ],
        tol,
    )
}
