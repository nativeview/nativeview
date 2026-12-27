//! Column 2 bottom card: "After hours" live audio room morphing between compact avatar pill and
//! expanded 7-participant room with speaking equalizer badge and `Join room -> ✓ Connected`.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, Overflow, PointerEvents, TextAlign};
use nativeview_view::{AnyView, AriaProps, IntoAnyView, Node, Show, Text};

use super::palette::{
    BLUE, WHITE, card_node, interactive_style, is_reduced_motion, palette, pill_surface_style,
    row_center, use_continuous_loop, wire_button_activation,
};
use super::shared::icons;
use super::vector::{ROOM_AVATARS, stroked_icon};

fn speaker_badge(phase: LocalSignal<f32>) -> AnyView {
    let bar = move |offset: f32| {
        Node::new().style(move || {
            let t = phase.get() * 6.0 + offset;
            let h = if is_reduced_motion() {
                7.0
            } else {
                4.0 + ((t.sin() * 0.5 + 0.5) * 6.0)
            };
            TypedStyle::new().width_px(2.0).height_px(h).radius(999.0).bg(WHITE)
        })
    };

    Node::new()
        .aria(AriaProps::new().hidden(true))
        .style(
            row_center(1.5)
                .position_absolute()
                .inset_left_px(-3.0)
                .inset_top_px(-3.0)
                .width_px(17.0)
                .height_px(17.0)
                .radius(999.0)
                .bg(ColorRgba::rgb(0x11, 0x12, 0x15))
                .border(1.5, WHITE)
                .z_index(4)
                .pointer_events(PointerEvents::None),
        )
        .child(bar(0.0))
        .child(bar(1.8))
        .child(bar(3.6))
        .into_any_view()
}

/// 10. "After hours" Live Audio Room.
#[must_use]
pub fn audio_room_card() -> AnyView {
    let expanded = LocalSignal::new(false);
    let connected = LocalSignal::new(false);
    let speaker = LocalSignal::new(0usize);
    let phase = LocalSignal::new(0.0f32);
    let speaker_accum = LocalSignal::new(0.0f32);

    let _loop = use_continuous_loop(
        || true,
        move || {
            phase.set_if_changed(0.0);
        },
        move |dt| {
            phase.set((phase.peek() + dt) % 60.0);
            let acc = speaker_accum.peek() + dt;
            if acc >= 2.4 {
                speaker_accum.set(0.0);
                let limit = if expanded.peek() { ROOM_AVATARS.len() } else { 4 };
                speaker.set((speaker.peek() + 1) % limit);
            } else {
                speaker_accum.set(acc);
            }
            true
        },
    );

    let collapsed_pill = move || {
        let avatars: Vec<AnyView> = (0..4)
            .map(|idx| {
                Node::new()
                    .style(move || {
                        let p = palette();
                        let active = speaker.get() % 4 == idx;
                        TypedStyle::new()
                            .position_relative()
                            .margin_left(if idx == 0 { 0.0 } else { -8.0 })
                            .width_px(36.0)
                            .height_px(36.0)
                            .radius(999.0)
                            .border(2.0, if active { BLUE } else { p.card })
                            .z_index(if active { 3 } else { 1 })
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center)
                            .overflow(Overflow::Visible)
                    })
                    .child(ROOM_AVATARS[idx].render(32.0))
                    .child(Show::new(
                        move || speaker.get() % 4 == idx,
                        move || speaker_badge(phase),
                    ))
                    .into_any_view()
            })
            .collect();

        wire_button_activation(
            Node::new()
                .test_id("mc-audio-room-pill")
                .aria(AriaProps::new().role(AriaRole::Button).label("Expand After hours audio room")),
            move || expanded.set(true),
        )
        .style(move || {
                let p = palette();
                interactive_style(
                    pill_surface_style(&p)
                        .width_px(210.0)
                        .padding_xy(8.0, 6.0)
                        .justify_content(FlexJustify::SpaceBetween)
                        .overflow(Overflow::Visible),
                    p.focus,
                )
            })
            .child(
                Node::new()
                    .style(TypedStyle::row().align_items(FlexAlign::Center).overflow(Overflow::Visible))
                    .children(avatars),
            )
            .child(
                Node::new()
                    .style(row_center(3.0).padding_right(4.0))
                    .child(Text("+3").style(move || {
                        TypedStyle::new()
                            .font_size(12.0)
                            .font_weight(500)
                            .color(palette().ink_secondary)
                    }))
                    .child(stroked_icon(
                        24.0,
                        12.0,
                        2.0,
                        icons::CHEVRON_DOWN,
                        || palette().ink_secondary,
                    )),
            )
    };

    let expanded_room = move || {
        let render_person = move |idx: usize| -> AnyView {
            let av = ROOM_AVATARS[idx];
            wire_button_activation(
                Node::new()
                    .test_id(format!("mc-audio-person-{idx}"))
                    .aria(AriaProps::new().role(AriaRole::Button).label(av.name)),
                move || {
                    speaker.set(idx);
                    speaker_accum.set(0.0);
                },
            )
            .style(move || {
                    interactive_style(
                        TypedStyle::col()
                            .align_items(FlexAlign::Center)
                            .gap(4.0)
                            .width_px(50.0),
                        palette().focus,
                    )
                })
                .child(
                    Node::new()
                        .style(move || {
                            let active = speaker.get() == idx;
                            TypedStyle::new()
                                .position_relative()
                                .width_px(40.0)
                                .height_px(40.0)
                                .radius(999.0)
                                .border(2.0, if active { BLUE } else { ColorRgba::TRANSPARENT })
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::Center)
                                .bg(palette().card)
                                .overflow(Overflow::Visible)
                        })
                        .child(av.render(35.0))
                        .child(Show::new(
                            move || speaker.get() == idx,
                            move || speaker_badge(phase),
                        )),
                )
                .child(Text(av.name).style(move || {
                    TypedStyle::new()
                        .font_size(10.5)
                        .font_weight(if speaker.get() == idx { 600 } else { 400 })
                        .color(if speaker.get() == idx {
                            palette().ink
                        } else {
                            palette().ink_secondary
                        })
                }))
                .into_any_view()
        };

        let row1: Vec<AnyView> = (0..4).map(render_person).collect();
        let row2: Vec<AnyView> = (4..7).map(render_person).collect();

        card_node("mc-audio-room-expanded", 14.0, 12.0)
            .child(
                Node::new()
                    .style(
                        TypedStyle::row()
                            .width_pct(100.0)
                            .justify_content(FlexJustify::SpaceBetween)
                            .align_items(FlexAlign::Center)
                            .margin_bottom(10.0),
                    )
                    .child(Node::new().style(TypedStyle::new().width_px(22.0)))
                    .child(Text("After hours").style(move || {
                        TypedStyle::new()
                            .font_size(13.0)
                            .font_weight(600)
                            .color(palette().ink_secondary)
                    }))
                    .child(
                        wire_button_activation(
                            Node::new()
                                .test_id("mc-audio-room-close")
                                .aria(AriaProps::new().role(AriaRole::Button).label("Collapse audio room")),
                            move || expanded.set(false),
                        )
                        .style(move || {
                                interactive_style(
                                    row_center(0.0).width_px(22.0).height_px(22.0).radius(999.0),
                                    palette().focus,
                                )
                            })
                            .child(stroked_icon(
                                24.0,
                                13.0,
                                2.2,
                                icons::CLOSE,
                                || palette().ink_secondary,
                            )),
                    ),
            )
            .child(
                Node::new()
                    .style(TypedStyle::row().width_pct(100.0).justify_content(FlexJustify::SpaceBetween))
                    .children(row1),
            )
            .child(
                Node::new()
                    .style(
                        TypedStyle::row()
                            .width_pct(100.0)
                            .margin_top(8.0)
                            .justify_content(FlexJustify::Center)
                            .gap(14.0),
                    )
                    .children(row2),
            )
            .child(
                wire_button_activation(
                    Node::new()
                        .test_id("mc-audio-room-join")
                        .aria(AriaProps::new().role(AriaRole::Button).label(move || {
                            if connected.get() { "Leave audio room" } else { "Join audio room" }
                        })),
                    move || connected.set(!connected.peek()),
                )
                .style(move || {
                    let p = palette();
                    interactive_style(
                        row_center(6.0)
                            .width_pct(100.0)
                            .height_px(36.0)
                            .margin_top(12.0)
                            .radius(12.0)
                            .bg(p.pill_fill)
                            .on_active_with(|patch| patch.scale(0.97)),
                        p.focus,
                    )
                })
                    .child(Show::new(
                        move || connected.get(),
                        || stroked_icon(24.0, 14.0, 2.5, icons::CHECK, || palette().pill_ink),
                    ))
                    .child(Text(move || {
                        if connected.get() { "Connected" } else { "Join room" }
                    }).style(move || {
                        TypedStyle::new()
                            .font_size(12.5)
                            .font_weight(600)
                            .color(palette().pill_ink)
                    })),
            )
            .child(
                Text(move || {
                    if connected.get() {
                        "Connected · mic muted"
                    } else {
                        "Join with your mic muted"
                    }
                })
                .style(move || {
                    TypedStyle::new()
                        .width_pct(100.0)
                        .margin_top(6.0)
                        .font_size(10.0)
                        .color(palette().ink_tertiary)
                        .text_align(TextAlign::Center)
                }),
            )
    };

    Node::new()
        .test_id("mc-audio-room")
        .style(TypedStyle::col().width_pct(100.0).align_items(FlexAlign::Center))
        .child(Show::new(move || !expanded.get(), collapsed_pill))
        .child(Show::new(move || expanded.get(), expanded_room))
        .into_any_view()
}
