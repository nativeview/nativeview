//! Dedicated `1200×630` widescreen OpenGraph & social launch card for `nativeview-camera`,
//! featuring the sculptural machined multi-lens camera plateau on a pure obsidian studio stage.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{BoxShadow, FlexWrap};
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, Node, Text, View, component};

use crate::bento::BentoPalette;
use crate::bento::camera::ACCENT;
use crate::bento::camera::art::icon_camera_lens;
use crate::bento::camera::lens::camera_plateau_hardware;
use crate::bento::primitives::{bento_chip, bento_svg_reactive};

/// `1200×630` widescreen editorial social/OpenGraph card rendered at `2x` (`2400×1260`).
#[component]
pub(super) fn CameraOgSocialCard() -> impl View {
    Node::new()
        .test_id("camera-bento-og")
        .style(move || {
            let theme = use_theme();
            let p = BentoPalette::resolve(&theme, ACCENT);
            TypedStyle::new()
                .width_pct(100.0)
                .height_pct(100.0)
                .flex_col()
                .justify_content(FlexJustify::SpaceBetween)
                .gap(20.0)
                .padding(42.0)
                .radial_gradient(
                    0.74,
                    0.50,
                    0.75,
                    vec![
                        GradientStop::new(0.0, p.stage_bg_center),
                        GradientStop::new(0.45, p.stage_bg_mid),
                        GradientStop::new(1.0, p.stage_bg_edge),
                    ],
                )
        })
        .child(
            // Top minimal wordmark bar
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(9.0),
                        )
                        .child(bento_svg_reactive((None, Some(22.0)), 22.0, |theme| {
                            let p = BentoPalette::resolve(theme, ACCENT);
                            (icon_camera_lens(), Some(p.stage_accent))
                        }))
                        .child(Text("NATIVEVIEW-CAMERA").style(move || {
                            let theme = use_theme();
                            let p = BentoPalette::resolve(&theme, ACCENT);
                            TypedStyle::new()
                                .font_size(12.5)
                                .font_weight(700)
                                .letter_spacing(1.6)
                                .color(p.stage_accent)
                        })),
                )
                .child(
                    Text("nativeview.org/docs/modules/camera").style(move || {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, ACCENT);
                        TypedStyle::new()
                            .font_size(12.0)
                            .font_family(theme.typography.code.family.css())
                            .color(p.stage_ink_muted)
                    }),
                ),
        )
        .child(
            // Main 2-column Apple Keynote split: Editorial typography left, sculptural lens right
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_1()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(36.0),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_grow(1.12)
                                .flex_basis_pct(0.0)
                                .flex_col()
                                .justify_content(FlexJustify::Center)
                                .gap(22.0),
                        )
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_col().gap(12.0))
                                .child(Text("Pro camera capture.\nOne Rust API.").style(move || {
                                    let theme = use_theme();
                                    let p = BentoPalette::resolve(&theme, ACCENT);
                                    TypedStyle::new()
                                        .font_size(50.0)
                                        .font_weight(800)
                                        .letter_spacing(-1.2)
                                        .line_height_ratio(1.04)
                                        .color(p.stage_ink)
                                }))
                                .child(
                                    Text("4K 60fps video, Apple ProRAW, manual 3A controls, Center Stage, and zero-copy FrameLease across native OS & Web stacks.")
                                        .style(move || {
                                            let theme = use_theme();
                                            let p = BentoPalette::resolve(&theme, ACCENT);
                                            TypedStyle::new()
                                                .font_size(16.0)
                                                .line_height_ratio(1.48)
                                                .color(p.stage_ink_muted)
                                        }),
                                ),
                        )
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .flex_wrap(FlexWrap::Wrap)
                                        .gap(8.0),
                                )
                                .child(bento_chip("AVFoundation", ACCENT, true, true))
                                .child(bento_chip("CameraX", ACCENT, false, true))
                                .child(bento_chip("PipeWire", ACCENT, false, true))
                                .child(bento_chip("Media Foundation", ACCENT, false, true))
                                .child(bento_chip("getUserMedia", ACCENT, false, true)),
                        ),
                )
                .child(
                    // Sculptural multi-lens centerpiece sitting in a sleek obsidian keynote pocket
                    Node::new()
                        .style(move || {
                            let theme = use_theme();
                            let p = BentoPalette::resolve(&theme, ACCENT);
                            TypedStyle::new()
                                .flex_grow(0.95)
                                .flex_basis_pct(0.0)
                                .height_px(430.0)
                                .flex_col()
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::Center)
                                .gap(16.0)
                                .radius(32.0)
                                .squircle()
                                .radial_gradient(
                                    0.50,
                                    0.44,
                                    0.85,
                                    vec![
                                        GradientStop::new(0.0, p.stage_pocket_center),
                                        GradientStop::new(0.60, p.stage_pocket_mid),
                                        GradientStop::new(1.0, p.stage_bg_edge),
                                    ],
                                )
                                .border(1.0, p.stage_border)
                                .box_shadows([
                                    BoxShadow::new(
                                        0.0,
                                        24.0,
                                        52.0,
                                        BentoPalette::shadow(p.shadow_black, 180),
                                    ),
                                    BoxShadow::new(
                                        0.0,
                                        1.0,
                                        0.0,
                                        BentoPalette::shadow(p.highlight_white, 34),
                                    )
                                    .inset(),
                                ])
                        })
                        .child(camera_plateau_hardware(1.12, None, true))
                        .child(AnyView::new(
                            Text("4K 60 · ProRAW · P010 · FrameLease").style(move || {
                                let theme = use_theme();
                                let p = BentoPalette::resolve(&theme, ACCENT);
                                TypedStyle::new()
                                    .font_size(12.5)
                                    .font_weight(600)
                                    .letter_spacing(0.4)
                                    .color(p.stage_ink_muted)
                            }),
                        )),
                ),
        )
}
