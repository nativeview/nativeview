//! Column 3 top cards: Week Date Picker Strip and Control Center panel (2×2 connectivity toggles
//! plus vertical Volume & Brightness sliders over `nativeview_primitives::widgets::slider::Root`).

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_primitives::Orientation;
use nativeview_primitives::widgets::slider::{Root as SliderRoot, use_slider};
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{
    AriaRole, AriaTriState, Overflow, PointerEvents, TouchAction, UserSelect, WhiteSpace,
};
use nativeview_view::{AnyView, AriaProps, IntoAnyView, Node, Show, Text};

use super::palette::{
    SNAP_SPRING, card_style, col_center, focus_ring_style, interactive_style, palette,
    pill_surface_style, row_center, use_spring_signal, wire_button_activation,
};
use super::shared::{SlidingTrackStyle, icons, sliding_pill_track};
use super::vector::{solid_icon, stroked_icon};

#[derive(Clone, Copy)]
struct MonthSlice {
    name: &'static str,
    days: [(&'static str, &'static str); 4],
}

const MONTHS: [MonthSlice; 3] = [
    MonthSlice { name: "June", days: [("THU", "05"), ("FRI", "06"), ("SAT", "07"), ("SUN", "08")] },
    MonthSlice { name: "July", days: [("THU", "10"), ("FRI", "11"), ("SAT", "12"), ("SUN", "13")] },
    MonthSlice { name: "Aug", days: [("THU", "14"), ("FRI", "15"), ("SAT", "16"), ("SUN", "17")] },
];

/// 11. Week Date Picker Strip (`June v | THU 05 FRI 06 SAT 07 SUN 08`).
#[must_use]
pub fn date_strip_card() -> AnyView {
    let month_idx = LocalSignal::new(0usize);
    let day_idx = LocalSignal::new(1usize);

    let month_btn = wire_button_activation(
        Node::new()
            .test_id("mc-date-month")
            .aria(AriaProps::new().role(AriaRole::Button).label("Cycle month")),
        move || month_idx.set((month_idx.peek() + 1) % MONTHS.len()),
    )
    .style(move || {
            interactive_style(row_center(4.0).padding_xy(6.0, 6.0).radius(10.0), palette().focus)
        })
        .child(Text(move || MONTHS[month_idx.get()].name).style(move || {
            TypedStyle::new()
                .font_size(13.5)
                .font_weight(500)
                .color(palette().ink)
                .white_space(WhiteSpace::NoWrap)
        }))
        .child(stroked_icon(
            24.0,
            12.0,
            2.2,
            icons::CHEVRON_DOWN,
            || palette().ink_secondary,
        ));

    let strip = sliding_pill_track(
        "mc-date-day",
        "Weekday date strip",
        4,
        day_idx,
        SlidingTrackStyle {
            slot_w: 36.0,
            slot_h: 54.0,
            gap: 4.0,
            pill_radius: 18.0,
            spring: SNAP_SPRING,
            elevated_pill: false,
        },
        move |idx| day_idx.set(idx),
        move |idx, selected| {
            Node::new()
                .style(col_center(2.0))
                .child(Text(move || MONTHS[month_idx.get()].days[idx].0).style(move || {
                    let p = palette();
                    TypedStyle::new()
                        .font_size(8.5)
                        .font_weight(600)
                        .letter_spacing(0.3)
                        .color(if selected {
                            ColorRgba::rgba(p.pill_ink.r, p.pill_ink.g, p.pill_ink.b, 0xB8)
                        } else {
                            p.ink_tertiary
                        })
                }))
                .child(Text(move || MONTHS[month_idx.get()].days[idx].1).style(move || {
                    let p = palette();
                    TypedStyle::new()
                        .font_size(14.5)
                        .font_weight(600)
                        .tabular_nums()
                        .color(if selected { p.pill_ink } else { p.ink })
                }))
                .into_any_view()
        },
    );

    Node::new()
        .test_id("mc-date-strip")
        .style(move || {
            let p = palette();
            pill_surface_style(&p)
                .radius(22.0)
                .padding_xy(12.0, 10.0)
                .justify_content(FlexJustify::SpaceBetween)
        })
        .child(month_btn)
        .child(strip)
        .into_any_view()
}

fn vertical_pill_slider(
    test_id: &'static str,
    label: &'static str,
    initial: f64,
    is_brightness: bool,
) -> AnyView {
    let val_sig = LocalSignal::new(initial as f32);
    let smooth_ratio = use_spring_signal((initial / 100.0) as f32, SNAP_SPRING, move || {
        (val_sig.get() / 100.0).clamp(0.0, 1.0)
    });

    let live_ratio = move || {
        let snap = use_slider();
        if snap.dragging {
            snap.ratio.clamp(0.0, 1.0)
        } else {
            smooth_ratio.get().clamp(0.0, 1.0)
        }
    };
    let icon_color = move || {
        let p = palette();
        if live_ratio() < 0.22 { p.ink } else { p.pill_ink }
    };
    let icon_layer: AnyView = if is_brightness {
        stroked_icon(24.0, 18.0, 2.0, icons::SUN, icon_color)
    } else {
        Node::new()
            .style(TypedStyle::new().position_relative().width_px(20.0).height_px(20.0))
            .child(
                Node::new()
                    .style(TypedStyle::new().position_absolute().inset_left_px(0.0).inset_top_px(0.0))
                    .child(solid_icon(24.0, 20.0, icons::SPEAKER_BODY, icon_color)),
            )
            .child(Show::new(
                move || val_sig.get() > 15.0,
                move || {
                    Node::new()
                        .style(TypedStyle::new().position_absolute().inset_left_px(0.0).inset_top_px(0.0))
                        .child(stroked_icon(24.0, 20.0, 2.1, icons::SPEAKER_WAVE_1, icon_color))
                },
            ))
            .child(Show::new(
                move || val_sig.get() > 55.0,
                move || {
                    Node::new()
                        .style(TypedStyle::new().position_absolute().inset_left_px(0.0).inset_top_px(0.0))
                        .child(stroked_icon(24.0, 20.0, 2.1, icons::SPEAKER_WAVE_2, icon_color))
                },
            ))
            .into_any_view()
    };

    let fill_visual = Node::new()
        .style(
            TypedStyle::new()
                .position_relative()
                .width_px(44.0)
                .height_px(106.0)
                .radius(22.0)
                .overflow(Overflow::Hidden)
                .user_select(UserSelect::None)
                .pointer_events(PointerEvents::None),
        )
        .child(Node::new().style(move || {
            TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .bg(palette().inset)
        }))
        .child(Node::new().style(move || {
            let fill_h = (live_ratio() * 106.0).clamp(0.0, 106.0);
            TypedStyle::new()
                .position_absolute()
                .inset_left_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .height_px(fill_h)
                .bg(palette().pill_fill)
        }))
        .child(
            Node::new()
                .style(move || {
                    let rot = if is_brightness { live_ratio() * 90.0 } else { 0.0 };
                    row_center(0.0)
                        .position_absolute()
                        .inset_left_px(0.0)
                        .inset_right_px(0.0)
                        .inset_bottom_px(14.0)
                        .height_px(20.0)
                        .rotate(rot)
                })
                .child(icon_layer),
        )
        .into_any_view();

    SliderRoot::builder()
        .orientation(Orientation::Vertical)
        .default_value(initial)
        .min(0.0)
        .max(100.0)
        .step(2.0)
        .page_steps(10)
        .detent_count(Some(20))
        .fallback_length(106.0)
        .test_id(test_id)
        .accessibility_label(label)
        .value_text(move || Some(Cow::Owned(format!("{} percent", val_sig.get().round() as i32))))
        .on_value_change(Callback::new(move |next: f64| {
            val_sig.set(next.clamp(0.0, 100.0) as f32);
        }))
        .nv_style(move || {
            Some(focus_ring_style(
                TypedStyle::new()
                    .width_px(44.0)
                    .height_px(106.0)
                    .radius(22.0)
                    .overflow(Overflow::Hidden)
                    .touch_action(TouchAction::NONE)
                    .cursor(CursorKind::RowResize),
                palette().focus,
            ))
        })
        .children(fill_visual)
        .build()
        .into_any_view()
}

/// 12. Control Center Panel (2×2 circular toggles + Volume & Brightness vertical scrub pills).
#[must_use]
pub fn control_center_card() -> AnyView {
    let wifi = LocalSignal::new(true);
    let bt = LocalSignal::new(true);
    let airplane = LocalSignal::new(false);
    let dnd = LocalSignal::new(false);

    let circle_toggle = |test_id: &'static str,
                         label: &'static str,
                         sig: LocalSignal<bool>,
                         icon_view: Box<dyn Fn() -> AnyView>| {
        let on_toggle = move || {
            let next = !sig.peek();
            sig.set(next);
            if test_id == "mc-cc-airplane" && next {
                wifi.set(false);
            } else if test_id == "mc-cc-wifi" && next {
                airplane.set(false);
            }
        };
        wire_button_activation(
            Node::new().test_id(test_id).aria(
                AriaProps::new()
                    .role(AriaRole::Button)
                    .label(label)
                    .pressed(move || {
                        Some(if sig.get() { AriaTriState::True } else { AriaTriState::False })
                    }),
            ),
            on_toggle,
        )
        .style(move || {
                let p = palette();
                interactive_style(
                    row_center(0.0)
                        .width_px(46.0)
                        .height_px(46.0)
                        .radius(999.0)
                        .bg(if sig.get() { p.pill_fill } else { p.inset })
                        .on_active_with(|patch| patch.scale(0.90)),
                    p.focus,
                )
            })
            .child(icon_view())
    };

    let toggles = Node::new()
        .style(TypedStyle::col().gap(10.0))
        .child(
            Node::new()
                .style(TypedStyle::row().gap(10.0))
                .child(circle_toggle(
                    "mc-cc-wifi",
                    "Toggle Wi-Fi",
                    wifi,
                    Box::new(move || {
                        stroked_icon(24.0, 20.0, 2.3, icons::WIFI, move || {
                            let p = palette();
                            if wifi.get() { p.pill_ink } else { p.ink }
                        })
                    }),
                ))
                .child(circle_toggle(
                    "mc-cc-bt",
                    "Toggle Bluetooth",
                    bt,
                    Box::new(move || {
                        stroked_icon(24.0, 20.0, 2.2, icons::BLUETOOTH, move || {
                            let p = palette();
                            if bt.get() { p.pill_ink } else { p.ink }
                        })
                    }),
                )),
        )
        .child(
            Node::new()
                .style(TypedStyle::row().gap(10.0))
                .child(circle_toggle(
                    "mc-cc-airplane",
                    "Toggle Airplane mode",
                    airplane,
                    Box::new(move || {
                        solid_icon(24.0, 20.0, icons::AIRPLANE, move || {
                            let p = palette();
                            if airplane.get() { p.pill_ink } else { p.ink }
                        })
                    }),
                ))
                .child(circle_toggle(
                    "mc-cc-dnd",
                    "Toggle Do Not Disturb",
                    dnd,
                    Box::new(move || {
                        solid_icon(24.0, 19.0, icons::MOON, move || {
                            let p = palette();
                            if dnd.get() { p.pill_ink } else { p.ink }
                        })
                    }),
                )),
        );

    let sliders = Node::new()
        .style(TypedStyle::row().gap(10.0).align_items(FlexAlign::Center))
        .child(vertical_pill_slider("mc-cc-volume", "Volume", 46.0, false))
        .child(vertical_pill_slider("mc-cc-brightness", "Brightness", 70.0, true));

    Node::new()
        .test_id("mc-control-center")
        .style(move || {
            let p = palette();
            card_style(&p, 24.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .padding(14.0)
                .gap(10.0)
        })
        .child(toggles)
        .child(sliders)
        .into_any_view()
}
