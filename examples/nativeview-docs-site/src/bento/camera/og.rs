//! Dedicated `1200×630` widescreen OpenGraph & social launch card for `nativeview-camera`,
//! featuring the sculptural machined multi-lens camera plateau on a pure obsidian studio stage.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{BoxShadow, FlexWrap};
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, Node, Text, View, component};

use crate::bento::camera::ACCENT;
use crate::bento::camera::art::icon_camera_lens;
use crate::bento::camera::lens::camera_plateau_hardware;
use crate::bento::primitives::{bento_chip, bento_svg};

/// `1200×630` widescreen editorial social/OpenGraph card rendered at `2x` (`2400×1260`).
#[component]
pub(super) fn CameraOgSocialCard() -> impl View {
    Node::new()
        .test_id("camera-bento-og")
        .style(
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
                        GradientStop::new(0.0, ColorRgba::rgb(26, 29, 44)),
                        GradientStop::new(0.45, ColorRgba::rgb(10, 11, 15)),
                        GradientStop::new(1.0, ColorRgba::rgb(2, 2, 4)),
                    ],
                ),
        )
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
                        .child(bento_svg(
                            icon_camera_lens(),
                            22.0,
                            22.0,
                            Some(ColorRgba::rgb(251, 191, 36)),
                        ))
                        .child(Text("NATIVEVIEW-CAMERA").style(
                            TypedStyle::new()
                                .font_size(12.5)
                                .font_weight(700)
                                .letter_spacing(1.6)
                                .color(ColorRgba::rgb(251, 191, 36)),
                        )),
                )
                .child(
                    Text("nativeview.org/docs/modules/camera").style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(12.0)
                            .font_family(theme.typography.code.family.css())
                            .color(ColorRgba::rgb(148, 163, 184))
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
                                .child(
                                    Text("Pro camera capture.\nOne Rust API.").style(
                                        TypedStyle::new()
                                            .font_size(50.0)
                                            .font_weight(800)
                                            .letter_spacing(-1.2)
                                            .line_height_ratio(1.04)
                                            .color(ColorRgba::rgb(248, 250, 252)),
                                    ),
                                )
                                .child(
                                    Text("4K 60fps video, Apple ProRAW, manual 3A controls, Center Stage, and zero-copy FrameLease across native OS & Web stacks.")
                                        .style(
                                            TypedStyle::new()
                                                .font_size(16.0)
                                                .line_height_ratio(1.48)
                                                .color(ColorRgba::rgb(161, 167, 179)),
                                        ),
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
                        .style(
                            TypedStyle::new()
                                .flex_grow(0.95)
                                .flex_basis_pct(0.0)
                                .height_px(430.0)
                                .flex_col()
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::Center)
                                .gap(22.0)
                                .radius(32.0)
                                .squircle()
                                .radial_gradient(
                                    0.50,
                                    0.44,
                                    0.85,
                                    vec![
                                        GradientStop::new(0.0, ColorRgba::rgb(22, 25, 36)),
                                        GradientStop::new(0.60, ColorRgba::rgb(8, 9, 13)),
                                        GradientStop::new(1.0, ColorRgba::rgb(2, 2, 4)),
                                    ],
                                )
                                .border(1.0, ColorRgba::rgba(255, 255, 255, 26))
                                .box_shadows([
                                    BoxShadow::new(0.0, 24.0, 52.0, Rgba::new(0, 0, 0, 180)),
                                    BoxShadow::new(0.0, 1.0, 0.0, Rgba::new(255, 255, 255, 34)).inset(),
                                ]),
                        )
                        .child(camera_plateau_hardware(1.18, false))
                        .child(
                            AnyView::new(
                                Text("4K 60 · ProRAW · P010 · FrameLease").style(
                                    TypedStyle::new()
                                        .font_size(12.5)
                                        .font_weight(600)
                                        .letter_spacing(0.4)
                                        .color(ColorRgba::rgb(161, 167, 179)),
                                ),
                            ),
                        ),
                ),
        )
}
