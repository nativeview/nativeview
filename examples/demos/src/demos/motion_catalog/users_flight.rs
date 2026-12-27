//! Column 4 top cards: Active Users Area Sparkline (`7d | 14d | 30d`) and Flight Progress Tracker.

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_motion::content::NumericDirection;
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::LayoutDirection;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{AriaRole, PointerEvents, TouchAction, WhiteSpace};
use nativeview_view::{
    AnyView, AriaProps, IntoAnyView, KeyedRemount, Node, Text, use_node_rect, use_node_ref,
};

use super::palette::{
    BLUE, BLUE_SOFT, SILKY_SPRING, SNAP_SPRING, card_node, card_style, focus_ring_style,
    focusable_mod, lerp_color, palette, row_center, use_continuous_loop, use_spring_signal,
};
use super::shared::{SlidingTrackStyle, icons, rolling_metric, sliding_pill_track};
use super::vector::{
    circle_path, filled_svg_reactive, smooth_area_path, smooth_curve_path, solid_icon,
    stroked_svg_reactive,
};

#[derive(Clone, Copy)]
struct UsersSeries {
    label: &'static str,
    count: u32,
    delta_tenths: u32,
    pts: [f32; 13],
}

const USER_SERIES: [UsersSeries; 3] = [
    UsersSeries {
        label: "7d",
        count: 1240,
        delta_tenths: 125,
        pts: [0.18, 0.34, 0.24, 0.28, 0.48, 0.36, 0.42, 0.56, 0.48, 0.68, 0.60, 0.80, 0.66],
    },
    UsersSeries {
        label: "14d",
        count: 1899,
        delta_tenths: 161,
        pts: [0.22, 0.30, 0.44, 0.36, 0.52, 0.62, 0.50, 0.66, 0.74, 0.64, 0.82, 0.76, 0.86],
    },
    UsersSeries {
        label: "30d",
        count: 2880,
        delta_tenths: 215,
        pts: [0.20, 0.36, 0.22, 0.42, 0.62, 0.55, 0.66, 0.48, 0.58, 0.72, 0.94, 0.78, 0.72],
    },
];

fn format_thousands(n: u32) -> String {
    if n >= 1000 {
        format!("{},{:03}", n / 1000, n % 1000)
    } else {
        n.to_string()
    }
}

/// 16. Active Users Area Sparkline card (`7d | 14d | 30d`).
#[must_use]
pub fn active_users_card() -> AnyView {
    let range_idx = LocalSignal::new(0usize);
    let blend = use_spring_signal(0.0, SILKY_SPRING, move || range_idx.get() as f32);
    let chart_ref = use_node_ref();
    let chart_rect = use_node_rect(chart_ref);
    let chart_w = move || {
        chart_rect
            .get()
            .filter(|r| r.width.is_finite() && r.width > 40.0)
            .map_or(228.0, |r| r.width.clamp(160.0, 420.0))
    };

    let pts_memo = Memo::new(move || -> (f32, Vec<(f32, f32)>) {
        let w = chart_w();
        let b = blend.get().clamp(0.0, 2.0);
        let lo = (b.floor() as usize).min(1);
        let hi = (lo + 1).min(2);
        let t = (b - lo as f32).clamp(0.0, 1.0);
        let pts = (0..13)
            .map(|i| {
                let y_norm = USER_SERIES[lo].pts[i]
                    + (USER_SERIES[hi].pts[i] - USER_SERIES[lo].pts[i]) * t;
                let x = 4.0 + (i as f32 / 12.0) * (w - 12.0);
                let y = 52.0 - y_norm * 44.0;
                (x, y)
            })
            .collect();
        (w, pts)
    });

    let chart_view = KeyedRemount::new(
        move || chart_w().round() as i32,
        move |&wi: &i32| {
            let w = wi as f32;
            let area_fill = filled_svg_reactive(w, 58.0, w, 58.0, move || {
                let (_, pts) = pts_memo.get();
                let last = pts.last().copied().unwrap_or((w - 8.0, 20.0));
                vec![
                    (smooth_area_path(&pts, 56.0), ColorRgba::rgba(0x1D, 0x5B, 0xFF, 0x1A)),
                    (circle_path(last.0, last.1, 6.0), BLUE_SOFT),
                    (circle_path(last.0, last.1, 3.2), BLUE),
                ]
            });

            let line_stroke = stroked_svg_reactive(
                w,
                58.0,
                w,
                58.0,
                2.0,
                move || vec![smooth_curve_path(&pts_memo.get().1)],
                move || lerp_color(palette().ink, BLUE, blend.get().clamp(0.0, 1.0)),
            );

            Node::new()
                .style(
                    TypedStyle::new()
                        .position_relative()
                        .width_px(w)
                        .height_px(58.0),
                )
                .child(area_fill)
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .position_absolute()
                                .inset_left_px(0.0)
                                .inset_top_px(0.0),
                        )
                        .child(line_stroke),
                )
        },
    );

    let switcher = sliding_pill_track(
        "mc-users-range",
        "Active users timeframe",
        USER_SERIES.len(),
        range_idx,
        SlidingTrackStyle {
            slot_w: 68.0,
            slot_h: 28.0,
            gap: 4.0,
            pill_radius: 10.0,
            spring: SNAP_SPRING,
            elevated_pill: true,
        },
        move |idx| range_idx.set(idx),
        |idx, selected| {
            Text(USER_SERIES[idx].label)
                .style(move || {
                    let p = palette();
                    TypedStyle::new()
                        .font_size(11.5)
                        .font_weight(if selected { 600 } else { 500 })
                        .color(if selected { p.ink } else { p.ink_secondary })
                })
                .into_any_view()
        },
    );

    card_node("mc-active-users", 16.0, 14.0)
        .child(Text("Active users").style(move || {
            TypedStyle::new().font_size(12.5).font_weight(500).color(palette().ink_secondary)
        }))
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .margin_top(2.0)
                        .align_items(FlexAlign::FlexEnd)
                        .justify_content(FlexJustify::SpaceBetween),
                )
                .child(rolling_metric(
                    move || format_thousands(USER_SERIES[range_idx.get()].count),
                    move || f64::from(USER_SERIES[range_idx.get()].count),
                    || {
                        TypedStyle::new()
                            .font_size(26.0)
                            .font_weight(500)
                            .letter_spacing(-0.6)
                            .color(palette().ink)
                    },
                    NumericDirection::Auto,
                ))
                .child(rolling_metric(
                    move || {
                        let d = USER_SERIES[range_idx.get()].delta_tenths;
                        format!("+{}.{}%", d / 10, d % 10)
                    },
                    move || f64::from(USER_SERIES[range_idx.get()].delta_tenths),
                    || {
                        TypedStyle::new()
                            .font_size(12.0)
                            .font_weight(500)
                            .margin_bottom(4.0)
                            .color(palette().ink_secondary)
                    },
                    NumericDirection::Auto,
                )),
        )
        .child(
            Node::new()
                .node_ref(chart_ref)
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .height_px(58.0)
                        .margin_top(6.0)
                        .margin_bottom(8.0),
                )
                .child(chart_view),
        )
        .child(
            Node::new()
                .style(move || {
                    row_center(0.0)
                        .width_pct(100.0)
                        .padding(3.0)
                        .radius(13.0)
                        .bg(palette().inset)
                })
                .child(switcher),
        )
        .into_any_view()
}

/// 17. Flight Progress Tracker (`LHR London -> OPO Porto`) with cruising airplane & scrubbable route.
#[must_use]
pub fn flight_tracker_card() -> AnyView {
    let progress = LocalSignal::new(0.18f32);
    let playing = LocalSignal::new(true);
    let scrubbing = LocalSignal::new(false);
    let track_ref = use_node_ref();
    let track_rect = use_node_rect(track_ref);

    let _loop = use_continuous_loop(
        move || playing.get() && !scrubbing.get(),
        || {},
        move |dt| {
            let next = progress.peek() + dt * 0.085;
            progress.set(if next >= 1.06 { 0.0 } else { next });
            true
        },
    );

    let track_w_now = move || {
        track_rect
            .get()
            .filter(|r| r.width.is_finite() && r.width > 40.0)
            .map_or(118.0, |r| r.width.clamp(80.0, 260.0))
    };

    let scrub_to = move |x: f32, norm_x: Option<f32>| {
        let ratio = if let Some(r) = track_rect.peek().filter(|r| r.width > 1.0) {
            ((x - r.x) / r.width).clamp(0.0, 1.0)
        } else {
            norm_x.unwrap_or(0.5).clamp(0.0, 1.0)
        };
        progress.set(ratio);
    };

    let route_dots: Vec<AnyView> = (0..12)
        .map(|i| {
            let frac = (i as f32 + 0.5) / 12.0;
            Node::new()
                .style(move || {
                    let p = palette();
                    let passed = frac <= progress.get().clamp(0.0, 1.0);
                    TypedStyle::new()
                        .width_px(3.5)
                        .height_px(2.0)
                        .radius(1.0)
                        .bg(if passed { BLUE } else { p.muted_fill })
                })
                .into_any_view()
        })
        .collect();

    let city_col = |code: &'static str, city: &'static str, right_align: bool| {
        Node::new()
            .style(TypedStyle::col().gap(2.0).align_items(if right_align {
                FlexAlign::FlexEnd
            } else {
                FlexAlign::FlexStart
            }))
            .child(Text(code).style(move || {
                TypedStyle::new()
                    .font_size(15.0)
                    .font_weight(600)
                    .letter_spacing(-0.2)
                    .color(palette().ink)
            }))
            .child(Text(city).style(move || {
                TypedStyle::new().font_size(10.5).color(palette().ink_tertiary)
            }))
    };

    Node::new()
        .test_id("mc-flight-tracker")
        .style(move || {
            let p = palette();
            card_style(&p, 22.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .padding_xy(14.0, 12.0)
                .gap(8.0)
        })
        .child(city_col("LHR", "London", false))
        .child(
            Node::new()
                .style(
                    TypedStyle::col()
                        .flex_grow(1.0)
                        .min_width_px(0.0)
                        .align_items(FlexAlign::Stretch)
                        .gap(6.0),
                )
                .child(
                    Text(move || {
                        let p = progress.get().clamp(0.0, 1.0);
                        if p >= 0.98 {
                            "Landed".to_owned()
                        } else {
                            let mins = ((1.0 - p) * 165.0).round().max(1.0) as u32;
                            format!("{mins} min left")
                        }
                    })
                    .style(move || {
                        TypedStyle::new()
                            .width_pct(100.0)
                            .font_size(10.5)
                            .tabular_nums()
                            .text_align(nativeview_tables::tables::TextAlign::Center)
                            .color(palette().ink_tertiary)
                            .white_space(WhiteSpace::NoWrap)
                    }),
                )
                .child(
                    Node::new()
                        .node_ref(track_ref)
                        .test_id("mc-flight-route")
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Slider)
                                .label("Flight route progress")
                                .value_min(0.0)
                                .value_max(100.0)
                                .value_now(move || Some((progress.get().clamp(0.0, 1.0) * 100.0).round()))
                                .value_text(move || {
                                    let p = progress.get().clamp(0.0, 1.0);
                                    if p >= 0.98 {
                                        Cow::Borrowed("Landed")
                                    } else {
                                        let mins = ((1.0 - p) * 165.0).round().max(1.0) as u32;
                                        Cow::Owned(format!("{mins} minutes remaining"))
                                    }
                                }),
                        )
                        .with(focusable_mod())
                        .on_pointer(InteractionEvent::PointerDown, move |cx| {
                            cx.stop_propagation();
                            scrubbing.set(true);
                            let _ = cx.set_pointer_capture(cx.current_target());
                            scrub_to(cx.event().x(), cx.event().target_norm_x());
                        })
                        .on_pointer(InteractionEvent::PointerMove, move |cx| {
                            if scrubbing.peek() {
                                scrub_to(cx.event().x(), cx.event().target_norm_x());
                            }
                        })
                        .on_pointer(InteractionEvent::PointerUp, move |_| scrubbing.set(false))
                        .on_pointer(InteractionEvent::PointerCancel, move |_| scrubbing.set(false))
                        .on_pointer(InteractionEvent::LostPointerCapture, move |_| {
                            scrubbing.set(false);
                        })
                        .on_key(InteractionEvent::KeyDown, move |cx| match cx.event().key() {
                            "ArrowRight" => {
                                cx.stop_propagation();
                                progress.set((progress.peek() + 0.1).min(1.0));
                            }
                            "ArrowLeft" => {
                                cx.stop_propagation();
                                progress.set((progress.peek() - 0.1).max(0.0));
                            }
                            "Home" => {
                                cx.stop_propagation();
                                progress.set(0.0);
                            }
                            "End" => {
                                cx.stop_propagation();
                                progress.set(1.0);
                            }
                            " " => {
                                cx.stop_propagation();
                                playing.set(!playing.peek());
                            }
                            _ => {}
                        })
                        .style(move || {
                            focus_ring_style(
                                TypedStyle::row()
                                    .direction(LayoutDirection::Ltr)
                                    .position_relative()
                                    .width_pct(100.0)
                                    .height_px(20.0)
                                    .radius(6.0)
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .cursor(CursorKind::ColResize)
                                    .touch_action(TouchAction::NONE),
                                palette().focus,
                            )
                        })
                        .child(Node::new().style(move || {
                            TypedStyle::new()
                                .width_px(7.0)
                                .height_px(7.0)
                                .radius(999.0)
                                .border(1.8, palette().ink)
                                .bg(palette().card)
                                .z_index(1)
                        }))
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::row()
                                        .flex_grow(1.0)
                                        .padding_xy(3.0, 0.0)
                                        .align_items(FlexAlign::Center)
                                        .justify_content(FlexJustify::SpaceBetween),
                                )
                                .children(route_dots),
                        )
                        .child(Node::new().style(move || {
                            let landed = progress.get() >= 0.98;
                            TypedStyle::new()
                                .width_px(7.0)
                                .height_px(7.0)
                                .radius(999.0)
                                .border(1.8, if landed { BLUE } else { palette().ink })
                                .bg(if landed { BLUE } else { palette().card })
                                .z_index(1)
                        }))
                        .child(Node::new().style(move || {
                            let span = (track_w_now() - 10.0).max(0.0);
                            let w = (progress.get().clamp(0.0, 1.0) * span).clamp(0.0, span);
                            TypedStyle::new()
                                .position_absolute()
                                .inset_left_px(5.0)
                                .inset_top_px(9.0)
                                .width_px(w)
                                .height_px(2.0)
                                .radius(1.0)
                                .bg(BLUE)
                                .pointer_events(PointerEvents::None)
                        }))
                        .child(
                            Node::new()
                                .style(move || {
                                    let span = (track_w_now() - 22.0).max(0.0);
                                    let x = 2.0 + progress.get().clamp(0.0, 1.0) * span;
                                    TypedStyle::new()
                                        .position_absolute()
                                        .inset_left_px(0.0)
                                        .inset_top_px(1.0)
                                        .translate_x(x)
                                        .z_index(3)
                                        .pointer_events(PointerEvents::None)
                                })
                                .child(solid_icon(24.0, 18.0, icons::PLANE_RIGHT, || BLUE)),
                        ),
                ),
        )
        .child(city_col("OPO", "Porto", true))
        .into_any_view()
}
