//! Sculptural machined multi-element Pro Camera Plateau rendered 100% natively in `TypedStyle`
//! (`radial_gradient`, `linear_gradient`, multi-layer `inset` `BoxShadow`, `.squircle()`) with
//! zero raster images — inspired directly by Apple's iPhone Pro & Camera keynote centerpieces.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::BoxShadow;
use nativeview_view::{AnyView, Node};

/// Renders the machined titanium multi-lens camera plateau scaled cleanly by `scale`
/// (`1.0` = `272×220pt` for 1280pt keynote mosaic; `0.78` for compact docs embed; `1.12` for OG).
pub(super) fn camera_plateau_hardware(scale: f32, torch_on: bool) -> AnyView {
    let s = |v: f32| v * scale;
    let plateau_w = s(264.0);
    let plateau_h = s(212.0);
    let lens_d = s(104.0);

    AnyView::new(
        Node::new()
            .style(
                TypedStyle::new()
                    .width_px(plateau_w)
                    .height_px(plateau_h)
                    .radius(s(42.0))
                    .squircle()
                    .position_relative()
                    // Brushed dark titanium chassis housing
                    .linear_gradient(
                        145.0,
                        vec![
                            GradientStop::new(0.0, ColorRgba::rgb(68, 70, 78)),
                            GradientStop::new(0.35, ColorRgba::rgb(42, 44, 50)),
                            GradientStop::new(1.0, ColorRgba::rgb(24, 25, 30)),
                        ],
                    )
                    .border(1.2, ColorRgba::rgba(255, 255, 255, 44))
                    .box_shadows([
                        BoxShadow::new(0.0, s(22.0), s(44.0), Rgba::new(0, 0, 0, 145))
                            .spread(s(-6.0)),
                        BoxShadow::new(0.0, s(4.0), s(12.0), Rgba::new(0, 0, 0, 90)),
                        BoxShadow::new(0.0, s(2.0), s(4.0), Rgba::new(255, 255, 255, 60)).inset(),
                        BoxShadow::new(0.0, s(-6.0), s(16.0), Rgba::new(0, 0, 0, 110)).inset(),
                    ]),
            )
            // Inner recessed machined optical glass deck
            .child(
                Node::new().style(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(s(8.0))
                        .inset_left_px(s(8.0))
                        .width_px(plateau_w - s(16.0))
                        .height_px(plateau_h - s(16.0))
                        .radius(s(34.0))
                        .squircle()
                        .linear_gradient(
                            160.0,
                            vec![
                                GradientStop::new(0.0, ColorRgba::rgb(30, 32, 38)),
                                GradientStop::new(1.0, ColorRgba::rgb(17, 18, 22)),
                            ],
                        )
                        .border(1.0, ColorRgba::rgba(255, 255, 255, 20))
                        .box_shadows([BoxShadow::new(0.0, s(3.0), s(10.0), Rgba::new(0, 0, 0, 130)).inset()]),
                ),
            )
            // Primary Main Wide Lens (upper-left, sapphire cyan coating)
            .child(optical_lens(
                s(22.0),
                s(18.0),
                lens_d,
                ColorRgba::rgb(34, 152, 226),
                ColorRgba::rgb(99, 102, 241),
                scale,
            ))
            // Secondary Telephoto Lens (lower-right, warm optical violet/teal coating)
            .child(optical_lens(
                plateau_w - lens_d - s(22.0),
                plateau_h - lens_d - s(18.0),
                lens_d,
                ColorRgba::rgb(124, 92, 242),
                ColorRgba::rgb(245, 158, 11),
                scale,
            ))
            // True-Tone LED Flash diffuser (upper-right)
            .child(true_tone_flash(
                plateau_w - s(64.0),
                s(30.0),
                s(36.0),
                torch_on,
                scale,
            ))
            // LiDAR / optical depth scanner (lower-left)
            .child(lidar_scanner(s(32.0), plateau_h - s(64.0), s(34.0), scale))
            // Acoustic microphone precision pin-hole
            .child(
                Node::new().style(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(s(80.0))
                        .inset_top_px(plateau_h - s(51.0))
                        .width_px(s(8.0))
                        .height_px(s(8.0))
                        .radius(999.0)
                        .bg(ColorRgba::rgb(8, 9, 12))
                        .border(1.0, ColorRgba::rgba(255, 255, 255, 26)),
                ),
            ),
    )
}

fn optical_lens(
    left: f32,
    top: f32,
    d: f32,
    coat_a: ColorRgba,
    coat_b: ColorRgba,
    scale: f32,
) -> AnyView {
    let s = |v: f32| v * scale;
    let barrel_d = d - s(14.0);
    let glass_d = d - s(30.0);
    let core_d = d - s(58.0);

    AnyView::new(
        // 1. Machined anodized titanium outer bezel ring
        Node::new()
            .style(
                TypedStyle::new()
                    .position_absolute()
                    .inset_left_px(left)
                    .inset_top_px(top)
                    .width_px(d)
                    .height_px(d)
                    .radius(999.0)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .linear_gradient(
                        135.0,
                        vec![
                            GradientStop::new(0.0, ColorRgba::rgb(138, 142, 154)),
                            GradientStop::new(0.28, ColorRgba::rgb(66, 68, 76)),
                            GradientStop::new(0.72, ColorRgba::rgb(30, 32, 38)),
                            GradientStop::new(1.0, ColorRgba::rgb(96, 100, 112)),
                        ],
                    )
                    .box_shadows([
                        BoxShadow::new(0.0, s(8.0), s(18.0), Rgba::new(0, 0, 0, 170)),
                        BoxShadow::new(0.0, s(1.5), s(2.0), Rgba::new(255, 255, 255, 90)).inset(),
                    ]),
            )
            // 2. Stepped matte-black threaded optical barrel
            .child(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .width_px(barrel_d)
                            .height_px(barrel_d)
                            .radius(999.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center)
                            .radial_gradient(
                                0.5,
                                0.5,
                                0.55,
                                vec![
                                    GradientStop::new(0.0, ColorRgba::rgb(6, 7, 10)),
                                    GradientStop::new(0.78, ColorRgba::rgb(14, 16, 20)),
                                    GradientStop::new(1.0, ColorRgba::rgb(28, 30, 36)),
                                ],
                            )
                            .border(1.0, ColorRgba::rgba(255, 255, 255, 22))
                            .box_shadows([
                                BoxShadow::new(0.0, s(4.0), s(10.0), Rgba::new(0, 0, 0, 210)).inset(),
                            ]),
                    )
                    // 3. Deep sapphire optical glass element with anti-reflective coating glow
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .width_px(glass_d)
                                    .height_px(glass_d)
                                    .radius(999.0)
                                    .position_relative()
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::Center)
                                    .radial_gradient(
                                        0.36,
                                        0.34,
                                        0.72,
                                        vec![
                                            GradientStop::new(
                                                0.0,
                                                ColorRgba::rgba(coat_a.r, coat_a.g, coat_a.b, 128),
                                            ),
                                            GradientStop::new(0.42, ColorRgba::rgb(11, 20, 38)),
                                            GradientStop::new(
                                                0.78,
                                                ColorRgba::rgba(coat_b.r, coat_b.g, coat_b.b, 92),
                                            ),
                                            GradientStop::new(1.0, ColorRgba::rgb(4, 6, 12)),
                                        ],
                                    )
                                    .border(1.0, ColorRgba::rgba(coat_a.r, coat_a.g, coat_a.b, 84))
                                    .box_shadows([BoxShadow::new(
                                        0.0,
                                        s(3.0),
                                        s(8.0),
                                        Rgba::new(0, 0, 0, 220),
                                    )
                                    .inset()]),
                            )
                            // 4. Inner aperture pupil cavity
                            .child(
                                Node::new().style(
                                    TypedStyle::new()
                                        .width_px(core_d)
                                        .height_px(core_d)
                                        .radius(999.0)
                                        .radial_gradient(
                                            0.42,
                                            0.40,
                                            0.62,
                                            vec![
                                                GradientStop::new(0.0, ColorRgba::rgb(26, 44, 78)),
                                                GradientStop::new(0.45, ColorRgba::rgb(5, 8, 16)),
                                                GradientStop::new(1.0, ColorRgba::rgb(2, 3, 6)),
                                            ],
                                        )
                                        .border(1.0, ColorRgba::rgba(255, 255, 255, 34)),
                                ),
                            )
                            // 5. Crisp upper-left sapphire specular catchlight
                            .child(
                                Node::new().style(
                                    TypedStyle::new()
                                        .position_absolute()
                                        .inset_left_px(s(14.0))
                                        .inset_top_px(s(12.0))
                                        .width_px(s(15.0))
                                        .height_px(s(9.0))
                                        .radius(999.0)
                                        .radial_gradient(
                                            0.5,
                                            0.5,
                                            0.65,
                                            vec![
                                                GradientStop::new(
                                                    0.0,
                                                    ColorRgba::rgba(255, 255, 255, 205),
                                                ),
                                                GradientStop::new(
                                                    0.6,
                                                    ColorRgba::rgba(186, 230, 253, 85),
                                                ),
                                                GradientStop::new(
                                                    1.0,
                                                    ColorRgba::rgba(255, 255, 255, 0),
                                                ),
                                            ],
                                        ),
                                ),
                            )
                            // 6. Subtle lower-right optical bounce pinpoint
                            .child(
                                Node::new().style(
                                    TypedStyle::new()
                                        .position_absolute()
                                        .inset_right_px(s(15.0))
                                        .inset_bottom_px(s(14.0))
                                        .width_px(s(7.0))
                                        .height_px(s(7.0))
                                        .radius(999.0)
                                        .bg(ColorRgba::rgba(coat_b.r, coat_b.g, coat_b.b, 150)),
                                ),
                            ),
                    ),
            ),
    )
}

fn true_tone_flash(left: f32, top: f32, d: f32, torch_on: bool, scale: f32) -> AnyView {
    let s = |v: f32| v * scale;
    let inner_d = d - s(8.0);
    AnyView::new(
        Node::new()
            .style(
                TypedStyle::new()
                    .position_absolute()
                    .inset_left_px(left)
                    .inset_top_px(top)
                    .width_px(d)
                    .height_px(d)
                    .radius(999.0)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .linear_gradient(
                        135.0,
                        vec![
                            GradientStop::new(0.0, ColorRgba::rgb(120, 124, 134)),
                            GradientStop::new(1.0, ColorRgba::rgb(46, 48, 54)),
                        ],
                    )
                    .box_shadows(if torch_on {
                        vec![
                            BoxShadow::new(0.0, 0.0, s(26.0), Rgba::new(251, 191, 36, 200)),
                            BoxShadow::new(0.0, s(2.0), s(6.0), Rgba::new(0, 0, 0, 120)),
                        ]
                    } else {
                        vec![BoxShadow::new(0.0, s(2.0), s(6.0), Rgba::new(0, 0, 0, 120))]
                    }),
            )
            .child(
                Node::new().style(
                    TypedStyle::new()
                        .width_px(inner_d)
                        .height_px(inner_d)
                        .radius(999.0)
                        .radial_gradient(
                            0.45,
                            0.42,
                            0.65,
                            if torch_on {
                                vec![
                                    GradientStop::new(0.0, ColorRgba::rgb(255, 253, 240)),
                                    GradientStop::new(0.55, ColorRgba::rgb(253, 224, 132)),
                                    GradientStop::new(1.0, ColorRgba::rgb(245, 158, 11)),
                                ]
                            } else {
                                vec![
                                    GradientStop::new(0.0, ColorRgba::rgb(252, 246, 228)),
                                    GradientStop::new(0.58, ColorRgba::rgb(232, 214, 178)),
                                    GradientStop::new(1.0, ColorRgba::rgb(184, 166, 134)),
                                ]
                            },
                        )
                        .box_shadows([BoxShadow::new(0.0, s(2.0), s(4.0), Rgba::new(0, 0, 0, 75)).inset()]),
                ),
            ),
    )
}

fn lidar_scanner(left: f32, top: f32, d: f32, scale: f32) -> AnyView {
    let s = |v: f32| v * scale;
    let inner_d = d - s(8.0);
    AnyView::new(
        Node::new()
            .style(
                TypedStyle::new()
                    .position_absolute()
                    .inset_left_px(left)
                    .inset_top_px(top)
                    .width_px(d)
                    .height_px(d)
                    .radius(999.0)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .linear_gradient(
                        135.0,
                        vec![
                            GradientStop::new(0.0, ColorRgba::rgb(104, 108, 118)),
                            GradientStop::new(1.0, ColorRgba::rgb(34, 36, 42)),
                        ],
                    )
                    .box_shadows([BoxShadow::new(0.0, s(2.0), s(6.0), Rgba::new(0, 0, 0, 140))]),
            )
            .child(
                Node::new().style(
                    TypedStyle::new()
                        .width_px(inner_d)
                        .height_px(inner_d)
                        .radius(999.0)
                        .radial_gradient(
                            0.35,
                            0.35,
                            0.65,
                            vec![
                                GradientStop::new(0.0, ColorRgba::rgb(36, 42, 56)),
                                GradientStop::new(0.55, ColorRgba::rgb(12, 13, 18)),
                                GradientStop::new(1.0, ColorRgba::rgb(4, 5, 8)),
                            ],
                        )
                        .border(1.0, ColorRgba::rgba(255, 255, 255, 28)),
                ),
            ),
    )
}
