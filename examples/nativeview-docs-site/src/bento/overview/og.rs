//! `1200×630` OpenGraph card for `/docs/modules` and every module page without its own bento:
//! headline and categories on the left, the live overview grid in a studio pocket on the right.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{BoxShadow, FlexWrap};
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, Node, Text, View, component};

use crate::bento::BentoPalette;
use crate::bento::overview::catalog::ModuleCatalog;
use crate::bento::overview::tile::Metrics;
use crate::bento::overview::{ACCENT, overview_grid};

fn stage_text(text: impl Into<String>, size: f32, weight: u16, muted: bool) -> AnyView {
    AnyView::new(Text(text.into()).style(move || {
        let theme = use_theme();
        let p = BentoPalette::resolve(&theme, ACCENT);
        TypedStyle::new()
            .font_size(size)
            .font_weight(weight)
            .line_height_ratio(1.4)
            .color(if muted {
                p.stage_ink_muted
            } else {
                p.stage_ink
            })
    }))
}

fn stage_chip(label: String) -> AnyView {
    AnyView::new(
        Node::new()
            .style(|| {
                let theme = use_theme();
                let p = BentoPalette::resolve(&theme, ACCENT);
                TypedStyle::new()
                    .padding_xy(10.0, 5.0)
                    .radius(999.0)
                    .bg(p.stage_chip_bg)
                    .border(1.0, p.stage_chip_border)
            })
            .child(stage_text(label, 11.5, 600, false)),
    )
}

/// OpenGraph card rendered at `2x` (`2400×1260`).
#[component]
pub(super) fn ModulesOgCard() -> impl View {
    let catalog = ModuleCatalog::current();
    let chips: Vec<AnyView> = catalog.categories.into_iter().map(stage_chip).collect();
    let summary = format!(
        "{} opt-in modules for camera, motion, charts, widgets, media, storage, and native \
         controls on Apple platforms, Android, Windows, Linux, and the web.",
        catalog.modules.len()
    );

    let top_bar = Node::new()
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .justify_content(FlexJustify::SpaceBetween)
                .align_items(FlexAlign::Center),
        )
        .child(Text("NATIVEVIEW MODULES").style(|| {
            let theme = use_theme();
            let p = BentoPalette::resolve(&theme, ACCENT);
            TypedStyle::new()
                .font_size(12.5)
                .font_weight(700)
                .letter_spacing(1.6)
                .color(p.stage_accent)
        }))
        .child(Text("nativeview.org/docs/modules").style(|| {
            let theme = use_theme();
            let p = BentoPalette::resolve(&theme, ACCENT);
            TypedStyle::new()
                .font_size(12.0)
                .font_family(theme.typography.code.family.css())
                .color(p.stage_ink_muted)
        }));

    let copy = Node::new()
        .style(
            TypedStyle::new()
                .width_px(410.0)
                .flex_shrink(0.0)
                .flex_col()
                .justify_content(FlexJustify::Center)
                .gap(22.0),
        )
        .child(Text("Every capability,\nits own crate.").style(|| {
            let theme = use_theme();
            let p = BentoPalette::resolve(&theme, ACCENT);
            TypedStyle::new()
                .font_size(48.0)
                .font_weight(800)
                .letter_spacing(-1.2)
                .line_height_ratio(1.04)
                .color(p.stage_ink)
        }))
        .child(stage_text(summary, 16.0, 400, true))
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                )
                .children(chips),
        );

    let m = Metrics::OG;
    let pocket = Node::new()
        .test_id("modules-overview-og-pocket")
        .style(|| {
            let theme = use_theme();
            let p = BentoPalette::resolve(&theme, ACCENT);
            TypedStyle::new()
                .flex_1()
                .min_width_px(0.0)
                .padding(12.0)
                .radius(28.0)
                .squircle()
                .bg(p.canvas)
                .border(1.0, p.stage_border)
                .box_shadows([
                    BoxShadow::new(0.0, 24.0, 52.0, BentoPalette::shadow(p.shadow_black, 180)),
                    BoxShadow::new(0.0, 1.0, 0.0, BentoPalette::shadow(p.highlight_white, 30))
                        .inset(),
                ])
        })
        .child(overview_grid(m));

    Node::new()
        .test_id("modules-overview-og")
        .style(|| {
            let theme = use_theme();
            let p = BentoPalette::resolve(&theme, ACCENT);
            TypedStyle::new()
                .width_pct(100.0)
                .height_pct(100.0)
                .flex_col()
                .gap(20.0)
                .padding(40.0)
                .radial_gradient(
                    0.72,
                    0.5,
                    0.8,
                    vec![
                        GradientStop::new(0.0, p.stage_bg_center),
                        GradientStop::new(0.45, p.stage_bg_mid),
                        GradientStop::new(1.0, p.stage_bg_edge),
                    ],
                )
        })
        .child(top_bar)
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_1()
                        .min_height_px(0.0)
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(36.0),
                )
                .child(copy)
                .child(pocket),
        )
}
