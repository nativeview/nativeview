//! Column 4 playful pills ("Shoot a three" basketball arc button and "Say hello" cursor-tracking
//! eyes pill) plus the right-hand miniature preview column.

use core::cell::Cell;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{
    AriaRole, BoxShadow, Overflow, PointerEvents, UserSelect, WhiteSpace,
};
use nativeview_view::{
    AnyView, AriaProps, IntoAnyView, KeyedRemount, Node, Text, use_node_rect, use_node_ref,
};

use super::palette::{
    BALL_ORANGE, BLUE, BOUNCY_SPRING, COURT_ORANGE, SNAP_SPRING, WHITE, interactive_style,
    is_reduced_motion, is_rtl, lerp_color, palette, row_center, use_continuous_loop,
    use_scaled_loop, use_spring_signal, wire_button_activation,
};
use super::vector::{filled_svg_reactive, rounded_rect_path, stroked_icon, stroked_svg_reactive};

/// "Shoot a three" basketball shot micro-interaction button (`Shoot a three -> Deep three -> Swish! +3`).
#[must_use]
pub fn shoot_three_button() -> AnyView {
    let active = LocalSignal::new(false);
    let t_sig = LocalSignal::new(0.0f32);
    let btn_ref = use_node_ref();
    let btn_rect = use_node_rect(btn_ref);
    let btn_w = move || {
        btn_rect
            .get()
            .filter(|r| r.width.is_finite() && r.width > 120.0)
            .map_or(260.0, |r| r.width.clamp(200.0, 440.0))
    };

    let loop_handle = use_scaled_loop(move |dt| {
        if !active.peek() {
            return false;
        }
        if is_reduced_motion() {
            t_sig.set(1.15);
            return false;
        }
        let next = t_sig.peek() + dt;
        if next >= 2.35 {
            active.set(false);
            t_sig.set(0.0);
            false
        } else {
            t_sig.set(next);
            true
        }
    });

    let loop_fire = loop_handle.clone();
    let shoot = move || {
        if is_reduced_motion() {
            let next = !active.peek();
            active.set(next);
            t_sig.set(if next { 1.15 } else { 0.0 });
            return;
        }
        active.set(true);
        t_sig.set(0.001);
        loop_fire.start();
    };

    let court_mix = use_spring_signal(0.0, SNAP_SPRING, move || {
        if active.get() { 1.0 } else { 0.0 }
    });

    let court_layers = KeyedRemount::new(
        move || btn_w().round() as i32,
        move |&wi: &i32| {
            let w = wi as f32;
            let half = w * 0.5;
            let hoop_x = w - 44.0;
            let court_art = stroked_svg_reactive(
                w,
                48.0,
                w,
                48.0,
                1.2,
                move || {
                    let t = t_sig.get();
                    let swish_wobble = if t > 0.75 && t < 1.45 {
                        ((t - 0.75) * 26.0).sin() * 2.6 * (1.0 - (t - 0.75) / 0.7)
                    } else {
                        0.0
                    };
                    vec![
                        format!("M{half:.1} 0 V48"),
                        format!(
                            "M{:.1} 24 A16 16 0 1 0 {:.1} 24 A16 16 0 1 0 {:.1} 24 Z",
                            half - 16.0,
                            half + 16.0,
                            half - 16.0
                        ),
                        "M0 6 Q46 24 0 42".to_owned(),
                        format!("M{w:.1} 6 Q{:.1} 24 {w:.1} 42", w - 46.0),
                        format!(
                            "M{:.1} 22 L{:.1} 35 L{:.1} 35 L{:.1} 22 M{:.1} 22 L{:.1} 35 M{:.1} 22 L{:.1} 35",
                            hoop_x,
                            hoop_x + 4.0 + swish_wobble,
                            hoop_x + 18.0 + swish_wobble,
                            hoop_x + 22.0,
                            hoop_x + 6.0,
                            hoop_x + 8.0 + swish_wobble,
                            hoop_x + 16.0,
                            hoop_x + 14.0 + swish_wobble
                        ),
                    ]
                },
                move || ColorRgba::rgba(0xFF, 0xFF, 0xFF, (court_mix.get().clamp(0.0, 1.0) * 68.0) as u8),
            );

            let hoop_rim = filled_svg_reactive(w, 48.0, w, 48.0, move || {
                let alpha = (court_mix.get().clamp(0.0, 1.0) * 240.0) as u8;
                if alpha < 8 {
                    return Vec::new();
                }
                let dark = ColorRgba::rgba(0x11, 0x12, 0x15, alpha);
                vec![
                    (rounded_rect_path(w - 21.0, 6.0, 3.0, 22.0, 1.5), dark),
                    (rounded_rect_path(w - 46.0, 20.0, 27.0, 3.0, 1.5), dark),
                ]
            });

            Node::new()
                .style(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(0.0)
                        .inset_right_px(0.0)
                        .inset_bottom_px(0.0)
                        .inset_left_px(0.0)
                        .radius(999.0)
                        .overflow(Overflow::Hidden)
                        .pointer_events(PointerEvents::None),
                )
                .child(court_art)
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .position_absolute()
                                .inset_left_px(0.0)
                                .inset_top_px(0.0),
                        )
                        .child(hoop_rim),
                )
        },
    );

    let ball_view = Node::new()
        .aria(AriaProps::new().hidden(true))
        .style(move || {
            let is_on = active.get();
            let t = t_sig.get();
            let w = btn_w();
            if !is_on {
                return TypedStyle::new()
                    .position_absolute()
                    .inset_left_px(18.0)
                    .inset_top_px(14.0)
                    .width_px(20.0)
                    .height_px(20.0)
                    .opacity(0.0)
                    .pointer_events(PointerEvents::None);
            }
            let land_x = w - 42.0;
            let (bx, by, rot, opacity) = if t < 0.78 {
                let u = (t / 0.78).clamp(0.0, 1.0);
                let x = 20.0 + u * (land_x - 20.0);
                let arc_y = -48.0 * 4.0 * u * (1.0 - u);
                (x, 14.0 + arc_y, u * 540.0, 1.0)
            } else {
                let u = ((t - 0.78) / 0.45).clamp(0.0, 1.0);
                let fade = if t > 1.45 {
                    (1.0 - (t - 1.45) / 0.45).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                (land_x, 14.0 + u * 16.0, 540.0 + u * 90.0, fade)
            };
            row_center(0.0)
                .position_absolute()
                .inset_left_px(0.0)
                .inset_top_px(0.0)
                .width_px(20.0)
                .height_px(20.0)
                .radius(999.0)
                .bg(BALL_ORANGE)
                .border(1.5, ColorRgba::rgb(0xFF, 0xD8, 0xA8))
                .translate(bx, by)
                .rotate(rot)
                .opacity(opacity)
                .z_index(6)
                .pointer_events(PointerEvents::None)
        })
        .child(stroked_icon(
            24.0,
            16.0,
            1.6,
            &["M3 12 H21", "M12 3 V21", "M6 5 Q12 12 6 19", "M18 5 Q12 12 18 19"],
            || ColorRgba::rgba(0x1E, 0x15, 0x10, 0xCC),
        ));

    const CONFETTI: [(f32, f32, ColorRgba); 6] = [
        (-16.0, -24.0, BLUE),
        (12.0, -28.0, ColorRgba::rgb(0xF5, 0x9E, 0x0B)),
        (24.0, -14.0, ColorRgba::rgb(0xEC, 0x48, 0x99)),
        (18.0, 14.0, ColorRgba::rgb(0x10, 0xB9, 0x81)),
        (-12.0, 18.0, ColorRgba::rgb(0x8B, 0x5C, 0xF6)),
        (6.0, -16.0, WHITE),
    ];
    let confetti_dots: Vec<AnyView> = CONFETTI
        .iter()
        .copied()
        .map(|(dx, dy, col)| {
            Node::new()
                .aria(AriaProps::new().hidden(true))
                .style(move || {
                    let t = t_sig.get();
                    let burst = if active.get() && t >= 0.78 {
                        ((t - 0.78) / 0.85).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let opacity = if burst > 0.01 && burst < 1.0 {
                        (1.0 - burst).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    TypedStyle::new()
                        .position_absolute()
                        .inset_right_px(32.0)
                        .inset_top_px(20.0)
                        .width_px(5.0)
                        .height_px(5.0)
                        .radius(1.5)
                        .bg(col)
                        .translate(dx * burst, dy * burst)
                        .rotate(burst * 180.0)
                        .opacity(opacity)
                        .z_index(7)
                        .pointer_events(PointerEvents::None)
                })
                .into_any_view()
        })
        .collect();

    wire_button_activation(
        Node::new()
            .node_ref(btn_ref)
            .test_id("mc-shoot-three")
            .aria(AriaProps::new().role(AriaRole::Button).label("Shoot a three basketball animation")),
        shoot,
    )
    .style(move || {
        let p = palette();
        let mix = court_mix.get().clamp(0.0, 1.0);
        let bg = lerp_color(p.card, COURT_ORANGE, mix);
        interactive_style(
            row_center(0.0)
                .position_relative()
                .width_pct(100.0)
                .height_px(48.0)
                .radius(999.0)
                .bg(bg)
                .border(1.0, if mix > 0.2 { COURT_ORANGE } else { p.border })
                .box_shadows([
                    BoxShadow::new(0.0, 1.0, 2.0, p.shadow_contact.into()),
                    BoxShadow::new(0.0, 6.0, 18.0, p.shadow_ambient.into()),
                ])
                .overflow(Overflow::Visible)
                .user_select(UserSelect::None)
                .on_active_with(|patch| patch.scale(0.98)),
            p.focus,
        )
    })
    .child(court_layers)
        .child(
            Text(move || {
                if !active.get() {
                    "Shoot a three"
                } else if t_sig.get() >= 0.78 {
                    "Swish! +3"
                } else {
                    "Deep three"
                }
            })
            .style(move || {
                let p = palette();
                let mix = court_mix.get().clamp(0.0, 1.0);
                let col = lerp_color(p.ink, ColorRgba::rgb(0x18, 0x12, 0x0E), mix);
                TypedStyle::new()
                    .position_relative()
                    .z_index(2)
                    .font_size(13.0)
                    .font_weight(600)
                    .color(col)
                    .white_space(WhiteSpace::NoWrap)
            }),
        )
        .child(ball_view)
        .children(confetti_dots)
        .into_any_view()
}

/// "Say hello" eye-tracking pill: pupils spring-track the live pointer relative to the pill's
/// measured rect across all layouts, blink naturally, and toggle `"Hello there!"`.
#[must_use]
pub fn say_hello_pill(cursor_pos: LocalSignal<Option<(f32, f32)>>) -> AnyView {
    let greeted = LocalSignal::new(false);
    let blink_sy = LocalSignal::new(1.0f32);
    let pill_ref = use_node_ref();
    let pill_rect = use_node_rect(pill_ref);

    let blink_clock = Cell::new(0.0f32);
    let _loop = use_continuous_loop(
        || true,
        move || {
            blink_sy.set_if_changed(1.0);
        },
        move |dt| {
            let t = (blink_clock.get() + dt) % 4.4;
            blink_clock.set(t);
            let sy = if t > 4.18 && t < 4.36 {
                let u = ((t - 4.18) / 0.18).clamp(0.0, 1.0);
                1.0 - (u * core::f32::consts::PI).sin() * 0.86
            } else {
                1.0
            };
            blink_sy.set_if_changed(sy);
            true
        },
    );

    let look_x = use_spring_signal(-2.5, BOUNCY_SPRING, move || {
        let Some((px, _)) = cursor_pos.get() else {
            return -2.5;
        };
        if let Some(r) = pill_rect.get().filter(|r| r.width > 1.0) {
            let eye_cx = if is_rtl() { r.x + 48.0 } else { r.x + r.width - 48.0 };
            ((px - eye_cx) / 48.0).clamp(-1.0, 1.0) * 5.2
        } else {
            -2.5
        }
    });
    let look_y = use_spring_signal(0.5, BOUNCY_SPRING, move || {
        let Some((_, py)) = cursor_pos.get() else {
            return 0.5;
        };
        if let Some(r) = pill_rect.get().filter(|r| r.height > 1.0) {
            let eye_cy = r.y + r.height * 0.5;
            ((py - eye_cy) / 48.0).clamp(-1.0, 1.0) * 4.8
        } else {
            0.5
        }
    });

    let eye = move |eye_idx: usize| -> AnyView {
        Node::new()
            .aria(AriaProps::new().hidden(true))
            .style(move || {
                let sy = if is_reduced_motion() {
                    1.0
                } else {
                    let b = blink_sy.get();
                    if b < 0.999 {
                        b
                    } else if greeted.get() {
                        0.82
                    } else {
                        1.0
                    }
                };
                row_center(0.0)
                    .width_px(28.0)
                    .height_px(28.0)
                    .radius(999.0)
                    .bg(WHITE)
                    .scale_xy(1.0, sy)
                    .overflow(Overflow::Hidden)
                    .pointer_events(PointerEvents::None)
            })
            .child(Node::new().style(move || {
                let offset = if eye_idx == 0 { -0.4 } else { 0.4 };
                TypedStyle::new()
                    .width_px(11.0)
                    .height_px(11.0)
                    .radius(999.0)
                    .bg(ColorRgba::rgb(0x11, 0x12, 0x15))
                    .translate(look_x.get() + offset, look_y.get())
            }))
            .into_any_view()
    };

    wire_button_activation(
        Node::new()
            .node_ref(pill_ref)
            .test_id("mc-say-hello")
            .aria(AriaProps::new().role(AriaRole::Button).label("Say hello interactive eyes")),
        move || greeted.set(!greeted.peek()),
    )
    .style(move || {
        let p = palette();
        let bg = if p.dark {
            ColorRgba::rgb(0x1E, 0x24, 0x33)
        } else {
            ColorRgba::rgb(0x11, 0x12, 0x15)
        };
        interactive_style(
            TypedStyle::row()
                .width_pct(100.0)
                .height_px(48.0)
                .padding_xy(18.0, 8.0)
                .radius(999.0)
                .bg(bg)
                .border(1.0, if p.dark { p.border } else { ColorRgba::TRANSPARENT })
                .box_shadows([BoxShadow::new(0.0, 4.0, 14.0, p.shadow_ambient.into())])
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .user_select(UserSelect::None)
                .on_active_with(|patch| patch.scale(0.97)),
            p.focus,
        )
    })
        .child(
            Text(move || if greeted.get() { "Hello there!" } else { "Say hello" }).style(
                move || {
                    TypedStyle::new()
                        .font_size(13.5)
                        .font_weight(500)
                        .color(WHITE)
                        .white_space(WhiteSpace::NoWrap)
                },
            ),
        )
        .child(
            Node::new()
                .style(TypedStyle::row().align_items(FlexAlign::Center).gap(4.0))
                .child(eye(0))
                .child(eye(1)),
        )
        .into_any_view()
}

/// Static zero-timer miniature preview right column for the gallery card.
#[must_use]
pub fn preview_column_right() -> AnyView {
    Node::new()
        .style(TypedStyle::col().gap(6.0).flex_grow(1.0).min_width_px(0.0))
        .child(
            Node::new()
                .style(move || {
                    let p = palette();
                    TypedStyle::col()
                        .height_px(46.0)
                        .radius(10.0)
                        .bg(p.card)
                        .border(1.0, p.border)
                        .padding(6.0)
                        .justify_content(FlexJustify::SpaceBetween)
                })
                .child(Text("1,240").style(move || {
                    TypedStyle::new()
                        .font_size(10.5)
                        .font_weight(600)
                        .tabular_nums()
                        .color(palette().ink)
                }))
                .child(
                    Node::new()
                        .style(TypedStyle::row().align_items(FlexAlign::FlexEnd).gap(2.5))
                        .children(
                            (0..7)
                                .map(|i| {
                                    let h = [8.0, 11.0, 14.0, 10.0, 16.0, 11.0, 8.0][i];
                                    Node::new()
                                        .style(move || {
                                            TypedStyle::new()
                                                .flex_grow(1.0)
                                                .height_px(h)
                                                .radius(2.5)
                                                .bg(if i == 4 { BLUE } else { palette().muted_fill })
                                        })
                                        .into_any_view()
                                })
                                .collect::<Vec<AnyView>>(),
                        ),
                ),
        )
        .child(
            Node::new()
                .style(
                    row_center(0.0)
                        .height_px(20.0)
                        .radius(999.0)
                        .bg(COURT_ORANGE),
                )
                .child(Text("Swish! +3").style(
                    TypedStyle::new()
                        .font_size(7.5)
                        .font_weight(600)
                        .color(ColorRgba::rgb(0x18, 0x12, 0x0E)),
                )),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .height_px(20.0)
                        .radius(999.0)
                        .bg(ColorRgba::rgb(0x11, 0x12, 0x15))
                        .padding_xy(8.0, 0.0)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween),
                )
                .child(Text("Say hello").style(
                    TypedStyle::new().font_size(7.5).font_weight(500).color(WHITE),
                ))
                .child(
                    Node::new()
                        .style(TypedStyle::row().gap(2.0))
                        .child(
                            Node::new()
                                .style(
                                    row_center(0.0)
                                        .width_px(8.0)
                                        .height_px(8.0)
                                        .radius(999.0)
                                        .bg(WHITE),
                                )
                                .child(Node::new().style(
                                    TypedStyle::new()
                                        .width_px(3.5)
                                        .height_px(3.5)
                                        .radius(999.0)
                                        .bg(ColorRgba::rgb(0x11, 0x12, 0x15))
                                        .translate(-0.8, 0.3),
                                )),
                        )
                        .child(
                            Node::new()
                                .style(
                                    row_center(0.0)
                                        .width_px(8.0)
                                        .height_px(8.0)
                                        .radius(999.0)
                                        .bg(WHITE),
                                )
                                .child(Node::new().style(
                                    TypedStyle::new()
                                        .width_px(3.5)
                                        .height_px(3.5)
                                        .radius(999.0)
                                        .bg(ColorRgba::rgb(0x11, 0x12, 0x15))
                                        .translate(-0.8, 0.3),
                                )),
                        ),
                ),
        )
        .into_any_view()
}
