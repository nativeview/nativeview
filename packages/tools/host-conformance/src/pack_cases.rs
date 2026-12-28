//! Opt-in pack-level module conformance cases (`feature = "pack-probes"`, `docs/BACKLOG.md`).
//!
//! Runs strictly outside the zero-module backend conformance loop (`cases()`), verifying
//! single-sourced cross-host rendering parity for optional capability modules (`nv.canvas`,
//! `nv.svg`, `nv.shader`, `nv.gauge`, `nv.chart`) over the exact same `NV02` + `Probe` contract.

use nativeview_abi::ColorRgba;
use nativeview_canvas::{Canvas, parity::canonical_parity_96x96_draw_list};
use nativeview_charts::{
    Chart,
    parity::{
        PARITY_HEIGHT, PARITY_WIDTH, blend_over, canonical_heatmap_spec, canonical_parity_palette,
        canonical_stacked_bar_spec,
    },
};
use nativeview_gauge::{GaugeStyle, GaugeValue};
use nativeview_shader::{
    SHADER_FLAG_CLIP_TO_BOUNDS, Shader, ShaderPreset, ShaderUniforms, eval_preset_rgba,
};
use nativeview_store::{FlatResource, Length, NodeId, Rgba, ValidatedWords};
use nativeview_svg::{Paint, Svg, SvgPicture, VectorPathCmd, VectorShape};
use nativeview_tables::tables::{Direction, Layout, Typography, Visual};

use crate::builder::CaseBuilder;
use crate::model::CaseVector;

const BG_DARK: Rgba = Rgba::rgb(15, 23, 42);
const BLUE: Rgba = Rgba::rgb(37, 99, 235);
const GREEN: Rgba = Rgba::rgb(16, 185, 129);
const GOLD: Rgba = Rgba::rgb(245, 158, 11);

/// Every opt-in pack-level module conformance case, in run order.
#[must_use]
pub fn pack_cases() -> Vec<CaseVector> {
    vec![
        canvas_parity_96x96(),
        svg_tint_and_rtl_mirror(),
        shader_presets_and_uniforms(),
        gauge_linear_fill(),
        charts_stacked_bar_and_heatmap(),
    ]
}

/// Canonical 12-op, 68-word 96x96 `nv.canvas` cross-host parity scene.
fn canvas_parity_96x96() -> CaseVector {
    let mut b = CaseBuilder::new("pack/canvas_parity_96x96", 96.0, 96.0);
    let draw_list = canonical_parity_96x96_draw_list();
    let node = b.frame(|tx| {
        let root = tx.create();
        tx.edit::<Layout>(root).width(Length::points(96.0)).height(Length::points(96.0));
        tx.edit::<Canvas>(root).draw_list_ephemeral(&draw_list).generation(1);
        tx.set_children(NodeId::ROOT, &[root]);
        root
    });
    b.expect_frames(&[node])
        .expect_pixel(2.0, 2.0, Rgba::rgb(10, 20, 30))
        .expect_pixel(16.0, 16.0, Rgba::rgb(220, 38, 38))
        .expect_pixel(46.0, 16.0, Rgba::rgb(16, 185, 129))
        .expect_pixel(34.0, 4.0, Rgba::rgb(10, 20, 30))
        .expect_pixel(76.0, 16.0, Rgba::rgb(37, 99, 235))
        .expect_pixel(16.0, 34.0, Rgba::rgb(133, 138, 143))
        .expect_pixel(48.0, 42.0, Rgba::rgb(245, 158, 11))
        .expect_pixel(84.0, 80.0, Rgba::rgb(251, 146, 60))
        .expect_pixel(25.0, 80.0, Rgba::rgb(255, 255, 255))
        .expect_pixel(50.0, 80.0, Rgba::rgb(10, 20, 30))
        .expect_pixel(60.0, 80.0, Rgba::rgb(56, 189, 248));
    b.finish()
}

/// `nv.svg` inherited `currentColor`, explicit `tint` override, fixed accent preservation,
/// and `mirror_directional` horizontal flipping when toggling `LayoutDirection::Rtl`.
fn svg_tint_and_rtl_mirror() -> CaseVector {
    let mut b = CaseBuilder::new("pack/svg_tint_and_rtl_mirror", 120.0, 60.0);
    // Asymmetric directional block on the left (x = 8..48, y = 8..52) using `currentColor`,
    // plus a fixed-color gold square in the lower-right (x = 76..108, y = 12..48).
    let left_block = VectorShape::filled(
        vec![
            VectorPathCmd::MoveTo(8.0, 8.0),
            VectorPathCmd::LineTo(48.0, 8.0),
            VectorPathCmd::LineTo(48.0, 52.0),
            VectorPathCmd::LineTo(8.0, 52.0),
            VectorPathCmd::Close,
        ],
        Paint::CURRENT_COLOR,
    );
    let fixed_badge = VectorShape::filled(
        vec![
            VectorPathCmd::MoveTo(76.0, 12.0),
            VectorPathCmd::LineTo(108.0, 12.0),
            VectorPathCmd::LineTo(108.0, 48.0),
            VectorPathCmd::LineTo(76.0, 48.0),
            VectorPathCmd::Close,
        ],
        Paint::Color(ColorRgba::rgb(GOLD.r(), GOLD.g(), GOLD.b())),
    );
    let pic = SvgPicture::new((0.0, 0.0, 120.0, 60.0), vec![left_block, fixed_badge]);

    let (root, svg_node) = b.frame(|tx| {
        let root = tx.create();
        tx.edit::<Layout>(root)
            .width(Length::points(120.0))
            .height(Length::points(60.0))
            .direction(Direction::Ltr);
        tx.edit::<Visual>(root).background(BG_DARK);
        tx.edit::<Typography>(root).color(BLUE);

        let node = tx.create();
        tx.edit::<Layout>(node).width(Length::points(120.0)).height(Length::points(60.0));
        tx.edit::<Svg>(node)
            .picture(Some(&pic))
            .tint(None)
            .mirror_directional(true);
        tx.set_children(root, &[node]);
        tx.set_children(NodeId::ROOT, &[root]);
        (root, node)
    });

    // Frame 0: LTR + inherited ancestor `Typography::color` (BLUE) on left, fixed GOLD on right.
    b.expect_frames(&[svg_node])
        .expect_pixel(28.0, 30.0, BLUE)
        .expect_pixel(92.0, 30.0, GOLD)
        .expect_pixel(60.0, 30.0, BG_DARK);

    // Frame 1: explicit `Svg::tint = GREEN` recolors only `currentColor`; fixed GOLD stays intact.
    b.frame(|tx| {
        tx.edit::<Svg>(svg_node).tint(Some(GREEN));
    });
    b.expect_pixel(28.0, 30.0, GREEN)
        .expect_pixel(92.0, 30.0, GOLD);

    // Frame 2: `Direction::Rtl` mirrors the directional SVG horizontally:
    // left block (8..48) maps to (72..112), fixed gold (76..108) maps to (12..44).
    b.frame(|tx| {
        tx.edit::<Layout>(root).direction(Direction::Rtl);
    });
    b.expect_pixel(92.0, 30.0, GREEN)
        .expect_pixel(28.0, 30.0, GOLD);

    b.finish()
}

/// `nv.shader` built-in preset switching, typed `ShaderUniforms` binding, CPU-reference parity,
/// and rounded `border_radius` clipping (`SHADER_FLAG_CLIP_TO_BOUNDS`).
fn shader_presets_and_uniforms() -> CaseVector {
    let mut b = CaseBuilder::new("pack/shader_presets_and_uniforms", 128.0, 128.0);

    let mesh_uniforms = ShaderUniforms::new()
        .with_color("uColorA", ColorRgba::rgb(220, 38, 38))
        .with_color("uColorB", ColorRgba::rgb(16, 185, 129))
        .with_color("uColorC", ColorRgba::rgb(37, 99, 235))
        .with_color("uColorD", ColorRgba::rgb(245, 158, 11));

    let mut mesh_words = Vec::new();
    assert!(mesh_uniforms.write_words(&mut mesh_words));
    let mesh_view = ShaderUniforms::view(
        ValidatedWords::<ShaderUniforms>::try_new(&mesh_words).expect("valid mesh uniforms"),
    );
    // Sample at the exact pixel center of pixel (64, 64) on a 128x128 surface.
    let center_uv = 64.5 / 128.0;
    let mesh_center = eval_preset_rgba(ShaderPreset::MeshGradient, center_uv, center_uv, 0.0, Some(mesh_view));

    let node = b.frame(|tx| {
        let root = tx.create();
        tx.edit::<Layout>(root).width(Length::points(128.0)).height(Length::points(128.0));
        tx.edit::<Visual>(root).background(BG_DARK);

        let child = tx.create();
        tx.edit::<Layout>(child).width(Length::points(128.0)).height(Length::points(128.0));
        tx.edit::<Visual>(child).border_radius(24.0);
        tx.edit::<Shader>(child)
            .preset(ShaderPreset::MeshGradient)
            .uniforms(Some(&mesh_uniforms))
            .time_s(0.0)
            .shader_flags(nativeview_shader::ShaderFlags(SHADER_FLAG_CLIP_TO_BOUNDS));
        tx.set_children(root, &[child]);
        tx.set_children(NodeId::ROOT, &[root]);
        child
    });
    b.expect_frames(&[node])
        .expect_pixel(64.0, 64.0, Rgba::rgb(mesh_center[0], mesh_center[1], mesh_center[2]))
        .expect_pixel(2.0, 2.0, BG_DARK);

    let aurora_uniforms = ShaderUniforms::new()
        .with_color("uPrimary", ColorRgba::rgb(56, 189, 248))
        .with_color("uSecondary", ColorRgba::rgb(168, 85, 247))
        .with_color("uBackground", ColorRgba::rgb(12, 18, 34));

    let mut aurora_words = Vec::new();
    assert!(aurora_uniforms.write_words(&mut aurora_words));
    let aurora_view = ShaderUniforms::view(
        ValidatedWords::<ShaderUniforms>::try_new(&aurora_words).expect("valid aurora uniforms"),
    );
    let aurora_center = eval_preset_rgba(ShaderPreset::AuroraGlow, center_uv, center_uv, 1.25, Some(aurora_view));

    b.frame(|tx| {
        tx.edit::<Shader>(node)
            .preset(ShaderPreset::AuroraGlow)
            .uniforms(Some(&aurora_uniforms))
            .time_s(1.25);
    });
    b.expect_pixel(64.0, 64.0, Rgba::rgb(aurora_center[0], aurora_center[1], aurora_center[2]))
        .expect_pixel(2.0, 2.0, BG_DARK);

    b.finish()
}

/// `nv.gauge` linear fill fraction & live delta update.
fn gauge_linear_fill() -> CaseVector {
    let mut b = CaseBuilder::new("pack/gauge_linear_fill", 200.0, 32.0);
    // Unfilled linear track: `track_alpha = 51` (0.20) of `GREEN` composited over `BG_DARK`.
    let unfilled_track = Rgba::rgb(15, 55, 59);
    let node = b.frame(|tx| {
        let root = tx.create();
        tx.edit::<Layout>(root).width(Length::points(200.0)).height(Length::points(32.0));
        tx.edit::<Visual>(root).background(BG_DARK);

        let g = tx.create();
        tx.edit::<Layout>(g).width(Length::points(200.0)).height(Length::points(32.0));
        GaugeValue {
            value: 50.0,
            min: 0.0,
            max: 100.0,
            style: GaugeStyle::Linear,
            label: String::new(),
            value_text: String::new(),
            tint: Some(GREEN),
        }
        .write(tx, g);
        tx.set_children(root, &[g]);
        tx.set_children(NodeId::ROOT, &[root]);
        g
    });
    // Left half is filled with GREEN; right half shows the unfilled translucent track over BG_DARK.
    b.expect_frames(&[node])
        .expect_pixel(30.0, 16.0, GREEN)
        .expect_pixel(170.0, 16.0, unfilled_track);

    // Update to 100% -> right side also fills with GREEN.
    b.frame(|tx| {
        GaugeValue {
            value: 100.0,
            min: 0.0,
            max: 100.0,
            style: GaugeStyle::Linear,
            label: String::new(),
            value_text: String::new(),
            tint: Some(GREEN),
        }
        .write(tx, node);
    });
    b.expect_pixel(30.0, 16.0, GREEN)
        .expect_pixel(170.0, 16.0, GREEN);

    b.finish()
}

/// `nv.chart` canonical `160x96` `StackedBar` -> `Heatmap` live `FlatResource` delta update.
fn charts_stacked_bar_and_heatmap() -> CaseVector {
    let w = PARITY_WIDTH as f32;
    let h = PARITY_HEIGHT as f32;
    let mut b = CaseBuilder::new("pack/charts_stacked_bar_and_heatmap", w, h);
    let stacked = canonical_stacked_bar_spec();
    let heatmap = canonical_heatmap_spec();
    let palette = canonical_parity_palette();

    let node = b.frame(|tx| {
        let root = tx.create();
        tx.edit::<Layout>(root).width(Length::points(w)).height(Length::points(h));
        tx.edit::<Visual>(root).background(BG_DARK);

        let chart = tx.create();
        tx.edit::<Layout>(chart).width(Length::points(w)).height(Length::points(h));
        tx.edit::<Chart>(chart)
            .spec(Some(&stacked))
            .palette(Some(&palette));
        tx.set_children(root, &[chart]);
        tx.set_children(NodeId::ROOT, &[root]);
        chart
    });
    // Frame 0: canonical StackedBar interior probes (bg, both categories x both series, threshold).
    b.expect_frames(&[node])
        .expect_pixel(80.0, 4.0, palette.bg)
        .expect_pixel(43.0, 15.0, palette.bg)
        .expect_pixel(43.0, 71.0, palette.series[0])
        .expect_pixel(43.0, 41.0, palette.series[1])
        .expect_pixel(110.0, 79.0, palette.series[0])
        .expect_pixel(110.0, 49.0, palette.series[1])
        .expect_pixel(77.0, 60.0, palette.bg)
        .expect_pixel(110.0, 19.0, palette.threshold);

    // Frame 1: swap `Chart::spec` resource to canonical 2x2 Heatmap (0.28 alpha cells + gap).
    b.frame(|tx| {
        tx.edit::<Chart>(node).spec(Some(&heatmap));
    });
    let c00 = blend_over(palette.bg, palette.series[0], 0.28);
    let c01 = blend_over(palette.bg, palette.series[1], 0.28);
    let c10 = blend_over(palette.bg, palette.series[2], 0.28);
    let c11 = blend_over(palette.bg, palette.series[4], 0.28);
    b.expect_pixel(80.0, 4.0, palette.bg)
        .expect_pixel(45.0, 29.0, Rgba::rgb(c00[0], c00[1], c00[2]))
        .expect_pixel(114.0, 29.0, Rgba::rgb(c01[0], c01[1], c01[2]))
        .expect_pixel(45.0, 66.0, Rgba::rgb(c10[0], c10[1], c10[2]))
        .expect_pixel(114.0, 66.0, Rgba::rgb(c11[0], c11[1], c11[2]))
        .expect_pixel(79.0, 47.0, palette.bg);

    b.finish()
}
