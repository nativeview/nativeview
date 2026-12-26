//! `module-share`: an event that is passed on through the share sheet, or as a copied link.

use nativeview_docs::DemoPanel;

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app::use_direct_host;
use nativeview_clipboard::DirectClipboardClient;
use nativeview_reactive::{LocalSignal, SharedSignal, create_effect, use_shared_signal};
use nativeview_share::{DirectShareClient, ShareOutcome, SharePayload};
use nativeview_style::TypedStyle;
use nativeview_ui::{Button, use_theme};
use nativeview_view::{View, component, view};

const LINK: &str = "https://example.com/events/jazz-in-the-park";

#[component]
pub fn EventCard() -> impl View {
    let host = use_direct_host();
    let sheet = LocalSignal::new(false);
    let status = LocalSignal::new("");

    // Not every system has a share sheet: Firefox on a computer has none.
    let asked = host.clone();
    create_effect(move || {
        let _ = asked.binding_revision();
        sheet.set(asked.client::<DirectShareClient>().is_some_and(|share| share.can_share() == Ok(true)));
    });

    let outcome = SharedSignal::new(None::<ShareOutcome>);
    let settled = use_shared_signal(&outcome);
    create_effect(move || {
        if let Some(outcome) = settled.get() {
            status.set(if outcome == ShareOutcome::Completed { "Shared" } else { "" });
        }
    });

    let press = move |()| {
        if sheet.peek() {
            let Some(share) = host.client::<DirectShareClient>() else { return };
            let outcome = outcome.clone();
            let event = SharePayload::url(LINK).with_title("Jazz in the Park").with_text("Saturday, 7 PM. Coming?");
            share.share(event, Box::new(move |result| _ = outcome.set(result.ok().map(|result| result.outcome))));
        } else if let Some(clipboard) = host.client::<DirectClipboardClient>() {
            let copied = clipboard.write_text(LINK).is_ok();
            status.set(if copied { "Link copied" } else { "Could not copy the link" });
        }
    };

    view! {
        Node(
            style: move || TypedStyle::col()
                .width_px(300.0)
                .max_width_pct(100.0)
                .gap(16.0)
                .padding(18.0)
                .radius(16.0)
                .border(1.0, use_theme().border.default)
                .background(use_theme().surface.subtle),
        ) {
            Node(style: TypedStyle::col().gap(4.0)) {
                Text(
                    "Saturday, 7 PM",
                    style: move || TypedStyle::new().font_size(13.0).color(use_theme().text.secondary),
                )
                Text(
                    "Jazz in the Park",
                    style: move || TypedStyle::new().font_size(20.0).font_weight(600).color(use_theme().text.primary),
                )
                Text(
                    "Riverside stage, free entry",
                    style: move || TypedStyle::new().font_size(15.0).color(use_theme().text.secondary),
                )
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween)) {
                Text(
                    move || status.get(),
                    test_id: "event-status",
                    style: move || TypedStyle::new().font_size(14.0).color(use_theme().text.secondary),
                )
                Button(
                    label: move || if sheet.get() { "Share" } else { "Copy link" },
                    test_id: "event-share",
                    on_press: press,
                )
            }
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("share.rs"), "demo")
}

#[component]
pub fn ModuleShareDemo() -> impl View {
    DemoPanel::new("pg-mod-share-root").demo(EventCard::new()).build()
}
