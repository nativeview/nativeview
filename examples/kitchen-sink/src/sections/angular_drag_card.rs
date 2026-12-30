//! Angular Drag & RotaryDial showcase card:
//! 1. Bounded £0–£100 savings dial with 20 detents, Apple rubber-band overscroll past ends,
//!    live angle/value/overscroll readouts, Glass thumb toggle, and APG keyboard stepping.
//! 2. Unbounded multi-turn inertial spinner with 24 detents/turn (15°), live velocity & turns
//!    readout, coasting inertia, and seamless ±180° unwrapping.
//! 3. Live `prefers-reduced-motion` toggle switching inertial/spring motion to instant snap.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_ui::primitives::rotary_dial::{AngularDragPhase, AngularDragSample};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, RotaryDial,
    RotaryDialVariant,
};
use nativeview_view::{component, view, View};

use crate::i18n_copy::copy;
use crate::sections::{responsive_two_col, responsive_two_col_cell, DemoStage};
use crate::shell::AppHandle;
use crate::state::use_reduced_motion;

fn phase_label(phase: AngularDragPhase) -> &'static str {
    match phase {
        AngularDragPhase::Idle => "Idle",
        AngularDragPhase::Dragging => "Dragging",
        AngularDragPhase::Coasting => "Coasting",
        AngularDragPhase::Settling => "Settling",
    }
}

#[component]
pub fn AngularDragCard(handle: AppHandle) -> impl View {
    let savings = LocalSignal::new(35.0_f64);
    let savings_angle_deg = LocalSignal::new(135.0_f32 + 0.35 * 270.0);
    let savings_overscroll_deg = LocalSignal::new(0.0_f32);
    let savings_ticks = LocalSignal::new(0u32);
    let savings_phase = LocalSignal::new(AngularDragPhase::Idle);

    let spinner_val = LocalSignal::new(0.0_f64);
    let spinner_turns = LocalSignal::new(0i32);
    let spinner_wrapped_deg = LocalSignal::new(0.0_f32);
    let spinner_vel_deg_s = LocalSignal::new(0.0_f32);
    let spinner_ticks = LocalSignal::new(0u32);
    let spinner_phase = LocalSignal::new(AngularDragPhase::Idle);

    let glass_mode = LocalSignal::new(false);
    let local_reduced_override = LocalSignal::new(Option::<bool>::None);

    let effective_reduced = move || {
        local_reduced_override
            .get()
            .unwrap_or_else(use_reduced_motion)
    };
    let pseudo = move || handle.read_state().pseudo_locale;

    view! {
        DemoStage(
            test_id: "ks-angular-drag-card",
            title: move || Some(copy("Angular Drag & RotaryDial", pseudo())),
            description: "Single-pointer center-relative rotation with continuous ±180° unwrapping, center dead-zone filtering, rubber-band bounds, inertial coasting, detent ticks, and WAI-ARIA slider keyboard control.",
        ) {
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
            ) {
                Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                    Button(
                        test_id: "ks-angular-reduced-motion",
                        variant: move || {
                            if effective_reduced() {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Outline
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            let next = !effective_reduced();
                            local_reduced_override.set(Some(next));
                        },
                    ) {
                        Text(move || {
                            if effective_reduced() {
                                "Reduced Motion: On (Instant Snap)"
                            } else {
                                "Reduced Motion: Off (Inertia + Spring)"
                            }
                        })
                    }
                    Button(
                        test_id: "ks-angular-glass-toggle",
                        variant: move || {
                            if glass_mode.get() {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Outline
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| glass_mode.set(!glass_mode.peek()),
                    ) {
                        Text(move || {
                            if glass_mode.get() {
                                "Knob Material: Glass"
                            } else {
                                "Knob Material: Surface"
                            }
                        })
                    }
                }
                Badge(
                    label: move || {
                        if effective_reduced() {
                            "Instant Snap"
                        } else {
                            "Physics Active"
                        }
                    },
                    variant: move || {
                        if effective_reduced() {
                            BadgeVariant::Warning
                        } else {
                            BadgeVariant::Accent
                        }
                    },
                )
            }

            Node(style: move || responsive_two_col(use_theme().text_scale)) {
                // 1. Bounded £0–£100 Savings Dial (20 detents, rubber-banding, keyboard stepping)
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    Node(
                        test_id: "ks-angular-bounded-panel",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_col()
                                .align_items(FlexAlign::Center)
                                .gap(10.0)
                                .padding(14.0)
                                .radius(10.0)
                                .bg(theme.surface.base)
                                .border(1.0, theme.border.subtle)
                        },
                    ) {
                        Node(
                            style: TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::SpaceBetween)
                                .gap(6.0),
                        ) {
                            Text(
                                "Bounded Savings Dial",
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.ui.size)
                                        .font_weight(600)
                                        .color(theme.text.primary)
                                },
                            )
                            Badge(
                                label: move || phase_label(savings_phase.get()),
                                variant: move || match savings_phase.get() {
                                    AngularDragPhase::Dragging => BadgeVariant::Accent,
                                    AngularDragPhase::Settling => BadgeVariant::Warning,
                                    _ => BadgeVariant::Neutral,
                                },
                            )
                        }

                        RotaryDial(
                            test_id: "ks-angular-bounded",
                            value: move || Some(savings.get()),
                            min: 0.0,
                            max: 100.0,
                            step: 5.0,
                            page_steps: 4,
                            detent_count: Some(20),
                            rubber_band: true,
                            inertia: true,
                            reduced_motion: move || Some(effective_reduced()),
                            size_px: 184.0,
                            track_width_px: 11.0,
                            show_ticks: Some(true),
                            show_needle: true,
                            variant: move || {
                                if glass_mode.get() {
                                    RotaryDialVariant::Glass
                                } else {
                                    RotaryDialVariant::Surface
                                }
                            },
                            accessibility_label: "Monthly savings target",
                            subtitle: "£0 – £100",
                            value_text: move || Some(Cow::Owned(format!("£{:.0}", savings.get()))),
                            on_change: move |v| savings.set(v),
                            on_sample: move |s: AngularDragSample| {
                                savings_angle_deg.set(s.angle_deg());
                                savings_overscroll_deg.set(s.overscroll_rad.to_degrees());
                                savings_phase.set(s.phase);
                            },
                            on_detent: move |_idx| {
                                savings_ticks.with_mut(|c| *c = c.wrapping_add(1));
                            },
                        )

                        Text(
                            move || {
                                let over = savings_overscroll_deg.get();
                                if over.abs() > 0.5 {
                                    format!(
                                        "Value: £{:.0} · Angle: {:.1}° · Overscroll: {:+.1}° · Ticks: {}",
                                        savings.get(),
                                        savings_angle_deg.get(),
                                        over,
                                        savings_ticks.get(),
                                    )
                                } else {
                                    format!(
                                        "Value: £{:.0} · Angle: {:.1}° · 20 detents · Ticks: {}",
                                        savings.get(),
                                        savings_angle_deg.get(),
                                        savings_ticks.get(),
                                    )
                                }
                            },
                            test_id: "ks-angular-bounded-readout",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.caption.size)
                                    .color(theme.text.secondary)
                            },
                        )

                        Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                            Button(
                                test_id: "ks-angular-bounded-min",
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    savings.set(0.0);
                                    savings_angle_deg.set(135.0);
                                    savings_overscroll_deg.set(0.0);
                                },
                            ) {
                                Text("£0")
                            }
                            Button(
                                test_id: "ks-angular-bounded-mid",
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    savings.set(50.0);
                                    savings_angle_deg.set(270.0);
                                    savings_overscroll_deg.set(0.0);
                                },
                            ) {
                                Text("£50")
                            }
                            Button(
                                test_id: "ks-angular-bounded-max",
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    savings.set(100.0);
                                    savings_angle_deg.set(405.0);
                                    savings_overscroll_deg.set(0.0);
                                },
                            ) {
                                Text("£100")
                            }
                        }
                    }
                }

                // 2. Unbounded Multi-Turn Inertial Spinner (24 detents/turn, coasting inertia)
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    Node(
                        test_id: "ks-angular-spinner-panel",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_col()
                                .align_items(FlexAlign::Center)
                                .gap(10.0)
                                .padding(14.0)
                                .radius(10.0)
                                .bg(theme.surface.base)
                                .border(1.0, theme.border.subtle)
                        },
                    ) {
                        Node(
                            style: TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::SpaceBetween)
                                .gap(6.0),
                        ) {
                            Text(
                                "Unbounded Inertial Spinner",
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.ui.size)
                                        .font_weight(600)
                                        .color(theme.text.primary)
                                },
                            )
                            Badge(
                                label: move || phase_label(spinner_phase.get()),
                                variant: move || match spinner_phase.get() {
                                    AngularDragPhase::Dragging => BadgeVariant::Accent,
                                    AngularDragPhase::Coasting => BadgeVariant::Success,
                                    AngularDragPhase::Settling => BadgeVariant::Warning,
                                    AngularDragPhase::Idle => BadgeVariant::Neutral,
                                },
                            )
                        }

                        RotaryDial(
                            test_id: "ks-angular-spinner",
                            value: move || Some(spinner_val.get()),
                            unbounded: true,
                            value_per_turn: 360.0,
                            step: 0.0,
                            detent_count: Some(24),
                            inertia: true,
                            reduced_motion: move || Some(effective_reduced()),
                            size_px: 184.0,
                            track_width_px: 11.0,
                            show_ticks: Some(true),
                            show_needle: true,
                            variant: move || {
                                if glass_mode.get() {
                                    RotaryDialVariant::Glass
                                } else {
                                    RotaryDialVariant::Surface
                                }
                            },
                            accessibility_label: "Inertial jog wheel",
                            subtitle: move || Some(Cow::Owned(format!("{} turns", spinner_turns.get()))),
                            value_text: move || {
                                Some(Cow::Owned(format!("{:.0}°", spinner_wrapped_deg.get())))
                            },
                            on_change: move |v| spinner_val.set(v),
                            on_sample: move |s: AngularDragSample| {
                                spinner_turns.set(s.turns);
                                spinner_wrapped_deg.set(s.wrapped_angle_deg());
                                spinner_vel_deg_s.set(s.velocity_deg_s());
                                spinner_phase.set(s.phase);
                            },
                            on_detent: move |_idx| {
                                spinner_ticks.with_mut(|c| *c = c.wrapping_add(1));
                            },
                        )

                        Text(
                            move || {
                                format!(
                                    "Total: {:.0}° · Turns: {} · Vel: {:+.0}°/s · Ticks: {}",
                                    spinner_val.get(),
                                    spinner_turns.get(),
                                    spinner_vel_deg_s.get(),
                                    spinner_ticks.get(),
                                )
                            },
                            test_id: "ks-angular-spinner-readout",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.caption.size)
                                    .color(theme.text.secondary)
                            },
                        )

                        Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                            Button(
                                test_id: "ks-angular-spinner-reset",
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    spinner_val.set(0.0);
                                    spinner_turns.set(0);
                                    spinner_wrapped_deg.set(0.0);
                                    spinner_vel_deg_s.set(0.0);
                                    spinner_ticks.set(0);
                                },
                            ) {
                                Text("Reset Wheel")
                            }
                        }
                    }
                }
            }
        }
    }
}
