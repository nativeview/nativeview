//! Column 2 top cards: Revenue Dot-Matrix Chart and Voice Note Waveform Player.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_motion::content::NumericDirection;
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::{LayoutDirection, StylePatchExt};
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{AriaRole, TouchAction, WhiteSpace};
use nativeview_view::{AnyView, AriaProps, IntoAnyView, Match, Node, Text, use_node_rect, use_node_ref};

use super::palette::{
    BLUE, SILKY_SPRING, card_node, card_style, focus_ring_style, focusable_mod, interactive_style,
    is_reduced_motion, lerp_color, palette, row_center, use_scaled_loop, use_spring_signal,
    wire_button_activation,
};
use super::shared::{icons, rolling_metric};
use super::vector::{solid_icon, stroked_icon};

const MONTHLY_DOTS: [u8; 22] = [
    1, 2, 3, 5, 3, 2, 1, 1, 2, 4, 2,
    2, 3, 5, 8, 6, 4, 3, 2, 1, 3, 5,
];

const WEEKLY_DOTS: [u8; 22] = [
    5, 6, 4, 3, 2, 1, 1, 2, 4, 6, 5,
    6, 4, 3, 2, 1, 2, 3, 5, 7, 8, 6,
];

/// 6. Revenue Dot-Matrix Chart card (`Monthly <-> Weekly`).
#[must_use]
pub fn revenue_dots_card() -> AnyView {
    let weekly = LocalSignal::new(false);
    let hovered_col = LocalSignal::new(Option::<usize>::None);
    let mix = use_spring_signal(0.0, SILKY_SPRING, move || if weekly.get() { 1.0 } else { 0.0 });
    let toggle = move || weekly.set(!weekly.peek());

    let columns: Vec<AnyView> = (0..MONTHLY_DOTS.len())
        .map(|col| {
            let is_current = col >= 11;
            let col_hovered = Memo::new(move || hovered_col.get() == Some(col));
            let dots: Vec<AnyView> = (0..8u8)
                .rev()
                .map(|row_from_bottom| {
                    Node::new()
                        .style(move || {
                            let p = palette();
                            let m = mix.get().clamp(0.0, 1.0);
                            let phase = ((m * 1.35) - (col as f32 / 22.0) * 0.35).clamp(0.0, 1.0);
                            let h0 = f32::from(MONTHLY_DOTS[col]);
                            let h1 = f32::from(WEEKLY_DOTS[col]);
                            let height = h0 + (h1 - h0) * phase;
                            let threshold = f32::from(row_from_bottom) + 0.45;
                            let vis = (height - threshold).clamp(0.0, 1.0);
                            let hovered = col_hovered.get();
                            let active_color = if is_current {
                                lerp_color(p.ink, p.accent, m)
                            } else {
                                lerp_color(p.muted_fill, p.ink_tertiary, 0.45)
                            };
                            let scale = if hovered && vis > 0.2 { 1.32 } else { 0.35 + 0.65 * vis };
                            TypedStyle::new()
                                .width_px(4.0)
                                .height_px(4.0)
                                .radius(999.0)
                                .bg(active_color)
                                .opacity(vis)
                                .scale(scale)
                        })
                        .into_any_view()
                })
                .collect();

            Node::new()
                .on_pointer(InteractionEvent::PointerEnter, move |_| hovered_col.set(Some(col)))
                .on_pointer(InteractionEvent::PointerLeave, move |_| {
                    if hovered_col.peek() == Some(col) {
                        hovered_col.set(None);
                    }
                })
                .style(
                    TypedStyle::col()
                        .gap(3.0)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::FlexEnd)
                        .flex_grow(1.0),
                )
                .children(dots)
                .into_any_view()
        })
        .collect();

    card_node("mc-revenue-dots", 16.0, 14.0)
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween),
                )
                .child(Text("Revenue").style(move || {
                    TypedStyle::new().font_size(13.0).font_weight(500).color(palette().ink_secondary)
                }))
                .child(
                    wire_button_activation(
                        Node::new()
                            .test_id("mc-revenue-toggle")
                            .aria(AriaProps::new().role(AriaRole::Button).label("Switch revenue period")),
                        toggle,
                    )
                    .style(move || {
                            interactive_style(
                                row_center(4.0).padding_xy(6.0, 3.0).radius(8.0),
                                palette().focus,
                            )
                        })
                        .child(Text(move || if weekly.get() { "Weekly" } else { "Monthly" }).style(
                            move || {
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .font_weight(500)
                                    .color(palette().ink)
                                    .white_space(WhiteSpace::NoWrap)
                            },
                        ))
                        .child(
                            Node::new()
                                .style(move || TypedStyle::new().rotate(mix.get() * 180.0))
                                .child(stroked_icon(
                                    24.0,
                                    12.0,
                                    2.2,
                                    icons::CHEVRON_DOWN,
                                    || palette().ink_secondary,
                                )),
                        ),
                ),
        )
        .child(
            Node::new().style(TypedStyle::new().margin_top(2.0).margin_bottom(12.0)).child(
                rolling_metric(
                    move || if weekly.get() { "+42%".to_owned() } else { "+24%".to_owned() },
                    move || if weekly.get() { 42.0 } else { 24.0 },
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
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .height_px(56.0)
                        .align_items(FlexAlign::FlexEnd)
                        .gap(3.0),
                )
                .children(columns),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .margin_top(10.0)
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::row().gap(5.0).align_items(FlexAlign::Center))
                        .child(Text(move || if weekly.get() { "Mon" } else { "May" }).style(
                            move || TypedStyle::new().font_size(11.5).color(palette().ink_tertiary),
                        ))
                        .child(Text(move || if weekly.get() { "$560" } else { "$3,250" }).style(
                            move || {
                                TypedStyle::new()
                                    .font_size(11.5)
                                    .font_weight(500)
                                    .tabular_nums()
                                    .color(palette().ink_secondary)
                            },
                        )),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::row().gap(5.0).align_items(FlexAlign::Center))
                        .child(Text(move || if weekly.get() { "Tue" } else { "Jun" }).style(
                            move || TypedStyle::new().font_size(11.5).font_weight(500).color(palette().ink),
                        ))
                        .child(Text(move || if weekly.get() { "$795" } else { "$4,030" }).style(
                            move || {
                                TypedStyle::new()
                                    .font_size(11.5)
                                    .font_weight(600)
                                    .tabular_nums()
                                    .color(palette().ink)
                            },
                        )),
                ),
        )
        .into_any_view()
}

const WAVEFORM_AMP: [f32; 28] = [
    0.26, 0.55, 0.35, 0.88, 0.62, 0.40, 0.96, 0.72, 0.30, 0.68, 0.92, 0.48, 0.28, 0.80, 0.56,
    0.42, 0.95, 0.66, 0.38, 0.74, 0.52, 0.86, 0.44, 0.30, 0.68, 0.54, 0.36, 0.24,
];

/// 7. Voice Note Waveform Player card with Play/Pause morph and direct waveform scrubbing.
#[must_use]
pub fn voice_note_card() -> AnyView {
    let playing = LocalSignal::new(false);
    let progress = LocalSignal::new(0.0f32);
    let wave_ref = use_node_ref();
    let wave_rect = use_node_rect(wave_ref);
    let scrubbing = LocalSignal::new(false);

    let loop_handle = use_scaled_loop(move |dt| {
        if !playing.peek() {
            return false;
        }
        if is_reduced_motion() {
            progress.set(1.0);
            playing.set(false);
            return false;
        }
        if scrubbing.peek() {
            return true;
        }
        let next = progress.peek() + dt / 6.0;
        if next >= 1.0 {
            progress.set(1.0);
            playing.set(false);
            false
        } else {
            progress.set(next);
            true
        }
    });

    let loop_btn = loop_handle.clone();
    let toggle_play = move || {
        if is_reduced_motion() {
            progress.set(if progress.peek() >= 0.99 { 0.0 } else { 1.0 });
            playing.set(false);
            return;
        }
        if playing.peek() {
            playing.set(false);
            loop_btn.stop();
        } else {
            if progress.peek() >= 0.99 {
                progress.set(0.0);
            }
            playing.set(true);
            loop_btn.start();
        }
    };

    let seek_at = move |client_x: f32, norm_x: Option<f32>| {
        let ratio = if let Some(r) = wave_rect.peek().filter(|r| r.width > 1.0) {
            ((client_x - r.x) / r.width).clamp(0.0, 1.0)
        } else {
            norm_x.unwrap_or(0.0).clamp(0.0, 1.0)
        };
        progress.set(ratio);
    };

    let bars: Vec<AnyView> = WAVEFORM_AMP
        .iter()
        .copied()
        .enumerate()
        .map(|(i, amp)| {
            Node::new()
                .style(move || {
                    let p = palette();
                    let prog = progress.get();
                    let frac = (i as f32 + 0.5) / (WAVEFORM_AMP.len() as f32);
                    let played = prog > 0.001 && frac <= prog;
                    let pulse = if playing.get() && !is_reduced_motion() && (frac - prog).abs() < 0.08 {
                        1.18
                    } else {
                        1.0
                    };
                    let h = (amp * 22.0 * pulse).clamp(4.0, 25.0);
                    TypedStyle::new()
                        .width_px(2.5)
                        .height_px(h)
                        .radius(999.0)
                        .bg(if played { BLUE } else { p.muted_fill })
                })
                .into_any_view()
        })
        .collect();

    let play_btn = wire_button_activation(
        Node::new()
            .test_id("mc-voice-play")
            .aria(AriaProps::new().role(AriaRole::Button).label(move || {
                if playing.get() { "Pause voice note" } else { "Play voice note" }
            })),
        toggle_play,
    )
    .style(move || {
            let p = palette();
            interactive_style(
                row_center(0.0)
                    .width_px(38.0)
                    .height_px(38.0)
                    .radius(999.0)
                    .bg(p.pill_fill)
                    .flex_shrink(0.0)
                    .on_active_with(|patch| patch.scale(0.92)),
                p.focus,
            )
        })
        .child(Match::new(
            move || playing.get(),
            |is_playing: &bool| {
                if *is_playing {
                    solid_icon(24.0, 17.0, icons::PAUSE, || palette().pill_ink)
                } else {
                    solid_icon(24.0, 17.0, icons::PLAY, || palette().pill_ink)
                }
            },
        ));

    Node::new()
        .test_id("mc-voice-note")
        .style(move || {
            let p = palette();
            card_style(&p, 22.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .padding_xy(14.0, 12.0)
                .gap(12.0)
        })
        .child(play_btn)
        .child(
            Node::new()
                .style(TypedStyle::col().flex_grow(1.0).min_width_px(0.0).gap(5.0))
                .child(
                    Node::new()
                        .style(
                            TypedStyle::row()
                                .width_pct(100.0)
                                .justify_content(FlexJustify::SpaceBetween)
                                .align_items(FlexAlign::Center),
                        )
                        .child(Text("Voice note").style(move || {
                            TypedStyle::new().font_size(12.5).font_weight(500).color(palette().ink)
                        }))
                        .child(
                            Text(move || {
                                let rem = ((1.0 - progress.get()) * 6.0).ceil().clamp(0.0, 6.0) as u32;
                                format!("0:{rem:02}")
                            })
                            .style(move || {
                                TypedStyle::new()
                                    .font_size(11.0)
                                    .tabular_nums()
                                    .color(palette().ink_tertiary)
                            }),
                        ),
                )
                .child(
                    Node::new()
                        .node_ref(wave_ref)
                        .test_id("mc-voice-wave")
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Slider)
                                .label("Voice note playback position")
                                .value_min(0.0)
                                .value_max(100.0)
                                .value_now(move || Some((progress.get() * 100.0).round()))
                                .value_text(move || {
                                    let sec = (progress.get() * 6.0).round() as u32;
                                    Cow::Owned(format!("0:{sec:02} of 0:06"))
                                }),
                        )
                        .with(focusable_mod())
                        .on_pointer(InteractionEvent::PointerDown, move |cx| {
                            cx.stop_propagation();
                            scrubbing.set(true);
                            let _ = cx.set_pointer_capture(cx.current_target());
                            seek_at(cx.event().x(), cx.event().target_norm_x());
                        })
                        .on_pointer(InteractionEvent::PointerMove, move |cx| {
                            if scrubbing.peek() {
                                seek_at(cx.event().x(), cx.event().target_norm_x());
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
                                progress.set((progress.peek() + 1.0 / 6.0).min(1.0));
                            }
                            "ArrowLeft" => {
                                cx.stop_propagation();
                                progress.set((progress.peek() - 1.0 / 6.0).max(0.0));
                            }
                            "Home" => {
                                cx.stop_propagation();
                                progress.set(0.0);
                            }
                            "End" => {
                                cx.stop_propagation();
                                progress.set(1.0);
                            }
                            _ => {}
                        })
                        .style(move || {
                            focus_ring_style(
                                TypedStyle::row()
                                    .direction(LayoutDirection::Ltr)
                                    .width_pct(100.0)
                                    .height_px(26.0)
                                    .radius(6.0)
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .cursor(CursorKind::ColResize)
                                    .touch_action(TouchAction::NONE),
                                palette().focus,
                            )
                        })
                        .children(bars),
                ),
        )
        .into_any_view()
}
