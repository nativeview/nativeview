//! `module-particles`: a savings goal that celebrates when it is reached.

use nativeview_docs::{DemoPanel, demo_choice};

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_particles::{ParticleEmitter, ParticleSpec};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::{Button, Progress, use_theme};
use nativeview_view::{View, component, view};

const GOAL: u32 = 500;

#[component]
pub fn SavingsGoal(celebration: LocalSignal<ParticleSpec>) -> impl View {
    let saved = LocalSignal::new(400u32);
    // Each new number fires one burst.
    let bursts = LocalSignal::new(0u32);
    let add = move |()| {
        let next = if saved.peek() >= GOAL { 400 } else { saved.peek() + 50 };
        saved.set(next);
        if next == GOAL {
            bursts.set(bursts.peek() + 1);
        }
    };

    view! {
        Node(
            style: TypedStyle::col()
                .position_relative()
                .width_pct(100.0)
                .height_px(300.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .gap(16.0)
                .overflow_clip(),
        ) {
            Text(
                move || if saved.get() == GOAL { "You reached your goal" } else { "Trip to Lisbon" },
                test_id: "savings-title",
                style: move || TypedStyle::new().font_size(20.0).font_weight(600).color(use_theme().text.primary),
            )
            Progress(
                value: move || saved.get() as f32,
                total: GOAL as f32,
                accessibility_label: "Saved",
                nv_style: TypedStyle::new().width_px(240.0),
            )
            Text(
                move || format!("${} of ${GOAL}", saved.get()),
                test_id: "savings-amount",
                style: move || TypedStyle::new().color(use_theme().text.secondary),
            )
            Button(test_id: "savings-add", on_press: add) {
                Text(move || if saved.get() == GOAL { "Start again" } else { "Add $50" })
            }
            ParticleEmitter(
                spec: celebration,
                burst_seq: bursts,
                test_id: Some("savings-particles"),
                style: Some(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(0.0)
                        .inset_left_px(0.0)
                        .width_pct(100.0)
                        .height_pct(100.0),
                ),
            )
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("particles.rs"), "demo")
}

#[component]
pub fn ModuleParticlesDemo() -> impl View {
    const PRESETS: [(ParticleSpec, &str, &str); 4] = [
        (ParticleSpec::confetti(), "confetti", "Confetti"),
        (ParticleSpec::sparkles(), "sparkles", "Sparkles"),
        (ParticleSpec::celebration_burst(), "stars", "Stars"),
        (ParticleSpec::coin_burst(), "coins", "Coins"),
    ];
    let celebration = LocalSignal::new(ParticleSpec::confetti());
    DemoPanel::new("pg-mod-particles-root")
        .control(demo_choice("pg-mod-particles-preset", "Preset", &PRESETS, move || celebration.get(), move |p| celebration.set(p)))
        .demo(SavingsGoal::new(celebration))
        .fill()
        .build()
}
