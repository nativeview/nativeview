//! `module-webview`: a web page inside an app that tells the app what was chosen.

use nativeview_docs::DemoPanel;

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app::{use_direct_event, use_direct_host};
use nativeview_reactive::{LocalSignal, create_effect, on_cleanup, untrack};
use nativeview_style::TypedStyle;
use nativeview_ui::{Button, use_theme};
use nativeview_view::{View, component, table_effect, view};
use nativeview_webview::{
    DirectWebViewClient, EVENT_LOAD_END, EVENT_MESSAGE, NV_MOD_WEB_VIEW_SERVICE_ID, WebView, WebViewConfig,
    WebViewDirectEvent,
};

/// `page` is the HTML of a shop system: it sends the name of the pickup point to the app.
#[component]
pub fn PickupPoint(page: &'static str) -> impl View {
    let host = use_direct_host();
    let session = LocalSignal::new(0u32);
    let loaded = LocalSignal::new(false);
    let chosen = LocalSignal::new(String::new());
    let ordered = LocalSignal::new(false);

    // Opens the page as soon as the app has a web view.
    let opener = host.clone();
    create_effect(move || {
        let _ = opener.binding_revision();
        untrack(|| {
            let Some(client) = opener.client::<DirectWebViewClient>().filter(|_| session.peek() == 0) else { return };
            let config = WebViewConfig { javascript_enabled: true, ephemeral: true, ..WebViewConfig::default() };
            if let Ok(id) = client.create_session(config) {
                session.set(id);
                let _ = client.load_html(id, page, None);
            }
        });
    });

    use_direct_event(NV_MOD_WEB_VIEW_SERVICE_ID, EVENT_LOAD_END, move |event| {
        if let Some(WebViewDirectEvent::LoadEnd { session_id, .. }) = WebViewDirectEvent::read_direct(EVENT_LOAD_END, event)
            && session_id == session.peek()
        {
            loaded.set(true);
        }
    });
    use_direct_event(NV_MOD_WEB_VIEW_SERVICE_ID, EVENT_MESSAGE, move |event| {
        if let Some(WebViewDirectEvent::Message { session_id, body }) = WebViewDirectEvent::read_direct(EVENT_MESSAGE, event)
            && session_id == session.peek()
        {
            chosen.set(body.to_owned());
            ordered.set(false);
        }
    });

    // Tells the page about the appearance of the app, now and whenever it changes.
    let sender = host.clone();
    create_effect(move || {
        let appearance = if use_theme().is_dark() { "dark" } else { "light" };
        if loaded.get()
            && let Some(client) = sender.client::<DirectWebViewClient>()
        {
            let _ = client.post_message(session.peek(), appearance);
        }
    });

    on_cleanup(move || {
        if let Some(client) = host.client::<DirectWebViewClient>().filter(|_| session.peek() != 0) {
            let _ = client.close_session(session.peek());
        }
    });

    view! {
        Node(style: TypedStyle::col().width_px(320.0).max_width_pct(100.0).gap(12.0)) {
            Node(
                test_id: "pickup-page",
                with: table_effect(move || session.get(), |tx, node, &id| {
                    tx.edit::<WebView>(node).session_id(nativeview_webview::WebViewSessionId(id));
                }),
                style: move || TypedStyle::new()
                    .width_pct(100.0)
                    .height_px(228.0)
                    .radius(12.0)
                    .overflow_clip()
                    .border(1.0, use_theme().border.default),
            ) {}
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).gap(12.0)) {
                Text(
                    move || {
                        let place = chosen.get();
                        if ordered.get() {
                            format!("Ordered to {place}")
                        } else if place.is_empty() {
                            "Choose a pickup point".to_owned()
                        } else {
                            place
                        }
                    },
                    test_id: "pickup-chosen",
                    style: move || TypedStyle::new().font_size(15.0).color(use_theme().text.primary),
                )
                Button(
                    label: "Order",
                    test_id: "pickup-order",
                    disabled: move || chosen.get().is_empty() || ordered.get(),
                    on_press: move |()| ordered.set(true),
                )
            }
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("webview.rs"), "demo")
}

#[component]
pub fn ModuleWebviewDemo() -> impl View {
    DemoPanel::new("pg-mod-webview-root")
        .demo(PickupPoint::new(include_str!("../../../../assets/media/pickup.html")))
        .build()
}
