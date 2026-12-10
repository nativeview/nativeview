//! Camera (featured), Motion, and Charts tiles of the overview grid.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, Node, Text};

use crate::bento::BentoAccent;
use crate::bento::BentoPalette;
use crate::bento::camera::lens::camera_plateau_hardware;
use crate::bento::overview::CAMERA_ENTRY_HERO;
use crate::bento::overview::art::{
    CHART_H, CHART_W, FLIP_H, FLIP_W, SPRING_H, SPRING_W, chart_bars, flip_cards, spring_curve,
};
use crate::bento::overview::tile::{Metrics, TileSpec, caption, overview_tile, pill};
use crate::bento::primitives::{TileGlow, bento_svg_reactive};

const CAMERA: TileSpec = TileSpec {
    test_id: "modules-overview-camera",
    title: "Camera",
    crate_name: "nativeview-camera",
    route: "/docs/modules/camera",
    link_label: "Camera module",
    hero_id: CAMERA_ENTRY_HERO,
    layout_id: "bento-overview-camera",
    accent: BentoAccent::OpticalAmber,
    glow: TileGlow::Amber,
    cols: (1, 7),
    rows: (1, 3),
};

const MOTION: TileSpec = TileSpec {
    test_id: "modules-overview-motion",
    title: "Motion",
    crate_name: "nativeview-motion",
    route: "/docs/modules/motion",
    link_label: "Motion module",
    hero_id: "module-motion",
    layout_id: "bento-overview-motion",
    accent: BentoAccent::StudioViolet,
    glow: TileGlow::Violet,
    cols: (7, 13),
    rows: (1, 2),
};

const CHARTS: TileSpec = TileSpec {
    test_id: "modules-overview-charts",
    title: "Charts & GPU Canvas",
    crate_name: "nativeview-charts",
    route: "/docs/modules/charts",
    link_label: "Charts module",
    hero_id: "module-charts",
    layout_id: "bento-overview-charts",
    accent: BentoAccent::CobaltCyan,
    glow: TileGlow::Cyan,
    cols: (7, 13),
    rows: (2, 3),
};

/// Camera capture backends: `(platform, native API)`.
const CAMERA_ENGINES: [(&str, &str); 5] = [
    ("Apple", "AVFoundation"),
    ("Android", "CameraX"),
    ("Linux", "PipeWire"),
    ("Windows", "Media Foundation"),
    ("Web", "getUserMedia"),
];

/// Featured tile: machined multi-lens plateau, the five capture engines, `4K 60fps`, `ProRAW`.
pub(super) fn camera_tile(m: Metrics) -> AnyView {
    let accent = CAMERA.accent;
    let engines: Vec<AnyView> = CAMERA_ENGINES
        .iter()
        .enumerate()
        .map(|(i, &(platform, api))| engine_row(i, platform, api, m))
        .collect();
    let art = Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(m.px(12.0)),
        )
        .child(camera_plateau_hardware(0.52 * m.art, None, false))
        .child(
            Node::new()
                .test_id("modules-overview-camera-engines")
                .style(TypedStyle::new().flex_col().gap(m.px(5.0)))
                .children(engines),
        );

    let footer = Node::new()
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .align_items(FlexAlign::FlexEnd)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Baseline)
                        .gap(m.px(5.0)),
                )
                .child(Text("4K").style(move || {
                    let theme = use_theme();
                    let p = BentoPalette::resolve(&theme, accent);
                    TypedStyle::new()
                        .font_size(m.px(30.0))
                        .font_weight(800)
                        .letter_spacing(-1.4)
                        .line_height_ratio(1.0)
                        .color(p.ink)
                }))
                .child(Text("60fps").style(move || {
                    let theme = use_theme();
                    let p = BentoPalette::resolve(&theme, accent);
                    TypedStyle::new()
                        .font_size(m.px(14.0))
                        .font_weight(700)
                        .color(p.accent)
                })),
        )
        .child(caption("Photo · video · frame processors", m, accent));

    AnyView::new(overview_tile(
        &CAMERA,
        m,
        Some(pill("ProRAW", m, accent)),
        AnyView::new(art),
        AnyView::new(footer),
    ))
}

fn engine_row(i: usize, platform: &'static str, api: &'static str, m: Metrics) -> AnyView {
    let accent = CAMERA.accent;
    AnyView::new(
        Node::new()
            .style(
                TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .gap(m.px(6.0)),
            )
            .child(Node::new().style(move || {
                let theme = use_theme();
                let p = BentoPalette::resolve(&theme, accent);
                let dot = [p.accent, p.ready_green, p.secondary, p.violet, p.rose][i % 5];
                TypedStyle::new()
                    .width_px(m.px(6.0))
                    .height_px(m.px(6.0))
                    .flex_shrink(0.0)
                    .radius(999.0)
                    .bg(dot)
            }))
            .child(
                Node::new()
                    .style(TypedStyle::new().flex_col())
                    .child(Text(platform).style(move || {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, accent);
                        TypedStyle::new()
                            .font_size(m.px(11.0))
                            .font_weight(650)
                            .line_height_ratio(1.15)
                            .color(p.ink)
                    }))
                    .child(Text(api).style(move || {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, accent);
                        TypedStyle::new()
                            .font_size(m.px(9.0))
                            .line_height_ratio(1.15)
                            .font_family(theme.typography.code.family.css())
                            .color(p.ink_subtle)
                    })),
            ),
    )
}

/// Spring response curve next to a FLIP shared-element pair, with the `120 Hz` pill.
pub(super) fn motion_tile(m: Metrics) -> AnyView {
    let accent = MOTION.accent;
    let art = Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(m.px(14.0)),
        )
        .child(bento_svg_reactive(
            (None, Some(m.px(SPRING_W))),
            m.px(SPRING_H),
            move |theme| (spring_curve(&BentoPalette::resolve(theme, accent)), None),
        ))
        .child(bento_svg_reactive(
            (None, Some(m.px(FLIP_W))),
            m.px(FLIP_H),
            move |theme| (flip_cards(&BentoPalette::resolve(theme, accent)), None),
        ));
    AnyView::new(overview_tile(
        &MOTION,
        m,
        Some(pill("120 Hz", m, accent)),
        AnyView::new(art),
        caption(
            "Closed-form springs · FLIP layout · shared elements",
            m,
            accent,
        ),
    ))
}

/// Grouped bars with a trend line and the GPU backends of `nativeview-gpu-canvas`.
pub(super) fn charts_tile(m: Metrics) -> AnyView {
    let accent = CHARTS.accent;
    let art = bento_svg_reactive((None, Some(m.px(CHART_W))), m.px(CHART_H), move |theme| {
        (chart_bars(&BentoPalette::resolve(theme, accent)), None)
    });
    AnyView::new(overview_tile(
        &CHARTS,
        m,
        Some(pill("Metal · Vulkan · DX12", m, accent)),
        art,
        caption("Bar, line, area, treemap, and heatmap charts", m, accent),
    ))
}
