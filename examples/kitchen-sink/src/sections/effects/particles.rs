//! Particle Emitter (`nv.particles`) showcase card: demonstrates Confetti Burst, Sparkles, Coin
//! Burst, Continuous Stream toggle, Reduced Motion toggle, live burst counter, and a pass-through
//! click button positioned directly underneath the full-stage `ParticleEmitter` overlay proving
//! `PointerEvents::None` never blocks clicks or taps underneath.

use nativeview_abi::{ColorRgba, Dimension, FlexAlign, FlexJustify};
use nativeview_particles::{EmissionMode, ParticleEmitter, ParticleSpec};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Overflow, PointerEvents};
use nativeview_tables::FlexWrap;
use nativeview_ui::{Badge, BadgeVariant, Button, ButtonSize, ButtonVariant};
use nativeview_view::{component, view, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;
use crate::shell::AppHandle;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShowcasePreset {
    Confetti,
    Sparkles,
    Coins,
}

fn build_spec(preset: ShowcasePreset, stream: bool, reduced_motion: bool) -> ParticleSpec {
    let base = match preset {
        ShowcasePreset::Confetti => ParticleSpec::confetti(),
        ShowcasePreset::Sparkles => ParticleSpec::sparkles(),
        ShowcasePreset::Coins => ParticleSpec::coin_burst(),
    };
    let with_mode = if stream {
        base.mode(EmissionMode::Stream)
    } else {
        base.mode(EmissionMode::Burst)
    };
    with_mode
        .reduced_motion(reduced_motion)
        .clip_to_bounds(true)
}

#[component]
pub(crate) fn ParticlesCard(handle: AppHandle) -> impl View {
    let preset = LocalSignal::new(ShowcasePreset::Confetti);
    let burst_seq = LocalSignal::new(0u32);
    let stream_on = LocalSignal::new(false);
    let reduced_motion = LocalSignal::new(false);
    let underneath_clicks = LocalSignal::new(0u32);

    let pseudo = move || handle.read_state().pseudo_locale;

    view! {
        DemoStage(
            test_id: "ks-particles-card",
            title: move || Some(copy("Particle Emitter (nv.particles)", pseudo())),
            description: "Native CAEmitterLayer on Apple and zero-allocation deterministic 512-particle simulation pool across Skia, Web Canvas2D, Android Views, Compose, Flutter, Windows Direct2D, GTK4, Qt 6, and TUI. Idles at 0 Hz at rest and passes clicks through to controls underneath.",
        ) {
            // Controls row
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
            ) {
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(6.0),
                ) {
                    Button(
                        test_id: "ks-particles-confetti",
                        variant: move || {
                            if preset.get() == ShowcasePreset::Confetti {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            preset.set(ShowcasePreset::Confetti);
                            stream_on.set(false);
                            burst_seq.set(burst_seq.get().saturating_add(1));
                        },
                    ) {
                        Text(move || copy("Confetti Burst", pseudo()))
                    }
                    Button(
                        test_id: "ks-particles-sparkles",
                        variant: move || {
                            if preset.get() == ShowcasePreset::Sparkles {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            preset.set(ShowcasePreset::Sparkles);
                            stream_on.set(false);
                            burst_seq.set(burst_seq.get().saturating_add(1));
                        },
                    ) {
                        Text(move || copy("Sparkles", pseudo()))
                    }
                    Button(
                        test_id: "ks-particles-coins",
                        variant: move || {
                            if preset.get() == ShowcasePreset::Coins {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            preset.set(ShowcasePreset::Coins);
                            stream_on.set(false);
                            burst_seq.set(burst_seq.get().saturating_add(1));
                        },
                    ) {
                        Text(move || copy("Coin Burst", pseudo()))
                    }
                    Button(
                        test_id: "ks-particles-stream",
                        variant: move || {
                            if stream_on.get() {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Outline
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| stream_on.set(!stream_on.get()),
                    ) {
                        Text(move || {
                            if stream_on.get() {
                                copy("Stream: On", pseudo())
                            } else {
                                copy("Continuous Stream", pseudo())
                            }
                        })
                    }
                    Button(
                        test_id: "ks-particles-reduced-motion",
                        variant: move || {
                            if reduced_motion.get() {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Outline
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| reduced_motion.set(!reduced_motion.get()),
                    ) {
                        Text(move || {
                            if reduced_motion.get() {
                                copy("Reduced Motion: On", pseudo())
                            } else {
                                copy("Reduced Motion", pseudo())
                            }
                        })
                    }
                }

                Badge(
                    test_id: "ks-particles-burst-count",
                    variant: BadgeVariant::Neutral,
                    label: move || format!("Bursts: {}", burst_seq.get()),
                )
            }

            // Stage with interactive pass-through button underneath the full-stage ParticleEmitter overlay
            Node(
                test_id: "ks-particles-stage",
                style: TypedStyle::new()
                    .position_relative()
                    .width_pct(100.0)
                    .height_px(230.0)
                    .border_radius(14.0)
                    .overflow(Overflow::Hidden)
                    .bg(ColorRgba::rgb(15, 23, 42))
                    .border(1.0, ColorRgba::rgba(148, 163, 184, 64))
                    .flex_col()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .gap(10.0)
                    .padding(16.0),
            ) {
                Text(
                    move || copy("Interactive target underneath particle overlay", pseudo()),
                    style: TypedStyle::new()
                        .font_size(12.0)
                        .color(ColorRgba::rgba(203, 213, 225, 220)),
                )
                Button(
                    test_id: "ks-particles-underneath-btn",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Md,
                    on_press: move |()| underneath_clicks.set(underneath_clicks.get().saturating_add(1)),
                ) {
                    Text(move || copy("Click Underneath Overlay", pseudo()))
                }
                Text(
                    move || format!("Underneath clicks: {}", underneath_clicks.get()),
                    test_id: "ks-particles-underneath-count",
                    style: TypedStyle::new()
                        .font_size(13.0)
                        .color(ColorRgba::rgb(125, 211, 252)),
                )

                // Full-stage particle emitter overlay (PointerEvents::None by default)
                ParticleEmitter(
                    test_id: Some("ks-particles-emitter"),
                    spec: move || build_spec(preset.get(), stream_on.get(), reduced_motion.get()),
                    burst_seq: move || burst_seq.get(),
                    hit_test: PointerEvents::None,
                    style: Some(
                        TypedStyle::new()
                            .position_absolute()
                            .inset_top(Dimension::Points(0.0))
                            .inset_right(Dimension::Points(0.0))
                            .inset_bottom(Dimension::Points(0.0))
                            .inset_left(Dimension::Points(0.0)),
                    ),
                )
            }
        }
    }
}
