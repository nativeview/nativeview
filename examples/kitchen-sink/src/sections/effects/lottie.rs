//! Lottie Vector Animation (`nv.lottie`) showcase card: demonstrates three real Lottie JSON
//! animations (Star Burst badge, Trim-Path Checkmark morph, Bouncing Orbit illustration) with
//! Play/Pause, Loop/Once/PingPong, Reverse (`-1x`) / `1x` / `2x` speed, interactive `0%..100%`
//! progress scrubbing, Reduced Motion poster-frame snap (0 Hz idle), and live `on_complete` count.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_lottie::{LottieAsset, LottieFit, LottieLoopMode, LottieView};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Overflow;
use nativeview_tables::FlexWrap;
use nativeview_ui::{Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Slider};
use nativeview_view::{component, view, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;
use crate::shell::AppHandle;

use super::lottie_assets::{
    bouncing_orbit_asset, coin_star_burst_asset, trim_checkmark_morph_asset,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum LottiePreset {
    StarBurst,
    TrimCheck,
    BouncingOrbit,
}

impl LottiePreset {
    fn asset(self) -> LottieAsset {
        match self {
            Self::StarBurst => coin_star_burst_asset(),
            Self::TrimCheck => trim_checkmark_morph_asset(),
            Self::BouncingOrbit => bouncing_orbit_asset(),
        }
    }

    const fn poster_frame(self) -> f32 {
        match self {
            Self::StarBurst => 30.0,
            Self::TrimCheck => 58.0,
            Self::BouncingOrbit => 0.0,
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::StarBurst => "Star Burst",
            Self::TrimCheck => "Trim Checkmark",
            Self::BouncingOrbit => "Bouncing Orbit",
        }
    }
}

#[component]
pub(crate) fn LottieCard(handle: AppHandle) -> impl View {
    let preset = LocalSignal::new(LottiePreset::TrimCheck);
    let playing = LocalSignal::new(true);
    let loop_mode = LocalSignal::new(LottieLoopMode::Loop);
    let speed = LocalSignal::new(1.0f32);
    let scrub_progress = LocalSignal::new(None::<f32>);
    let slider_pct = LocalSignal::new(50.0f64);
    let reduced_motion = LocalSignal::new(false);
    let play_seq = LocalSignal::new(0u32);
    let complete_count = LocalSignal::new(0u32);

    let pseudo = move || handle.read_state().pseudo_locale;

    view! {
        DemoStage(
            test_id: "ks-lottie-card",
            title: move || Some(copy("Lottie Vector Animations (nv.lottie)", pseudo())),
            description: "Compiled flat Lottie vector animations parsed without serde_json, evaluated with zero heap allocations per frame across Skia, Web Canvas2D, Apple CoreGraphics, Android Views, Compose, Flutter, Windows Direct2D, GTK4, Qt 6, and TUI. Idles at 0 Hz when paused, scrubbed, finished, or under Reduced Motion.",
        ) {
            // Animation preset selector + status badges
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
                        test_id: "ks-lottie-preset-check",
                        variant: move || {
                            if preset.get() == LottiePreset::TrimCheck {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            preset.set(LottiePreset::TrimCheck);
                            play_seq.set(play_seq.get().saturating_add(1));
                        },
                    ) {
                        Text(move || copy("Trim Checkmark", pseudo()))
                    }
                    Button(
                        test_id: "ks-lottie-preset-burst",
                        variant: move || {
                            if preset.get() == LottiePreset::StarBurst {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            preset.set(LottiePreset::StarBurst);
                            play_seq.set(play_seq.get().saturating_add(1));
                        },
                    ) {
                        Text(move || copy("Star Burst", pseudo()))
                    }
                    Button(
                        test_id: "ks-lottie-preset-orbit",
                        variant: move || {
                            if preset.get() == LottiePreset::BouncingOrbit {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            preset.set(LottiePreset::BouncingOrbit);
                            play_seq.set(play_seq.get().saturating_add(1));
                        },
                    ) {
                        Text(move || copy("Bouncing Orbit", pseudo()))
                    }
                }

                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(6.0),
                ) {
                    Badge(
                        test_id: "ks-lottie-status",
                        variant: move || {
                            if reduced_motion.get() {
                                BadgeVariant::Warning
                            } else if scrub_progress.get().is_some() {
                                BadgeVariant::Accent
                            } else if playing.get() {
                                BadgeVariant::Success
                            } else {
                                BadgeVariant::Neutral
                            }
                        },
                        label: move || {
                            if reduced_motion.get() {
                                format!("Poster f{:.0} (0 Hz)", preset.get().poster_frame())
                            } else if let Some(p) = scrub_progress.get() {
                                format!("Scrub {:.0}% (0 Hz)", p * 100.0)
                            } else if playing.get() {
                                format!("{} · {:.0}x", preset.get().label(), speed.get())
                            } else {
                                "Paused (0 Hz)".to_owned()
                            }
                        },
                    )
                    Badge(
                        test_id: "ks-lottie-complete-count",
                        variant: BadgeVariant::Neutral,
                        label: move || format!("Completed: {}", complete_count.get()),
                    )
                }
            }

            // Playback controls: Play/Pause, Loop/Once/PingPong, Speed (-1x/1x/2x), Reduced Motion
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .gap(6.0),
            ) {
                Button(
                    test_id: "ks-lottie-play-pause",
                    variant: move || {
                        if playing.get() && scrub_progress.get().is_none() && !reduced_motion.get() {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        if scrub_progress.get().is_some() || !playing.get() {
                            scrub_progress.set(None);
                            playing.set(true);
                            play_seq.set(play_seq.get().saturating_add(1));
                        } else {
                            playing.set(false);
                        }
                    },
                ) {
                    Text(move || {
                        if playing.get() && scrub_progress.get().is_none() && !reduced_motion.get() {
                            copy("Pause", pseudo())
                        } else {
                            copy("Play", pseudo())
                        }
                    })
                }
                Button(
                    test_id: "ks-lottie-mode-loop",
                    variant: move || {
                        if loop_mode.get() == LottieLoopMode::Loop {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        loop_mode.set(LottieLoopMode::Loop);
                        scrub_progress.set(None);
                        playing.set(true);
                    },
                ) {
                    Text(move || copy("Loop", pseudo()))
                }
                Button(
                    test_id: "ks-lottie-mode-once",
                    variant: move || {
                        if loop_mode.get() == LottieLoopMode::Once {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        loop_mode.set(LottieLoopMode::Once);
                        scrub_progress.set(None);
                        playing.set(true);
                        play_seq.set(play_seq.get().saturating_add(1));
                    },
                ) {
                    Text(move || copy("Once", pseudo()))
                }
                Button(
                    test_id: "ks-lottie-mode-pingpong",
                    variant: move || {
                        if loop_mode.get() == LottieLoopMode::PingPong {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        loop_mode.set(LottieLoopMode::PingPong);
                        scrub_progress.set(None);
                        playing.set(true);
                    },
                ) {
                    Text(move || copy("PingPong", pseudo()))
                }
                Button(
                    test_id: "ks-lottie-speed-rev",
                    variant: move || {
                        if (speed.get() + 1.0).abs() < 0.05 {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    size: ButtonSize::Sm,
                    on_press: move |()| speed.set(-1.0),
                ) {
                    Text("-1x")
                }
                Button(
                    test_id: "ks-lottie-speed-1x",
                    variant: move || {
                        if (speed.get() - 1.0).abs() < 0.05 {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    size: ButtonSize::Sm,
                    on_press: move |()| speed.set(1.0),
                ) {
                    Text("1x")
                }
                Button(
                    test_id: "ks-lottie-speed-2x",
                    variant: move || {
                        if (speed.get() - 2.0).abs() < 0.05 {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    size: ButtonSize::Sm,
                    on_press: move |()| speed.set(2.0),
                ) {
                    Text("2x")
                }
                Button(
                    test_id: "ks-lottie-reduced-motion",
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

            // Stage rendering the live nv.lottie player
            Node(
                test_id: "ks-lottie-stage",
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .height_px(220.0)
                    .border_radius(14.0)
                    .overflow(Overflow::Hidden)
                    .bg(ColorRgba::rgb(15, 23, 42))
                    .border(1.0, ColorRgba::rgba(148, 163, 184, 64))
                    .flex_col()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .padding(12.0),
            ) {
                LottieView(
                    test_id: Some("ks-lottie-player"),
                    asset: move || preset.get().asset(),
                    playing: move || playing.get(),
                    loop_mode: move || loop_mode.get(),
                    speed: move || speed.get(),
                    progress: move || scrub_progress.get(),
                    reduced_motion: move || reduced_motion.get(),
                    reduced_motion_frame: move || preset.get().poster_frame(),
                    fit: LottieFit::Contain,
                    play_seq: move || play_seq.get(),
                    on_complete: move |()| {
                        complete_count.set(complete_count.get().saturating_add(1));
                    },
                    style: Some(TypedStyle::new().width_px(184.0).height_px(184.0)),
                )
            }

            // Interactive Progress Scrub Slider (0%..100%) + deterministic 0%/50%/100% presets
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_col()
                    .gap(8.0),
            ) {
                Slider(
                    test_id: "ks-lottie-scrub-slider",
                    label: "Progress Scrub (0% - 100%)",
                    value: move || slider_pct.get(),
                    min: 0.0,
                    max: 100.0,
                    step: 1.0,
                    show_value: true,
                    value_text: move || format!("{:.0}%", slider_pct.get()),
                    on_change: move |v: f64| {
                        let clamped = v.clamp(0.0, 100.0);
                        slider_pct.set(clamped);
                        scrub_progress.set(Some((clamped / 100.0) as f32));
                        playing.set(false);
                    },
                )
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(6.0),
                ) {
                    Button(
                        test_id: "ks-lottie-scrub-0",
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            slider_pct.set(0.0);
                            scrub_progress.set(Some(0.0));
                            playing.set(false);
                        },
                    ) {
                        Text("Scrub 0%")
                    }
                    Button(
                        test_id: "ks-lottie-scrub-50",
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            slider_pct.set(50.0);
                            scrub_progress.set(Some(0.5));
                            playing.set(false);
                        },
                    ) {
                        Text("Scrub 50%")
                    }
                    Button(
                        test_id: "ks-lottie-scrub-100",
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            slider_pct.set(100.0);
                            scrub_progress.set(Some(1.0));
                            playing.set(false);
                        },
                    ) {
                        Text("Scrub 100%")
                    }
                }
            }
        }
    }
}
