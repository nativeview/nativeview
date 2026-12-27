//! Column 3 lower cards: Live Heart Rate ECG Monitor, File Upload Progress, and Fanned Photo Stack.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_haptics::{NodeHapticExt, PressHaptic};
use nativeview_motion::content::NumericDirection;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaRole, BoxShadow, Overflow, PointerEvents, TouchAction, UserSelect,
};
use nativeview_view::{AnyView, AriaProps, IntoAnyView, Match, Node, Text};

use super::palette::{
    BLUE, BLUE_SOFT, BOUNCY_SPRING, SILKY_SPRING, WHITE, card_node, card_style, focusable_mod,
    interactive_style, is_reduced_motion, lerp_color, palette, row_center, use_continuous_loop,
    use_scaled_loop, use_spring_signal, wire_button_activation,
};
use super::shared::{icons, rolling_metric};
use super::vector::{
    PhotoScene, circle_path, filled_svg_reactive, polyline_path, solid_icon, stroked_icon,
    stroked_svg_reactive,
};

/// Evaluates a clinical PQRST electrocardiogram amplitude in `[-1.0, 1.0]` for phase `u ∈ [0, 1)`.
pub(crate) fn ecg_sample(u: f32) -> f32 {
    let u = u.rem_euclid(1.0);
    let gauss = |center: f32, width: f32, amp: f32| -> f32 {
        let d = (u - center) / width;
        amp * (-0.5 * d * d).exp()
    };
    gauss(0.18, 0.032, 0.14)
        + gauss(0.32, 0.012, -0.18)
        + gauss(0.36, 0.014, 1.00)
        + gauss(0.405, 0.014, -0.34)
        + gauss(0.58, 0.052, 0.24)
}

/// 13. Live Heart Rate ECG Monitor card.
#[must_use]
pub fn heart_rate_card() -> AnyView {
    let phase = LocalSignal::new(0.0f32);
    let elevated_timer = LocalSignal::new(0.0f32);
    let active_spike = LocalSignal::new(false);

    let _loop = use_continuous_loop(
        || true,
        move || {
            phase.set_if_changed(0.0);
        },
        move |dt| {
            let rate = if elevated_timer.peek() > 0.0 { 1.35 } else { 0.92 };
            phase.set((phase.peek() + dt * rate) % 10.0);
            let rem = elevated_timer.peek();
            if rem > 0.0 {
                let next_rem = (rem - dt).max(0.0);
                elevated_timer.set(next_rem);
                if next_rem <= 0.0 {
                    active_spike.set(false);
                }
            }
            true
        },
    );

    let trigger_spike = move || {
        if is_reduced_motion() {
            active_spike.set(!active_spike.peek());
            return;
        }
        active_spike.set(true);
        elevated_timer.set(3.2);
    };

    let bpm_now = move || -> u32 {
        let base = if active_spike.get() { 80 } else { 70 };
        let jitter = ((phase.get() * 1.4).sin() * 1.5).round() as i32;
        (base + jitter).clamp(66, 86) as u32
    };

    let ecg_trace = stroked_svg_reactive(
        130.0,
        44.0,
        130.0,
        44.0,
        1.7,
        move || {
            let ph = phase.get();
            let mut pts = Vec::with_capacity(56);
            for i in 0..56 {
                let frac = i as f32 / 55.0;
                let x = 2.0 + frac * 120.0;
                let sample = ecg_sample(frac * 2.05 - ph * 0.55);
                let y = 25.0 - sample * 19.0;
                pts.push((x, y));
            }
            vec![polyline_path(&pts)]
        },
        move || if active_spike.get() { BLUE } else { palette().ink },
    );

    let tip_dot = filled_svg_reactive(130.0, 44.0, 130.0, 44.0, move || {
        let ph = phase.get();
        let sample = ecg_sample(2.05 - ph * 0.55);
        let y = 25.0 - sample * 19.0;
        vec![
            (circle_path(122.0, y, 5.2), BLUE_SOFT),
            (circle_path(122.0, y, 2.7), BLUE),
        ]
    });

    wire_button_activation(
        Node::new()
            .test_id("mc-heart-rate")
            .aria(AriaProps::new().role(AriaRole::Button).label("Trigger elevated heart rate pulse")),
        trigger_spike,
    )
    .style(move || {
            let p = palette();
            interactive_style(
                card_style(&p, 22.0)
                    .padding_xy(16.0, 14.0)
                    .gap(10.0)
                    .overflow(Overflow::Hidden),
                p.focus,
            )
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::row().align_items(FlexAlign::Center).gap(7.0))
                        .child(
                            Node::new()
                                .style(move || {
                                    let beat = if is_reduced_motion() {
                                        1.0
                                    } else {
                                        1.0 + (ecg_sample(2.05 - phase.get() * 0.55).max(0.0) * 0.22)
                                    };
                                    TypedStyle::new().scale(beat)
                                })
                                .child(Match::new(
                                    move || active_spike.get(),
                                    |spiking: &bool| {
                                        if *spiking {
                                            solid_icon(24.0, 16.0, icons::HEART_FILLED, || {
                                                palette().accent
                                            })
                                        } else {
                                            stroked_icon(
                                                24.0,
                                                16.0,
                                                1.9,
                                                icons::HEART_OUTLINE,
                                                || palette().ink_secondary,
                                            )
                                        }
                                    },
                                )),
                        )
                        .child(Text("Heart rate").style(move || {
                            TypedStyle::new().font_size(12.5).font_weight(500).color(palette().ink)
                        })),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::row().align_items(FlexAlign::Center).gap(5.0))
                        .child(Node::new().style(move || {
                            let pulse = if is_reduced_motion() {
                                1.0
                            } else {
                                0.55 + 0.45 * (phase.get() * 3.0).sin().abs()
                            };
                            TypedStyle::new()
                                .width_px(6.0)
                                .height_px(6.0)
                                .radius(999.0)
                                .bg(BLUE)
                                .opacity(pulse)
                        }))
                        .child(Text("Live").style(move || {
                            TypedStyle::new()
                                .font_size(11.0)
                                .font_weight(500)
                                .color(palette().ink_secondary)
                        })),
                ),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::row().align_items(FlexAlign::FlexEnd).gap(4.0))
                        .child(rolling_metric(
                            move || format!("{}", bpm_now()),
                            move || f64::from(bpm_now()),
                            || {
                                TypedStyle::new()
                                    .font_size(25.0)
                                    .font_weight(500)
                                    .letter_spacing(-0.5)
                                    .color(palette().ink)
                            },
                            NumericDirection::Auto,
                        ))
                        .child(Text("bpm").style(move || {
                            TypedStyle::new()
                                .font_size(11.5)
                                .margin_bottom(3.0)
                                .color(palette().ink_secondary)
                        })),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .position_relative()
                                .width_px(130.0)
                                .height_px(44.0)
                                .flex_shrink(0.0),
                        )
                        .child(ecg_trace)
                        .child(
                            Node::new()
                                .style(TypedStyle::new().position_absolute().inset_left_px(0.0).inset_top_px(0.0))
                                .child(tip_dot),
                        ),
                ),
        )
        .into_any_view()
}

/// 14. File Upload Progress card (`64% -> 100%`, blue completion bar, `❚❚ -> ✓` morph).
#[must_use]
pub fn file_upload_card() -> AnyView {
    let progress = LocalSignal::new(0.64f32);
    let running = LocalSignal::new(false);
    let done_mix = use_spring_signal(0.0, SILKY_SPRING, move || {
        if progress.get() >= 0.999 { 1.0 } else { 0.0 }
    });

    let loop_handle = use_scaled_loop(move |dt| {
        if !running.peek() {
            return false;
        }
        if is_reduced_motion() {
            progress.set(1.0);
            running.set(false);
            return false;
        }
        let next = (progress.peek() + dt * 0.24).min(1.0);
        progress.set(next);
        if next >= 1.0 {
            running.set(false);
            false
        } else {
            true
        }
    });

    let loop_btn = loop_handle.clone();
    let toggle_action = move || {
        if is_reduced_motion() {
            progress.set(if progress.peek() >= 0.999 { 0.64 } else { 1.0 });
            running.set(false);
            return;
        }
        if progress.peek() >= 0.999 {
            progress.set(0.16);
            running.set(true);
            loop_btn.start();
        } else if running.peek() {
            running.set(false);
            loop_btn.stop();
        } else {
            running.set(true);
            loop_btn.start();
        }
    };

    let pct_val = move || (progress.get() * 100.0).round().clamp(0.0, 100.0) as u32;
    let files_done = move || ((progress.get() * 25.0).round() as u32).clamp(0, 25);

    card_node("mc-file-upload", 16.0, 14.0)
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::row().align_items(FlexAlign::Center).gap(7.0))
                        .child(stroked_icon(24.0, 16.0, 2.0, icons::UPLOAD, || palette().ink))
                        .child(Text("Uploading files").style(move || {
                            TypedStyle::new().font_size(13.0).font_weight(500).color(palette().ink)
                        })),
                )
                .child(Text(move || format!("{}%", pct_val())).style(move || {
                    TypedStyle::new()
                        .font_size(12.5)
                        .font_weight(500)
                        .tabular_nums()
                        .color(palette().ink_secondary)
                })),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .margin_top(12.0)
                        .align_items(FlexAlign::Center)
                        .gap(10.0),
                )
                .child(
                    Node::new()
                        .style(move || {
                            TypedStyle::new()
                                .flex_grow(1.0)
                                .height_px(7.0)
                                .radius(999.0)
                                .bg(palette().inset)
                                .overflow(Overflow::Hidden)
                        })
                        .child(Node::new().style(move || {
                            let p = palette();
                            let pct = (progress.get() * 100.0).clamp(0.0, 100.0);
                            let col = lerp_color(p.pill_fill, BLUE, done_mix.get());
                            TypedStyle::new()
                                .width_pct(pct)
                                .height_pct(100.0)
                                .radius(999.0)
                                .bg(col)
                        })),
                )
                .child(
                    Node::new()
                        .test_id("mc-upload-btn")
                        .aria(AriaProps::new().role(AriaRole::Button).label(move || {
                            if progress.get() >= 0.999 {
                                "Restart file upload"
                            } else if running.get() {
                                "Pause file upload"
                            } else {
                                "Resume file upload"
                            }
                        }))
                        .with(focusable_mod())
                        .haptic(PressHaptic::Selection)
                        .on_press({
                            let toggle_press = toggle_action.clone();
                            move |_| toggle_press()
                        })
                        .on_key(InteractionEvent::KeyDown, move |cx| {
                            if matches!(cx.event().key(), "Enter" | " ") {
                                cx.stop_propagation();
                                toggle_action();
                            }
                        })
                        .style(move || {
                            let p = palette();
                            let done = progress.get() >= 0.999;
                            interactive_style(
                                row_center(0.0)
                                    .width_px(32.0)
                                    .height_px(32.0)
                                    .radius(10.0)
                                    .bg(if done {
                                        if p.dark {
                                            ColorRgba::rgba(0x60, 0x92, 0xFF, 0x2E)
                                        } else {
                                            ColorRgba::rgba(0x1D, 0x5B, 0xFF, 0x16)
                                        }
                                    } else {
                                        p.inset
                                    })
                                    .flex_shrink(0.0),
                                p.focus,
                            )
                        })
                        .child(Match::new(
                            move || {
                                if progress.get() >= 0.999 {
                                    2u8
                                } else if running.get() {
                                    1u8
                                } else {
                                    0u8
                                }
                            },
                            |state: &u8| match *state {
                                2 => stroked_icon(24.0, 15.0, 2.6, icons::CHECK, || palette().accent),
                                1 => solid_icon(24.0, 14.0, icons::PAUSE, || palette().ink),
                                _ => solid_icon(24.0, 14.0, icons::PLAY, || palette().ink),
                            },
                        )),
                ),
        )
        .child(
            Text(move || format!("{} of 25 files", files_done())).style(move || {
                TypedStyle::new()
                    .margin_top(6.0)
                    .font_size(11.0)
                    .tabular_nums()
                    .color(palette().ink_tertiary)
            }),
        )
        .into_any_view()
}

/// 15. Fanned Photo Stack Carousel (click or drag/flick to cycle cards with spring rotation).
#[must_use]
pub fn fanned_photos_card() -> AnyView {
    const DECK: [PhotoScene; 4] = [
        PhotoScene::PinkTulips,
        PhotoScene::BasketballHoop,
        PhotoScene::AlpineLake,
        PhotoScene::CherryBlossoms,
    ];

    let front = LocalSignal::new(0usize);
    let drag_dx = LocalSignal::new(0.0f32);
    let drag_start_x = LocalSignal::new(Option::<f32>::None);
    let dragged_card = LocalSignal::new(Option::<usize>::None);
    let smooth_drag_dx = use_spring_signal(0.0, BOUNCY_SPRING, move || drag_dx.get());

    let step_deck = move |delta: isize| {
        let len = DECK.len() as isize;
        front.set((front.peek() as isize + delta).rem_euclid(len) as usize);
    };

    let cards: Vec<AnyView> = DECK
        .iter()
        .copied()
        .enumerate()
        .map(|(card_idx, scene)| {
            let target_slot = move || -> usize {
                (card_idx + DECK.len() - front.get()) % DECK.len()
            };
            let tx = use_spring_signal(0.0, BOUNCY_SPRING, move || match target_slot() {
                0 => 26.0,
                1 => 0.0,
                2 => -26.0,
                _ => -10.0,
            });
            let ty = use_spring_signal(0.0, BOUNCY_SPRING, move || match target_slot() {
                0 => 2.0,
                1 => -2.0,
                2 => 4.0,
                _ => 6.0,
            });
            let rot = use_spring_signal(0.0, BOUNCY_SPRING, move || match target_slot() {
                0 => 7.0,
                1 => -1.5,
                2 => -10.0,
                _ => -5.0,
            });
            let sc = use_spring_signal(1.0, BOUNCY_SPRING, move || match target_slot() {
                0 => 1.0,
                1 => 0.94,
                2 => 0.89,
                _ => 0.82,
            });

            Node::new()
                .test_id(format!("mc-fanned-card-{card_idx}"))
                .style(move || {
                    let p = palette();
                    let slot = target_slot();
                    let active_dx = if drag_start_x.get().is_some() {
                        drag_dx.get()
                    } else {
                        smooth_drag_dx.get()
                    };
                    let is_dragged = dragged_card.get() == Some(card_idx);
                    let extra_x = if is_dragged { active_dx } else { 0.0 };
                    let extra_r = if is_dragged { active_dx * 0.14 } else { 0.0 };
                    let z = match slot {
                        0 => 4,
                        1 => 3,
                        2 => 2,
                        _ => 1,
                    };
                    let opacity = if slot == 3 { 0.0 } else { 1.0 };
                    let frame_border = if p.dark { ColorRgba::rgb(0x28, 0x30, 0x40) } else { WHITE };
                    TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(38.0)
                        .inset_top_px(12.0)
                        .width_px(84.0)
                        .height_px(84.0)
                        .radius(15.0)
                        .border(3.0, frame_border)
                        .box_shadows([BoxShadow::new(0.0, 6.0, 16.0, p.shadow_ambient.into())])
                        .overflow(Overflow::Hidden)
                        .translate(tx.get() + extra_x, ty.get())
                        .rotate(rot.get() + extra_r)
                        .scale(sc.get())
                        .opacity(opacity)
                        .z_index(z)
                        .pointer_events(PointerEvents::None)
                })
                .child(scene.render(84.0, 84.0, 12.0))
                .into_any_view()
        })
        .collect();

    Node::new()
        .test_id("mc-fanned-photos")
        .aria(AriaProps::new().role(AriaRole::Button).label("Cycle fanned photo stack"))
        .with(focusable_mod())
        .haptic(PressHaptic::Selection)
        .on_pointer(InteractionEvent::PointerDown, move |cx| {
            cx.stop_propagation();
            dragged_card.set(Some(front.peek()));
            drag_start_x.set(Some(cx.event().x()));
            drag_dx.set(0.0);
            let _ = cx.set_pointer_capture(cx.current_target());
        })
        .on_pointer(InteractionEvent::PointerMove, move |cx| {
            if let Some(sx) = drag_start_x.peek() {
                drag_dx.set((cx.event().x() - sx).clamp(-90.0, 90.0));
            }
        })
        .on_pointer(InteractionEvent::PointerUp, move |_| {
            if drag_start_x.peek().is_some() {
                let dx = drag_dx.peek();
                drag_start_x.set(None);
                drag_dx.set(0.0);
                if dx > 24.0 {
                    step_deck(-1);
                } else {
                    step_deck(1);
                }
            }
        })
        .on_pointer(InteractionEvent::PointerCancel, move |_| {
            drag_start_x.set(None);
            drag_dx.set(0.0);
        })
        .on_pointer(InteractionEvent::LostPointerCapture, move |_| {
            drag_start_x.set(None);
            drag_dx.set(0.0);
        })
        .on_key(InteractionEvent::KeyDown, move |cx| match cx.event().key() {
            "Enter" | " " | "ArrowRight" => {
                cx.stop_propagation();
                step_deck(1);
            }
            "ArrowLeft" => {
                cx.stop_propagation();
                step_deck(-1);
            }
            _ => {}
        })
        .style(move || {
            interactive_style(
                row_center(0.0)
                    .width_pct(100.0)
                    .height_px(110.0)
                    .overflow(Overflow::Visible)
                    .touch_action(TouchAction::PAN_Y)
                    .user_select(UserSelect::None),
                palette().focus,
            )
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .position_relative()
                        .width_px(160.0)
                        .height_px(110.0)
                        .overflow(Overflow::Visible)
                        .pointer_events(PointerEvents::None),
                )
                .children(cards),
        )
        .into_any_view()
}
