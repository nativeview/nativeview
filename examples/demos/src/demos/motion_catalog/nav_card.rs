//! Smart Navigation live map card and Column 1 static gallery preview.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Overflow, PointerEvents, TextAlign, WhiteSpace};
use nativeview_view::{AnyView, AriaProps, IntoAnyView, Node, Text, use_node_rect, use_node_ref};

use super::palette::{
    BLUE, BLUE_SOFT, WHITE, card_style, interactive_style, is_reduced_motion, palette, row_center,
    use_continuous_loop, wire_button_activation,
};
use super::vector::{circle_path, filled_svg_reactive, rounded_rect_path};

/// Evaluates the vehicle's `(x, y, heading_deg, speed_kmh, line1, line2)` along the smooth right
/// turn onto Oak Avenue for normalized cycle progress `t ∈ [0, 1)`.
pub(crate) fn eval_nav_pose(t: f32) -> (f32, f32, f32, u32, &'static str, &'static str) {
    let t = t.rem_euclid(1.0);
    let (x, y, heading, speed, line1, line2) = if t < 0.38 {
        let u = t / 0.38;
        let y = 148.0 - u * 78.0;
        let dist = ((1.0 - u) * 45.0).round().max(5.0) as u32;
        let speed = (38.0 - u * 11.0).round() as u32;
        let l2 = if dist > 30 {
            "in 35 m"
        } else if dist > 18 {
            "in 25 m"
        } else {
            "in 14 m"
        };
        (164.0, y, 0.0, speed, "Turn right", l2)
    } else if t < 0.66 {
        let u = (t - 0.38) / 0.28;
        let ang = core::f32::consts::PI + u * core::f32::consts::FRAC_PI_2;
        let (s, c) = ang.sin_cos();
        let x = 192.0 + 28.0 * c;
        let y = 70.0 + 28.0 * s;
        let heading = u * 90.0;
        let speed = (26.0 + u * 6.0).round() as u32;
        (x, y, heading, speed, "Turn right", "on Oak Ave")
    } else {
        let u = (t - 0.66) / 0.34;
        let x = 192.0 + u * 54.0;
        let speed = (32.0 + u * 16.0).round() as u32;
        (x, 42.0, 90.0, speed, "Continue", "on Oak Ave")
    };
    (x, y, heading, speed, line1, line2)
}

/// 1. Smart Navigation live turn-by-turn map card.
#[must_use]
pub fn smart_navigation_card() -> AnyView {
    let progress = LocalSignal::new(0.22f32);
    let playing = LocalSignal::new(true);
    let map_ref = use_node_ref();
    let map_rect = use_node_rect(map_ref);

    let _loop = use_continuous_loop(
        move || playing.get(),
        || {},
        move |dt| {
            let next = (progress.peek() + dt * 0.145) % 1.0;
            progress.set(next);
            true
        },
    );

    let toggle_play = move || {
        if is_reduced_motion() {
            progress.set((progress.peek() + 0.34) % 1.0);
        } else {
            playing.set(!playing.peek());
        }
    };

    let map_svg = filled_svg_reactive(260.0, 162.0, 260.0, 162.0, move || {
        let p = palette();
        let t = progress.get();
        let (px, py, heading, _, _, _) = eval_nav_pose(t);
        let bg = if p.dark {
            ColorRgba::rgb(0x19, 0x1E, 0x29)
        } else {
            ColorRgba::rgb(0xF6, 0xF7, 0xF9)
        };
        let block = if p.dark {
            ColorRgba::rgb(0x22, 0x29, 0x37)
        } else {
            ColorRgba::rgb(0xEA, 0xEC, 0xF0)
        };
        let road = if p.dark {
            ColorRgba::rgb(0x14, 0x18, 0x22)
        } else {
            WHITE
        };
        let trail = ColorRgba::rgba(0x1D, 0x5B, 0xFF, 0x42);

        let mut layers = Vec::with_capacity(18);
        layers.push((rounded_rect_path(0.0, 0.0, 260.0, 162.0, 14.0), bg));
        for &(bx, by, bw, bh) in &[
            (116.0, 8.0, 38.0, 24.0),
            (174.0, 8.0, 36.0, 24.0),
            (220.0, 8.0, 34.0, 24.0),
            (116.0, 50.0, 38.0, 44.0),
            (174.0, 50.0, 36.0, 44.0),
            (220.0, 50.0, 34.0, 44.0),
            (116.0, 106.0, 38.0, 46.0),
            (174.0, 106.0, 36.0, 46.0),
            (220.0, 106.0, 34.0, 46.0),
        ] {
            layers.push((rounded_rect_path(bx, by, bw, bh, 5.0), block));
        }
        layers.push((rounded_rect_path(158.0, 0.0, 12.0, 162.0, 0.0), road));
        layers.push((rounded_rect_path(106.0, 36.0, 154.0, 12.0, 0.0), road));

        // Vertical trail centered cleanly on x = 164.0 (160.5..167.5) matching the turn arc.
        layers.push((rounded_rect_path(160.5, 68.0, 7.0, 94.0, 3.5), trail));
        if t < 0.38 {
            layers.push((
                rounded_rect_path(160.5, 68.0, 7.0, (py - 68.0).max(0.0), 3.5),
                BLUE,
            ));
        }
        layers.push((
            "M160.5 70 Q160.5 38.5 192 38.5 L256 38.5 L256 45.5 L192 45.5 Q167.5 45.5 167.5 70 Z"
                .to_owned(),
            BLUE,
        ));

        layers.push((circle_path(px, py, 14.5), BLUE_SOFT));
        let rad = heading.to_radians();
        let (sr, cr) = rad.sin_cos();
        let rot = |lx: f32, ly: f32| -> (f32, f32) { (px + lx * cr - ly * sr, py + lx * sr + ly * cr) };
        let (t0x, t0y) = rot(0.0, -11.5);
        let (t1x, t1y) = rot(8.5, 8.5);
        let (t2x, t2y) = rot(0.0, 4.2);
        let (t3x, t3y) = rot(-8.5, 8.5);
        layers.push((
            format!("M{t0x:.2} {t0y:.2} L{t1x:.2} {t1y:.2} L{t2x:.2} {t2y:.2} L{t3x:.2} {t3y:.2} Z"),
            WHITE,
        ));
        let (i0x, i0y) = rot(0.0, -8.5);
        let (i1x, i1y) = rot(6.2, 6.2);
        let (i2x, i2y) = rot(0.0, 2.8);
        let (i3x, i3y) = rot(-6.2, 6.2);
        layers.push((
            format!("M{i0x:.2} {i0y:.2} L{i1x:.2} {i1y:.2} L{i2x:.2} {i2y:.2} L{i3x:.2} {i3y:.2} Z"),
            BLUE,
        ));
        layers
    });

    let blue_dot = || {
        Node::new()
            .style(
                row_center(0.0)
                    .width_px(16.0)
                    .height_px(16.0)
                    .radius(999.0)
                    .bg(BLUE_SOFT)
                    .flex_shrink(0.0),
            )
            .child(Node::new().style(
                TypedStyle::new().width_px(7.0).height_px(7.0).radius(999.0).bg(BLUE),
            ))
    };

    let rail = Node::new()
        .style(move || {
            let p = palette();
            let fade_bg = if p.dark {
                ColorRgba::rgba(0x14, 0x18, 0x21, 0xEC)
            } else {
                ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0xEE)
            };
            TypedStyle::col()
                .position_absolute()
                .inset_left_px(0.0)
                .inset_top_px(0.0)
                .inset_bottom_px(0.0)
                .width_px(116.0)
                .padding_xy(12.0, 14.0)
                .justify_content(FlexJustify::SpaceBetween)
                .bg(fade_bg)
                .pointer_events(PointerEvents::None)
        })
        .child(Node::new().style(move || {
            TypedStyle::new()
                .position_absolute()
                .inset_left_px(19.5)
                .inset_top_px(24.0)
                .inset_bottom_px(24.0)
                .width_px(1.5)
                .bg(palette().divider)
        }))
        .child(
            Node::new()
                .style(TypedStyle::row().align_items(FlexAlign::Center).gap(8.0))
                .child(blue_dot())
                .child(Text("Destination").style(move || {
                    TypedStyle::new().font_size(11.0).font_weight(500).color(palette().ink)
                })),
        )
        .child(
            Node::new()
                .style(TypedStyle::row().align_items(FlexAlign::Center).gap(8.0))
                .child(Node::new().style(move || {
                    TypedStyle::new()
                        .width_px(16.0)
                        .height_px(16.0)
                        .radius(999.0)
                        .bg(palette().card)
                        .border(2.0, ColorRgba::rgba(0x1D, 0x5B, 0xFF, 0x55))
                        .flex_shrink(0.0)
                }))
                .child(
                    Node::new()
                        .style(TypedStyle::col().gap(1.0))
                        .child(Text(move || eval_nav_pose(progress.get()).4).style(move || {
                            TypedStyle::new()
                                .font_size(11.0)
                                .font_weight(500)
                                .line_height_px(13.0)
                                .color(palette().ink)
                                .white_space(WhiteSpace::NoWrap)
                        }))
                        .child(Text(move || eval_nav_pose(progress.get()).5).style(move || {
                            TypedStyle::new()
                                .font_size(10.5)
                                .font_weight(400)
                                .line_height_px(13.0)
                                .color(palette().ink_secondary)
                                .white_space(WhiteSpace::NoWrap)
                        })),
                ),
        )
        .child(
            Node::new()
                .style(TypedStyle::row().align_items(FlexAlign::Center).gap(8.0))
                .child(blue_dot())
                .child(Text(move || format!("{} km/h", eval_nav_pose(progress.get()).3)).style(
                    move || {
                        TypedStyle::new()
                            .font_size(11.0)
                            .font_weight(500)
                            .tabular_nums()
                            .color(palette().ink)
                            .white_space(WhiteSpace::NoWrap)
                    },
                )),
        );

    let map_stage = Node::new()
        .node_ref(map_ref)
        .style(move || {
            let p = palette();
            let bg = if p.dark {
                ColorRgba::rgb(0x19, 0x1E, 0x29)
            } else {
                ColorRgba::rgb(0xF6, 0xF7, 0xF9)
            };
            TypedStyle::new()
                .position_relative()
                .width_pct(100.0)
                .height_px(162.0)
                .radius(14.0)
                .bg(bg)
                .overflow(Overflow::Hidden)
        })
        .child(
            Node::new()
                .style(move || {
                    let shift = map_rect
                        .get()
                        .filter(|r| r.width > 260.0)
                        .map_or(0.0, |r| ((r.width - 260.0) * 0.5).min(64.0));
                    TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(shift)
                        .inset_top_px(0.0)
                        .pointer_events(PointerEvents::None)
                })
                .child(map_svg),
        )
        .child(rail);

    wire_button_activation(
        Node::new()
            .test_id("mc-smart-nav")
            .aria(AriaProps::new().role(AriaRole::Button).label("Smart navigation route preview")),
        toggle_play,
    )
    .style(move || {
        let p = palette();
        interactive_style(
            card_style(&p, 22.0)
                .padding(10.0)
                .gap(10.0)
                .overflow(Overflow::Hidden),
            p.focus,
        )
    })
        .child(map_stage)
        .child(
            Node::new()
                .style(TypedStyle::col().padding_xy(4.0, 2.0).gap(2.0))
                .child(Text("Smart navigation").style(move || {
                    TypedStyle::new().font_size(13.0).font_weight(600).color(palette().ink)
                }))
                .child(Text("Oak Avenue · 8 min remaining").style(move || {
                    TypedStyle::new().font_size(11.0).color(palette().ink_secondary)
                })),
        )
        .into_any_view()
}

/// Static zero-timer miniature preview strip representing Column 1 in the gallery card.
#[must_use]
pub fn preview_column_one() -> AnyView {
    Node::new()
        .style(TypedStyle::col().gap(6.0).flex_grow(1.0).min_width_px(0.0))
        .child(
            Node::new()
                .style(move || {
                    let p = palette();
                    TypedStyle::col()
                        .height_px(64.0)
                        .radius(10.0)
                        .bg(p.card)
                        .border(1.0, p.border)
                        .padding(6.0)
                        .justify_content(FlexJustify::SpaceBetween)
                })
                .child(
                    Node::new()
                        .style(TypedStyle::row().justify_content(FlexJustify::SpaceBetween))
                        .child(Node::new().style(
                            TypedStyle::new().width_px(8.0).height_px(8.0).radius(999.0).bg(BLUE),
                        ))
                        .child(Node::new().style(
                            TypedStyle::new().width_px(26.0).height_px(4.0).radius(2.0).bg(BLUE),
                        )),
                )
                .child(Text("Smart nav").style(move || {
                    TypedStyle::new()
                        .font_size(8.5)
                        .font_weight(600)
                        .color(palette().ink)
                        .text_align(TextAlign::Left)
                })),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = palette();
                    TypedStyle::row()
                        .height_px(22.0)
                        .radius(8.0)
                        .bg(p.card)
                        .border(1.0, p.border)
                        .padding(3.0)
                        .gap(4.0)
                        .align_items(FlexAlign::Center)
                })
                .child(
                    Node::new()
                        .style(move || {
                            let p = palette();
                            row_center(0.0)
                                .flex_grow(1.0)
                                .height_px(16.0)
                                .radius(5.0)
                                .bg(p.pill_fill)
                        })
                        .child(Text("72%").style(move || {
                            TypedStyle::new()
                                .font_size(7.5)
                                .font_weight(600)
                                .color(palette().pill_ink)
                        })),
                )
                .child(Node::new().style(move || {
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .height_px(6.0)
                        .radius(3.0)
                        .bg(palette().muted_fill)
                })),
        )
        .into_any_view()
}
