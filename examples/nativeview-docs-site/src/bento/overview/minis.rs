//! Widgets, Media Picker, and UI Controls tiles: miniature OS surfaces built from styled nodes
//! so they stay crisp at every export scale.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_svg::{SvgPicture, VectorPathCmd, VectorShape};
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::BoxShadow;
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, Node, Text};

use crate::bento::overview::art::PHOTO_SWATCHES;
use crate::bento::overview::tile::{Metrics, TileSpec, caption, overview_tile};
use crate::bento::primitives::{TileGlow, alpha, bento_svg_reactive, circle_cmds};
use crate::bento::{BentoAccent, BentoPalette};

const WIDGETS: TileSpec = TileSpec {
    test_id: "modules-overview-widgets",
    title: "Widgets",
    crate_name: "nativeview-widgets",
    route: "/docs/modules/widgets",
    link_label: "Widgets module",
    hero_id: "module-widgets",
    layout_id: "bento-overview-widgets",
    accent: BentoAccent::EmeraldCore,
    glow: TileGlow::Emerald,
    cols: (1, 5),
    rows: (3, 4),
};

const MEDIA_PICKER: TileSpec = TileSpec {
    test_id: "modules-overview-media-picker",
    title: "Media Picker",
    crate_name: "nativeview-media-picker",
    route: "/docs/modules/media-picker",
    link_label: "Media Picker module",
    hero_id: "module-media-picker",
    layout_id: "bento-overview-media-picker",
    accent: BentoAccent::OpticalAmber,
    glow: TileGlow::None,
    cols: (5, 9),
    rows: (3, 4),
};

const CONTROLS: TileSpec = TileSpec {
    test_id: "modules-overview-controls",
    title: "UI Controls",
    crate_name: "nativeview-button",
    route: "/docs/modules/button",
    link_label: "Button and native controls modules",
    hero_id: "module-button",
    layout_id: "bento-overview-controls",
    accent: BentoAccent::StudioViolet,
    glow: TileGlow::None,
    cols: (9, 13),
    rows: (3, 4),
};

/// Shorthand for a themed node style closure resolving `accent`'s palette.
fn styled(
    accent: BentoAccent,
    f: impl Fn(&BentoPalette) -> TypedStyle + 'static,
) -> impl Fn() -> TypedStyle + 'static {
    move || f(&BentoPalette::resolve(&use_theme(), accent))
}

fn label(
    text: &'static str,
    accent: BentoAccent,
    size: f32,
    weight: u16,
    color: impl Fn(&BentoPalette) -> ColorRgba + 'static,
) -> AnyView {
    AnyView::new(Text(text).style(styled(accent, move |p| {
        TypedStyle::new()
            .font_size(size)
            .font_weight(weight)
            .line_height_ratio(1.2)
            .color(color(p))
    })))
}

/// Dynamic Island live pill above a Lock Screen Live Activity card.
pub(super) fn widgets_tile(m: Metrics) -> AnyView {
    let a = WIDGETS.accent;
    let island = Node::new()
        .style(styled(a, move |p| {
            TypedStyle::new()
                .width_px(m.px(132.0))
                .height_px(m.px(30.0))
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .padding_xy(m.px(9.0), 0.0)
                .radius(999.0)
                .bg(ColorRgba::BLACK)
                .border(1.0, alpha(ColorRgba::WHITE, if p.is_dark { 26 } else { 0 }))
        }))
        .child(bento_svg_reactive(
            (None, Some(m.px(16.0))),
            m.px(16.0),
            move |theme| (progress_ring(&BentoPalette::resolve(theme, a), 0.72), None),
        ))
        .child(label("8 min", a, m.px(11.0), 650, |_| ColorRgba::WHITE));

    let progress = Node::new()
        .style(styled(a, move |p| {
            TypedStyle::new()
                .width_pct(100.0)
                .height_px(m.px(4.0))
                .radius(999.0)
                .bg(alpha(p.ink, 30))
        }))
        .child(Node::new().style(styled(a, move |p| {
            TypedStyle::new()
                .width_pct(72.0)
                .height_pct(100.0)
                .radius(999.0)
                .bg(p.accent_solid)
        })));

    let activity = Node::new()
        .style(styled(a, move |p| {
            TypedStyle::new()
                .width_px(m.px(156.0))
                .flex_col()
                .gap(m.px(7.0))
                .padding(m.px(9.0))
                .radius(m.px(14.0))
                .squircle()
                .bg(p.chip_bg)
                .border(1.0, p.border_subtle)
        }))
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(m.px(7.0)),
                )
                .child(Node::new().style(styled(a, move |p| {
                    TypedStyle::new()
                        .width_px(m.px(20.0))
                        .height_px(m.px(20.0))
                        .flex_shrink(0.0)
                        .radius(m.px(6.0))
                        .linear_gradient(
                            135.0,
                            vec![
                                GradientStop::new(0.0, p.stage_accent),
                                GradientStop::new(1.0, p.accent_solid),
                            ],
                        )
                })))
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_col())
                        .child(label("Order #2048", a, m.px(11.0), 650, |p| p.ink))
                        .child(label("Arriving in 8 min", a, m.px(10.0), 500, |p| {
                            p.ink_muted
                        })),
                ),
        )
        .child(progress);

    let art = Node::new()
        .style(
            TypedStyle::new()
                .flex_col()
                .align_items(FlexAlign::Center)
                .gap(m.px(8.0)),
        )
        .child(island)
        .child(activity);
    AnyView::new(overview_tile(
        &WIDGETS,
        m,
        None,
        AnyView::new(art),
        caption("Home Screen · Lock Screen · Live Activities", m, a),
    ))
}

/// Ring progress glyph of the Dynamic Island (`frac` of a full turn, clockwise from 12).
fn progress_ring(p: &BentoPalette, frac: f32) -> SvgPicture {
    const SEGMENTS: usize = 40;
    let (c, r) = (8.0, 6.0);
    let end = frac.clamp(0.0, 1.0) * std::f32::consts::TAU;
    let arc: Vec<VectorPathCmd> = (0..=SEGMENTS)
        .map(|i| {
            let t = end * i as f32 / SEGMENTS as f32 - std::f32::consts::FRAC_PI_2;
            let (x, y) = (c + r * t.cos(), c + r * t.sin());
            if i == 0 {
                VectorPathCmd::MoveTo(x, y)
            } else {
                VectorPathCmd::LineTo(x, y)
            }
        })
        .collect();
    SvgPicture::new(
        (0.0, 0.0, 16.0, 16.0),
        vec![
            VectorShape::stroked(circle_cmds(c, c, r), alpha(ColorRgba::WHITE, 46), 2.4),
            VectorShape::stroked(arc, p.stage_accent, 2.4),
        ],
    )
}

/// Stacked OS picker sheets with a photo grid and two selected items.
pub(super) fn media_picker_tile(m: Metrics) -> AnyView {
    let a = MEDIA_PICKER.accent;
    let plate = move |left: f32, top: f32, w: f32, strength: u8| {
        Node::new().style(styled(a, move |p| {
            TypedStyle::new()
                .position_absolute()
                .inset_left_px(m.px(left))
                .inset_top_px(m.px(top))
                .width_px(m.px(w))
                .height_px(m.px(80.0))
                .radius(m.px(13.0))
                .squircle()
                .bg(alpha(p.ink, strength))
                .border(1.0, p.border_subtle)
        }))
    };
    let swatches: Vec<AnyView> = PHOTO_SWATCHES
        .iter()
        .enumerate()
        .map(|(i, &(from, to))| photo(i, from, to, m))
        .collect();
    let sheet = Node::new()
        .style(styled(a, move |p| {
            TypedStyle::new()
                .position_absolute()
                .inset_left_px(0.0)
                .inset_top_px(m.px(14.0))
                .width_px(m.px(150.0))
                .flex_col()
                .align_items(FlexAlign::Center)
                .gap(m.px(6.0))
                .padding_xy(m.px(9.0), m.px(5.0))
                .padding_bottom(m.px(9.0))
                .radius(m.px(14.0))
                .squircle()
                .bg(p.tile_top)
                .border(1.0, p.border)
                .box_shadows([BoxShadow::new(
                    0.0,
                    m.px(8.0),
                    m.px(18.0),
                    BentoPalette::shadow(p.shadow_black, if p.is_dark { 150 } else { 40 }),
                )])
        }))
        .child(Node::new().style(styled(a, move |p| {
            TypedStyle::new()
                .width_px(m.px(22.0))
                .height_px(m.px(3.0))
                .radius(999.0)
                .bg(alpha(p.ink, 60))
        })))
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .flex_wrap(nativeview_tables::tables::FlexWrap::Wrap)
                        .gap(m.px(4.0)),
                )
                .children(swatches),
        );
    let art = Node::new()
        .test_id("modules-overview-media-sheet")
        .style(
            TypedStyle::new()
                .width_px(m.px(150.0))
                .height_px(m.px(108.0))
                .position_relative()
                .flex_shrink(0.0),
        )
        .child(plate(20.0, 0.0, 110.0, 14))
        .child(plate(10.0, 7.0, 130.0, 24))
        .child(sheet);
    AnyView::new(overview_tile(
        &MEDIA_PICKER,
        m,
        None,
        AnyView::new(art),
        caption("Photos and videos without library permission", m, a),
    ))
}

fn photo(i: usize, from: ColorRgba, to: ColorRgba, m: Metrics) -> AnyView {
    let a = MEDIA_PICKER.accent;
    let selected = i == 1 || i == 6;
    let mut node = Node::new().style(styled(a, move |p| {
        let st = TypedStyle::new()
            .width_px(m.px(28.0))
            .height_px(m.px(28.0))
            .position_relative()
            .radius(m.px(5.0))
            .linear_gradient(
                150.0,
                vec![GradientStop::new(0.0, from), GradientStop::new(1.0, to)],
            );
        if selected {
            st.border(m.px(2.0), p.accent)
        } else {
            st
        }
    }));
    if selected {
        node = node.child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(m.px(2.0))
                        .inset_right_px(m.px(2.0)),
                )
                .child(bento_svg_reactive(
                    (None, Some(m.px(10.0))),
                    m.px(10.0),
                    move |theme| (check_badge(&BentoPalette::resolve(theme, a)), None),
                )),
        );
    }
    AnyView::new(node)
}

fn check_badge(p: &BentoPalette) -> SvgPicture {
    SvgPicture::new(
        (0.0, 0.0, 10.0, 10.0),
        vec![
            VectorShape::filled(circle_cmds(5.0, 5.0, 5.0), p.accent_solid),
            VectorShape::stroked(
                vec![
                    VectorPathCmd::MoveTo(2.8, 5.2),
                    VectorPathCmd::LineTo(4.4, 6.8),
                    VectorPathCmd::LineTo(7.3, 3.6),
                ],
                p.on_accent,
                1.3,
            ),
        ],
    )
}

/// Button, switch, slider, and segmented control composed like a settings sheet.
pub(super) fn controls_tile(m: Metrics) -> AnyView {
    let a = CONTROLS.accent;
    let button = Node::new()
        .style(styled(a, move |p| {
            TypedStyle::new()
                .height_px(m.px(28.0))
                .flex_row()
                .align_items(FlexAlign::Center)
                .padding_xy(m.px(14.0), 0.0)
                .radius(999.0)
                .bg(p.accent_solid)
        }))
        .child(label("Continue", a, m.px(11.5), 650, |p| p.on_accent));
    let toggle = Node::new()
        .style(styled(a, move |p| {
            TypedStyle::new()
                .width_px(m.px(44.0))
                .height_px(m.px(26.0))
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::FlexEnd)
                .padding(m.px(2.0))
                .radius(999.0)
                .bg(p.ready_green)
        }))
        .child(knob(m.px(22.0), a));
    let slider = Node::new()
        .style(
            TypedStyle::new()
                .width_px(m.px(156.0))
                .height_px(m.px(18.0))
                .position_relative()
                .flex_row()
                .align_items(FlexAlign::Center),
        )
        .child(
            Node::new()
                .style(styled(a, move |p| {
                    TypedStyle::new()
                        .width_pct(100.0)
                        .height_px(m.px(4.0))
                        .radius(999.0)
                        .bg(alpha(p.ink, 30))
                }))
                .child(Node::new().style(styled(a, move |p| {
                    TypedStyle::new()
                        .width_pct(62.0)
                        .height_pct(100.0)
                        .radius(999.0)
                        .bg(p.accent_solid)
                }))),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(m.px(1.0))
                        .inset_left_px(m.px(156.0 * 0.62 - 8.0)),
                )
                .child(knob(m.px(16.0), a)),
        );
    let segments: Vec<AnyView> = ["Day", "Week", "Month"]
        .into_iter()
        .map(|text| {
            let active = text == "Week";
            AnyView::new(
                Node::new()
                    .style(styled(a, move |p| {
                        let st = TypedStyle::new()
                            .flex_1()
                            .height_pct(100.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center)
                            .radius(m.px(6.0));
                        if active {
                            st.bg(if p.is_dark {
                                alpha(p.ink, 40)
                            } else {
                                ColorRgba::WHITE
                            })
                            .box_shadows([BoxShadow::new(
                                0.0,
                                1.0,
                                3.0,
                                BentoPalette::shadow(p.shadow_black, 40),
                            )])
                        } else {
                            st
                        }
                    }))
                    .child(label(
                        text,
                        a,
                        m.px(10.5),
                        if active { 650 } else { 500 },
                        move |p| {
                            if active { p.ink } else { p.ink_muted }
                        },
                    )),
            )
        })
        .collect();
    let segmented = Node::new()
        .style(styled(a, move |p| {
            TypedStyle::new()
                .width_px(m.px(156.0))
                .height_px(m.px(26.0))
                .flex_row()
                .padding(m.px(2.0))
                .radius(m.px(8.0))
                .bg(alpha(p.ink, 18))
        }))
        .children(segments);

    let art = Node::new()
        .style(
            TypedStyle::new()
                .flex_col()
                .align_items(FlexAlign::Center)
                .gap(m.px(11.0)),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_px(m.px(156.0))
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween),
                )
                .child(button)
                .child(toggle),
        )
        .child(slider)
        .child(segmented);
    AnyView::new(overview_tile(
        &CONTROLS,
        m,
        None,
        AnyView::new(art),
        caption("Button · Toggle · Slider · Segmented control", m, a),
    ))
}

fn knob(size: f32, a: BentoAccent) -> Node {
    Node::new().style(styled(a, move |p| {
        TypedStyle::new()
            .width_px(size)
            .height_px(size)
            .flex_shrink(0.0)
            .radius(999.0)
            .bg(ColorRgba::WHITE)
            .box_shadows([BoxShadow::new(
                0.0,
                1.0,
                3.0,
                BentoPalette::shadow(p.shadow_black, 70),
            )])
    }))
}
