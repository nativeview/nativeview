//! An interactive preview of the waiting window between reconnects.

use crate::playgrounds::source::region;
use nativeview_docs::DemoPanel;

// region: demo
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::{Button, ButtonVariant, use_theme};
use nativeview_view::{View, component, view};
use nativeview_websocket::Retry;

const POLICY: Retry = Retry {
    initial_ms: 250,
    limit_ms: 4000,
    attempts: 5,
};

fn window(attempt: u32) -> String {
    match (POLICY.delay(attempt, 0), POLICY.delay(attempt, u32::MAX)) {
        (Some(low), Some(high)) => format!("{low}–{high} ms"),
        _ => "No more retries".to_owned(),
    }
}

#[component]
pub fn ReconnectWindow() -> impl View {
    let attempt = LocalSignal::new(0_u32);
    view! {
        Node(style: TypedStyle::col().width_px(260.0).max_width_pct(100.0).gap(12.0)) {
            Text(
                move || if attempt.get() == POLICY.attempts {
                    "Connection closed".to_owned()
                } else {
                    format!("Retry {} of {}", attempt.get() + 1, POLICY.attempts)
                },
                test_id: "socket-step",
                style: move || TypedStyle::new().font_size(14.0).color(use_theme().text.secondary),
            )
            Text(
                move || window(attempt.get()),
                test_id: "socket-delay",
                style: move || TypedStyle::new().font_size(24.0).font_weight(600).color(use_theme().text.primary),
            )
            Button(
                label: "Next attempt",
                test_id: "socket-advance",
                disabled: move || attempt.get() == POLICY.attempts,
                on_press: move |()| attempt.set((attempt.peek() + 1).min(POLICY.attempts)),
            )
            Button(
                label: "Reset",
                test_id: "socket-reset",
                variant: ButtonVariant::Secondary,
                disabled: move || attempt.get() == 0,
                on_press: move |()| attempt.set(0),
            )
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("socket.rs"), "demo")
}

#[component]
pub fn ModuleSocketDemo() -> impl View {
    DemoPanel::new("pg-mod-websocket-root")
        .demo(ReconnectWindow::new())
        .build()
}
