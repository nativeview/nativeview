//! `module-inspector`: toggle the live visual layout inspector over a concert ticket card.

use nativeview_docs::{DemoPanel, try_use_docs_state};
use nativeview_reactive::{create_effect, on_cleanup, on_deactivate};

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_inspector::InspectorFlags;
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, FlexWrap};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AriaProps, View, component, view};

const CARD_OVERLAYS: InspectorFlags = InspectorFlags::BOX_MODEL.with(InspectorFlags::PICKER_MODE);

#[component]
pub fn TicketCard(open: LocalSignal<bool>, on_flags_change: Callback<InspectorFlags>) -> impl View {
    let seats = LocalSignal::new(2_u32);
    let roomy = LocalSignal::new(false);

    view! {
        Node(style: TypedStyle::col().width_px(320.0).max_width_pct(100.0).gap(14.0)) {
            Node(
                test_id: "inspector-ticket",
                style: move || TypedStyle::col()
                    .gap(12.0)
                    .padding(if roomy.get() { 24.0 } else { 16.0 })
                    .radius(16.0)
                    .border(1.0, use_theme().border.default)
                    .background(use_theme().surface.subtle),
            ) {
                Node(
                    style: TypedStyle::row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Node(style: TypedStyle::col().gap(2.0).min_width_px(0.0).flex_shrink(1.0)) {
                        Text(
                            "Late Night Quartet",
                            style: move || TypedStyle::new()
                                .font_size(17.0)
                                .font_weight(600)
                                .color(use_theme().text.primary),
                        )
                        Text(
                            "Sat, 20:30 · Hall B",
                            style: move || TypedStyle::new()
                                .font_size(13.0)
                                .color(use_theme().text.secondary),
                        )
                    }
                    Node(
                        test_id: "inspector-badge",
                        style: move || TypedStyle::row()
                            .align_items(FlexAlign::Center)
                            .padding_xy(8.0, 4.0)
                            .radius(999.0)
                            .z_index(2)
                            .background(use_theme().status.accent.subtle),
                    ) {
                        Text(
                            "Row A",
                            style: move || TypedStyle::new()
                                .font_size(12.0)
                                .font_weight(600)
                                .color(use_theme().text.primary),
                        )
                    }
                }
                Node(
                    test_id: "inspector-note-box",
                    style: move || TypedStyle::row()
                        .padding_xy(10.0, 6.0)
                        .radius(8.0)
                        .border(1.0, use_theme().border.default)
                        .background(use_theme().surface.base),
                ) {
                    Text(
                        "Doors open 30 minutes before the performance.",
                        style: move || TypedStyle::new()
                            .font_size(13.0)
                            .color(use_theme().text.secondary),
                    )
                }
                Node(
                    style: TypedStyle::row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Text(
                        move || {
                            let n = seats.get();
                            if n == 1 { "1 seat".to_owned() } else { format!("{n} seats") }
                        },
                        test_id: "inspector-seats",
                        style: move || TypedStyle::new()
                            .font_size(14.0)
                            .font_weight(600)
                            .tabular_nums()
                            .color(use_theme().text.primary),
                    )
                    Node(style: TypedStyle::row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        Button(
                            label: "Add seat",
                            test_id: "inspector-add-seat",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                let next = if seats.peek() >= 8 { 1 } else { seats.peek() + 1 };
                                seats.set(next);
                            },
                        )
                        Button(
                            label: move || if roomy.get() { "Compact padding" } else { "Roomy padding" },
                            test_id: "inspector-padding",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| roomy.set(!roomy.peek()),
                        )
                    }
                }
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).gap(10.0)) {
                Button(
                    label: move || if open.get() { "Close inspector" } else { "Inspect this card" },
                    test_id: "inspector-toggle",
                    variant: ButtonVariant::Primary,
                    on_press: move |()| {
                        let next = if open.peek() { InspectorFlags::NONE } else { CARD_OVERLAYS };
                        on_flags_change.call(next);
                    },
                )
            }
            Text(
                move || {
                    if open.get() {
                        "Move or tap a part of the card to pin its box model, toggle Flashes or SC in the HUD, or press Escape to unpin and close."
                    } else {
                        "Turn on the inspector to measure box padding, spot paint flashes, and see stacking layers."
                    }
                },
                test_id: "inspector-status",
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
    region(include_str!("inspector.rs"), "demo")
}

#[component]
pub fn ModuleInspectorDemo() -> impl View {
    let docs = try_use_docs_state();
    let open = LocalSignal::new(docs.is_some_and(|s| s.inspector_open()));
    let owned_open = LocalSignal::new(false);

    if let Some(state) = docs {
        create_effect(move || {
            let live = state.inspector_open();
            open.set(live);
            if !live {
                owned_open.set(false);
            }
        });
        let close_if_owned = move || {
            if owned_open.peek() {
                owned_open.set(false);
                state.set_inspector_open(false);
            }
        };
        on_cleanup(close_if_owned);
        on_deactivate(close_if_owned);
    }

    let on_flags_change = Callback::new(move |flags: InspectorFlags| {
        let next = flags.is_enabled();
        owned_open.set(next);
        if let Some(state) = docs {
            state.set_inspector_open(next);
        } else {
            open.set(next);
        }
    });

    DemoPanel::new("pg-mod-inspector-root")
        .demo(TicketCard::new(open, on_flags_change))
        .build()
}
