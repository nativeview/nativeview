//! `module-haptics`: a guest counter that ticks on each step and stops hard at its limits.

use nativeview_docs::DemoPanel;

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_haptics::{ImpactStyle, NotificationHaptic, PressHaptic, press_haptic_modifier};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaLive;
use nativeview_ui::{Button, ButtonVariant, use_theme};
use nativeview_view::{AriaProps, View, component, view};

const MOST: u32 = 8;

/// A light tick while the number changes, a hard stop when it can go no further.
fn step_haptic(at_limit: bool) -> PressHaptic {
    if at_limit {
        PressHaptic::Impact(ImpactStyle::Rigid)
    } else {
        PressHaptic::Selection
    }
}

#[component]
pub fn TableBooking() -> impl View {
    let guests = LocalSignal::new(2_u32);
    let booked = LocalSignal::new(false);
    let set = move |count: u32| {
        let next = count.clamp(1, MOST);
        if next != guests.peek() {
            guests.set(next);
            booked.set(false);
        }
    };

    view! {
        Node(style: TypedStyle::col().width_px(300.0).max_width_pct(100.0).gap(18.0)) {
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween)) {
                Button(
                    label: "−",
                    accessibility_label: "One guest less",
                    test_id: "guests-less",
                    variant: ButtonVariant::Secondary,
                    nv_style: TypedStyle::new().min_width_px(40.0),
                    with: move || press_haptic_modifier(move || step_haptic(guests.get() == 1)),
                    on_press: move |()| set(guests.peek().saturating_sub(1)),
                )
                Text(
                    move || match guests.get() {
                        1 => "1 guest".to_owned(),
                        count => format!("{count} guests"),
                    },
                    test_id: "guests-count",
                    aria: AriaProps::new().live(AriaLive::Polite),
                    style: move || TypedStyle::new().font_size(20.0).font_weight(600).tabular_nums().color(use_theme().text.primary),
                )
                Button(
                    label: "+",
                    accessibility_label: "One more guest",
                    test_id: "guests-more",
                    variant: ButtonVariant::Secondary,
                    nv_style: TypedStyle::new().min_width_px(40.0),
                    with: move || press_haptic_modifier(move || step_haptic(guests.get() == MOST)),
                    on_press: move |()| set(guests.peek() + 1),
                )
            }
            Button(
                label: move || if booked.get() { "Table booked" } else { "Book a table" },
                test_id: "guests-book",
                with: || press_haptic_modifier(PressHaptic::Notification(NotificationHaptic::Success)),
                on_press: move |()| booked.set(true),
            )
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("haptics.rs"), "demo")
}

#[component]
pub fn ModuleHapticsDemo() -> impl View {
    DemoPanel::new("pg-mod-haptics-root")
        .demo(TableBooking::new())
        .build()
}
