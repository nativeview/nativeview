//! `module-island`: a comment card inside a live `IslandRegion` with trigger and lifecycle controls.

use nativeview_docs::{DemoPanel, demo_choice};

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_island::{IslandAction, IslandCommand, IslandRegion, IslandState, IslandTrigger};
use nativeview_reactive::{LocalSignal, SharedSignal, create_effect, use_shared_signal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, FlexWrap};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AriaProps, View, component, table_effect, view};

const REGION_PREFIX: &str = "demo-comments-";

#[cfg(all(target_arch = "wasm32", feature = "web"))]
fn listen_for_hydration(hydrated_id: SharedSignal<String>) {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::prelude::JsValue;

    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    if let Ok(Some(el)) = doc.query_selector("[data-testid=\"island-region\"]")
        && el.get_attribute(nativeview_island::attr::HYDRATED).as_deref() == Some("true")
        && let Some(id) = el.get_attribute(nativeview_island::attr::ISLAND)
        && id.starts_with(REGION_PREFIX)
    {
        let _ = hydrated_id.set(id);
    }
    let listener = Closure::<dyn FnMut(web_sys::Event)>::new(move |ev: web_sys::Event| {
        let Ok(detail) = js_sys::Reflect::get(&ev, &JsValue::from_str("detail")) else {
            return;
        };
        if let Some(id) = js_sys::Reflect::get(&detail, &JsValue::from_str("islandId"))
            .ok()
            .and_then(|v| v.as_string())
            && id.starts_with(REGION_PREFIX)
        {
            let _ = hydrated_id.set(id);
        }
    });
    let _ = doc.add_event_listener_with_callback(
        nativeview_island::attr::HYDRATED_EVENT,
        listener.as_ref().unchecked_ref(),
    );
    let target: web_sys::EventTarget = doc.into();
    nativeview_reactive::on_cleanup(move || {
        let _ = target.remove_event_listener_with_callback(
            nativeview_island::attr::HYDRATED_EVENT,
            listener.as_ref().unchecked_ref(),
        );
    });
}

fn region_id(generation: u32) -> String {
    format!("{REGION_PREFIX}{generation}")
}

#[component]
pub fn CommentIsland(trigger: LocalSignal<IslandTrigger>) -> impl View {
    let generation = LocalSignal::new(1_u32);
    let awake = LocalSignal::new(false);
    let lifecycle = LocalSignal::new(IslandState::Active);
    let helpful = LocalSignal::new(3_u32);

    let suspended = move || matches!(lifecycle.get(), IslandState::Suspended { .. });

    let hydrated_signal = SharedSignal::new(String::new());
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    listen_for_hydration(hydrated_signal.clone());
    let last_hydrated = use_shared_signal(&hydrated_signal);

    create_effect(move || {
        let current = region_id(generation.get());
        if !suspended() && last_hydrated.get() == current {
            awake.set(true);
        }
    });

    #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
    create_effect(move || {
        let _ = generation.get();
        if lifecycle.get() == IslandState::Active
            && matches!(trigger.get(), IslandTrigger::Load | IslandTrigger::Idle)
        {
            awake.set(true);
        }
    });

    // Switching the hydration directive remounts a fresh region so the browser re-arms its watcher.
    let seen_trigger = LocalSignal::new(trigger.peek());
    create_effect(move || {
        let next = trigger.get();
        if next != seen_trigger.peek() {
            seen_trigger.set(next);
            awake.set(false);
            lifecycle.set(IslandState::Active);
            generation.set(generation.peek() + 1);
        }
    });

    let apply_command = move |cmd: IslandCommand| {
        let mut next = lifecycle.peek();
        let action = next.transition(cmd);
        lifecycle.set(next);
        match action {
            IslandAction::RemountFresh => {
                helpful.set(3);
                awake.set(false);
                generation.set(generation.peek() + 1);
            }
            IslandAction::ClearAndUnmount => {
                helpful.set(3);
                awake.set(false);
            }
            IslandAction::SuspendLive | IslandAction::ResumeLive | IslandAction::Unmount | IslandAction::Noop => {}
        }
    };

    view! {
        Node(style: TypedStyle::col().width_px(320.0).max_width_pct(100.0).gap(12.0)) {
            Node(
                test_id: "island-region",
                with: table_effect(
                    move || (generation.get(), trigger.get(), suspended(), awake.get()),
                    |tx, node, &(generation_id, trig, is_suspended, is_awake)| {
                        if is_suspended && !is_awake {
                            tx.detach::<IslandRegion>(node);
                        } else {
                            tx.edit::<IslandRegion>(node)
                                .id(&region_id(generation_id))
                                .trigger(trig);
                        }
                    },
                ),
                style: move || TypedStyle::col()
                    .gap(10.0)
                    .padding(16.0)
                    .radius(16.0)
                    .border(
                        1.0,
                        if awake.get() && !suspended() {
                            nativeview_ui::accent_indicator(&use_theme())
                        } else {
                            use_theme().border.default
                        },
                    )
                    .background(use_theme().surface.subtle)
                    .opacity(if suspended() { 0.6 } else { 1.0 }),
            ) {
                Node(
                    style: TypedStyle::row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Text(
                        "Maya · 2m ago",
                        style: move || TypedStyle::new()
                            .font_size(13.0)
                            .font_weight(600)
                            .color(use_theme().text.primary),
                    )
                    Text(
                        move || match (lifecycle.get(), awake.get()) {
                            (IslandState::Suspended { pending_reset: true }, _) => "Paused (reset queued)",
                            (IslandState::Suspended { .. }, _) => "Paused",
                            (IslandState::Destroyed, _) => "Unmounted",
                            (IslandState::Active, true) => "Awake",
                            (IslandState::Active, false) => "Sleeping",
                        },
                        test_id: "island-badge",
                        style: move || TypedStyle::new()
                            .font_size(12.0)
                            .font_weight(600)
                            .color(if awake.get() && !suspended() {
                                use_theme().status.accent.text
                            } else {
                                use_theme().text.secondary
                            }),
                    )
                }
                Text(
                    "Try grinding slightly finer for a sweeter cup.",
                    style: move || TypedStyle::new()
                        .font_size(14.0)
                        .color(use_theme().text.secondary),
                )
                Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween)) {
                    Button(
                        label: move || format!("Helpful ({})", helpful.get()),
                        test_id: "island-helpful",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        disabled: suspended,
                        on_press: move |()| {
                            #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
                            awake.set(true);
                            helpful.set(helpful.peek() + 1);
                        },
                    )
                }
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(8.0)) {
                Button(
                    label: move || if suspended() { "Resume" } else { "Pause" },
                    test_id: "island-pause",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    on_press: move |()| {
                        apply_command(if suspended() {
                            IslandCommand::Resume
                        } else {
                            IslandCommand::Suspend
                        });
                    },
                )
                Button(
                    label: "Reset",
                    test_id: "island-reset",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    on_press: move |()| apply_command(IslandCommand::Reset),
                )
            }
            Text(
                move || match (lifecycle.get(), awake.get(), trigger.get()) {
                    (IslandState::Suspended { pending_reset: true }, _, _) => {
                        "Reset queued while paused. Resume to remount a fresh region."
                    }
                    (IslandState::Suspended { .. }, _, _) => {
                        "Paused. Interactions wait until you resume."
                    }
                    (IslandState::Destroyed, _, _) => "Region unmounted.",
                    (IslandState::Active, true, _) => "Awake and handling interactions.",
                    (IslandState::Active, false, IslandTrigger::Interaction) => {
                        "Sleeping. Click, tap, or focus the card to wake it."
                    }
                    (IslandState::Active, false, IslandTrigger::Idle) => {
                        "Waiting for the browser to go idle."
                    }
                    (IslandState::Active, false, _) => "Waking right away.",
                },
                test_id: "island-status",
                aria: AriaProps::new().live(AriaLive::Polite),
                style: move || TypedStyle::new()
                    .font_size(13.0)
                    .color(use_theme().text.secondary),
            )
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("island.rs"), "demo")
}

const TRIGGERS: [(IslandTrigger, &str, &str); 3] = [
    (IslandTrigger::Interaction, "interaction", "On tap"),
    (IslandTrigger::Idle, "idle", "When idle"),
    (IslandTrigger::Load, "load", "Right away"),
];

#[component]
pub fn ModuleIslandDemo() -> impl View {
    let trigger = LocalSignal::new(IslandTrigger::Interaction);
    DemoPanel::new("pg-mod-island-root")
        .control(demo_choice(
            "pg-mod-island-wake",
            "Wake",
            &TRIGGERS,
            move || trigger.get(),
            move |t| trigger.set(t),
        ))
        .demo(CommentIsland::new(trigger))
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suspended_reset_defers_fresh_remount_until_resume() {
        let mut state = IslandState::Active;
        assert_eq!(state.transition(IslandCommand::Suspend), IslandAction::SuspendLive);
        assert_eq!(state.transition(IslandCommand::Reset), IslandAction::ClearAndUnmount);
        assert_eq!(state, IslandState::Suspended { pending_reset: true });
        assert_eq!(state.transition(IslandCommand::Resume), IslandAction::RemountFresh);
        assert_eq!(state, IslandState::Active);
    }
}
