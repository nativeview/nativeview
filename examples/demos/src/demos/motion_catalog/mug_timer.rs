//! Column 2 middle cards: Studio Mug Curved Radial Dial and Rolling Countdown Timer.

use std::borrow::Cow;
use core::f32::consts::{FRAC_PI_2, PI, TAU};

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_haptics::{NodeHapticExt, PressHaptic};
use nativeview_motion::content::NumericDirection;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{
    AriaRole, BoxShadow, Overflow, PointerEvents, TouchAction, UserSelect,
};
use nativeview_ui::{Dial, DialPaint, DialScale, DialShape};
use nativeview_view::{AnyView, AriaProps, IntoAnyView, Node, Text, use_node_rect, use_node_ref};

use super::palette::{
    BLUE, SNAP_SPRING, WHITE, card_node, focus_ring_style, focusable_mod, interactive_style,
    is_reduced_motion, palette, row_center, use_continuous_loop,
};
use super::shared::{icons, rolling_metric};
use super::vector::stroked_icon;

const DIAL_BOX_W: f32 = 124.0;
const DIAL_BOX_H: f32 = 114.0;
const DIAL_SIZE: f32 = 184.0;
const DIAL_LEFT: f32 = 22.0;
const DIAL_TOP: f32 = 12.0;
const DIAL_CX: f32 = DIAL_LEFT + DIAL_SIZE * 0.5; // 114.0
const DIAL_CY: f32 = DIAL_TOP + DIAL_SIZE * 0.5; // 104.0

/// Maps a local pointer coordinate inside the Studio Mug radial box (`124 × 114`, circle center
/// `(114, 104)`) onto a target mug temperature in `25..=60 °C`, clamping cleanly past either end
/// without angular wrap-around jumps.
pub(crate) fn mug_temp_from_point(lx: f32, ly: f32) -> f32 {
    let dx = lx - DIAL_CX;
    let dy = ly - DIAL_CY;
    let mut ang = dy.atan2(dx);
    if ang < 0.0 {
        ang += TAU;
    }
    // Upper-left quarter-circle runs clockwise from PI (25°C, 9 o'clock) to 1.5*PI (60°C, 12 o'clock).
    let start = PI;
    let end = PI + FRAC_PI_2;
    let clamped = if (start..=end).contains(&ang) {
        ang
    } else if ang < start {
        // Bottom half: left side snaps to 25°C (start), right side snaps to nearest endpoint.
        if ang > FRAC_PI_2 * 0.5 { start } else { end }
    } else {
        // Upper-right quadrant past 12 o'clock: stay pinned at 60°C (end).
        end
    };
    let norm = ((clamped - start) / FRAC_PI_2).clamp(0.0, 1.0);
    (25.0 + norm * 35.0).round().clamp(25.0, 60.0)
}

/// 8. Studio Mug Curved Radial Dial card.
#[must_use]
pub fn studio_mug_card() -> AnyView {
    let target_temp = LocalSignal::new(42.0f32);
    let dragging = LocalSignal::new(false);
    let dial_ref = use_node_ref();
    let dial_rect = use_node_rect(dial_ref);

    let apply_pointer = move |x: f32, y: f32, norm_x: Option<f32>, norm_y: Option<f32>| {
        let (lx, ly) = if let Some(r) = dial_rect.peek().filter(|r| r.width > 1.0 && r.height > 1.0)
        {
            (x - r.x, y - r.y)
        } else {
            (norm_x.unwrap_or(0.5) * DIAL_BOX_W, norm_y.unwrap_or(0.3) * DIAL_BOX_H)
        };
        target_temp.set(mug_temp_from_point(lx, ly));
    };

    let thumb_view = Node::new()
        .style(
            TypedStyle::new()
                .width_px(13.0)
                .height_px(13.0)
                .radius(999.0)
                .bg(WHITE)
                .border(3.0, BLUE)
                .box_shadows([BoxShadow::new(
                    0.0,
                    2.0,
                    6.0,
                    ColorRgba::rgba(0x1D, 0x5B, 0xFF, 0x44).into(),
                )]),
        )
        .into_any_view();

    let arc_dial = Dial::builder()
        .value(move || target_temp.get() - 25.0)
        .min(0.0)
        .max(35.0)
        .size_px(DIAL_SIZE)
        .thickness_px(11.0)
        .shape(DialShape::Arc {
            start_rad: PI,
            sweep_rad: FRAC_PI_2,
        })
        .scale(DialScale::Ticks(30))
        .track(move || Some(DialPaint::Solid(palette().muted_fill)))
        .fill(move || Some(DialPaint::Solid(palette().ink)))
        .marker_view(thumb_view)
        .spring(Some(SNAP_SPRING))
        .build();

    let dial_zone = Node::new()
        .node_ref(dial_ref)
        .test_id("mc-mug-dial")
        .aria(
            AriaProps::new()
                .role(AriaRole::Slider)
                .label("Mug target temperature")
                .value_min(25.0)
                .value_max(60.0)
                .value_now(move || Some(target_temp.get()))
                .value_text(move || {
                    Cow::Owned(format!("{} degrees Celsius", target_temp.get().round() as i32))
                }),
        )
        .with(focusable_mod())
        .haptic(PressHaptic::Selection)
        .on_pointer(InteractionEvent::PointerDown, move |cx| {
            cx.stop_propagation();
            dragging.set(true);
            let _ = cx.set_pointer_capture(cx.current_target());
            apply_pointer(
                cx.event().x(),
                cx.event().y(),
                cx.event().target_norm_x(),
                cx.event().target_norm_y(),
            );
        })
        .on_pointer(InteractionEvent::PointerMove, move |cx| {
            if dragging.peek() {
                apply_pointer(
                    cx.event().x(),
                    cx.event().y(),
                    cx.event().target_norm_x(),
                    cx.event().target_norm_y(),
                );
            }
        })
        .on_pointer(InteractionEvent::PointerUp, move |_| dragging.set(false))
        .on_pointer(InteractionEvent::PointerCancel, move |_| dragging.set(false))
        .on_pointer(InteractionEvent::LostPointerCapture, move |_| dragging.set(false))
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let next = match cx.event().key() {
                "ArrowUp" | "ArrowRight" => Some((target_temp.peek() + 2.0).clamp(25.0, 60.0)),
                "ArrowDown" | "ArrowLeft" => Some((target_temp.peek() - 2.0).clamp(25.0, 60.0)),
                "Home" => Some(25.0),
                "End" => Some(60.0),
                _ => None,
            };
            if let Some(v) = next {
                cx.stop_propagation();
                target_temp.set(v);
            }
        })
        .style(move || {
            focus_ring_style(
                TypedStyle::new()
                    .position_relative()
                    .width_px(DIAL_BOX_W)
                    .height_px(DIAL_BOX_H)
                    .radius(12.0)
                    .overflow(Overflow::Hidden)
                    .touch_action(TouchAction::NONE)
                    .cursor(if dragging.get() { CursorKind::Grabbing } else { CursorKind::Grab }),
                palette().focus,
            )
        })
        .child(
            Node::new()
                .aria(AriaProps::new().hidden(true))
                .style(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(DIAL_LEFT)
                        .inset_top_px(DIAL_TOP)
                        .pointer_events(PointerEvents::None),
                )
                .child(arc_dial),
        );

    card_node("mc-studio-mug", 16.0, 14.0)
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::FlexStart),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::col().gap(3.0))
                        .child(Text("Studio mug").style(move || {
                            TypedStyle::new().font_size(13.5).font_weight(600).color(palette().ink)
                        }))
                        .child(
                            Node::new()
                                .style(TypedStyle::row().align_items(FlexAlign::Center).gap(4.0))
                                .child(stroked_icon(24.0, 12.0, 2.2, icons::BLUETOOTH, || {
                                    palette().accent
                                }))
                                .child(Text("Connected").style(move || {
                                    TypedStyle::new()
                                        .font_size(11.0)
                                        .color(palette().ink_secondary)
                                })),
                        )
                        .child(
                            Node::new().style(TypedStyle::new().margin_top(14.0)).child(
                                rolling_metric(
                                    move || format!("{}°C", target_temp.get().round() as i32),
                                    move || f64::from(target_temp.get().round()),
                                    || {
                                        TypedStyle::new()
                                            .font_size(27.0)
                                            .font_weight(500)
                                            .letter_spacing(-0.6)
                                            .color(palette().ink)
                                    },
                                    NumericDirection::Auto,
                                ),
                            ),
                        ),
                )
                .child(dial_zone),
        )
        .child(
            Node::new()
                .style(move || {
                    TypedStyle::row()
                        .width_pct(100.0)
                        .margin_top(8.0)
                        .padding_xy(10.0, 7.0)
                        .radius(10.0)
                        .bg(palette().inset)
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                })
                .child(
                    Node::new()
                        .style(TypedStyle::row().align_items(FlexAlign::Center).gap(6.0))
                        .child(stroked_icon(
                            24.0,
                            14.0,
                            1.8,
                            icons::BATTERY,
                            || palette().ink_secondary,
                        ))
                        .child(Text("Battery").style(move || {
                            TypedStyle::new()
                                .font_size(11.5)
                                .font_weight(500)
                                .color(palette().ink_secondary)
                        })),
                )
                .child(Text("47%").style(move || {
                    TypedStyle::new()
                        .font_size(11.5)
                        .font_weight(600)
                        .tabular_nums()
                        .color(palette().ink)
                })),
        )
        .into_any_view()
}

/// 9. Rolling Countdown Timer (`00 : 00 : 24`) with pause/resume & `R` reset.
#[must_use]
pub fn countdown_timer_row() -> AnyView {
    let seconds = LocalSignal::new(24u32);
    let running = LocalSignal::new(true);
    let accum = LocalSignal::new(0.0f32);

    let _loop = use_continuous_loop(
        move || running.get(),
        || {},
        move |dt| {
            let next_acc = accum.peek() + dt.min(0.1);
            if next_acc >= 1.0 {
                accum.set(next_acc.rem_euclid(1.0));
                let cur = seconds.peek();
                seconds.set(if cur == 0 { 59 } else { cur - 1 });
            } else {
                accum.set(next_acc);
            }
            true
        },
    );

    let toggle = move || {
        if is_reduced_motion() {
            let cur = seconds.peek();
            seconds.set(if cur == 0 { 24 } else { cur - 1 });
        } else {
            running.set(!running.peek());
        }
    };

    let tile = move |val_fn: fn(u32) -> u32| {
        Node::new()
            .style(move || {
                let p = palette();
                row_center(0.0)
                    .width_px(52.0)
                    .height_px(42.0)
                    .radius(13.0)
                    .bg(p.card)
                    .border(1.0, p.border)
                    .box_shadows([
                        BoxShadow::new(0.0, 1.0, 2.0, p.shadow_contact.into()),
                        BoxShadow::new(0.0, 5.0, 14.0, p.shadow_ambient.into()),
                    ])
            })
            .child(rolling_metric(
                move || format!("{:02}", val_fn(seconds.get())),
                move || f64::from(val_fn(seconds.get())),
                || TypedStyle::new().font_size(15.5).font_weight(500).color(palette().ink),
                NumericDirection::Down,
            ))
    };

    let colon = || {
        Text(":").style(move || {
            TypedStyle::new().font_size(14.0).font_weight(600).color(palette().ink_tertiary)
        })
    };

    Node::new()
        .test_id("mc-countdown")
        .aria(AriaProps::new().role(AriaRole::Button).label("Toggle countdown timer"))
        .with(focusable_mod())
        .haptic(PressHaptic::Selection)
        .on_press(move |_| toggle())
        .on_key(InteractionEvent::KeyDown, move |cx| match cx.event().key() {
            "Enter" | " " => {
                cx.stop_propagation();
                toggle();
            }
            "r" | "R" => {
                cx.stop_propagation();
                seconds.set(24);
                accum.set(0.0);
            }
            _ => {}
        })
        .style(move || {
            interactive_style(
                row_center(8.0)
                    .width_pct(100.0)
                    .padding_xy(4.0, 2.0)
                    .user_select(UserSelect::None),
                palette().focus,
            )
        })
        .child(tile(|s| s / 3600))
        .child(colon())
        .child(tile(|s| (s % 3600) / 60))
        .child(colon())
        .child(tile(|s| s % 60))
        .into_any_view()
}
