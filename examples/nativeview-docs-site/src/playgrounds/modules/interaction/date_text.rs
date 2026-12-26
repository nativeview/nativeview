//! `module-date-text`: an auction whose times stay current.

use nativeview_docs::DemoPanel;

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_date_text::{DateText, DateTextMode};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::{Button, use_theme};
use nativeview_view::{Prop, View, component, table_effect, view};

/// A time that keeps itself current. `at` is in seconds since 1970.
#[component]
fn LiveTime(at: Prop<i64>, mode: DateTextMode, test_id: &'static str) -> impl View {
    view! {
        Node(
            test_id: test_id,
            with: table_effect(move || at.get(), move |tx, node, at: &i64| {
                tx.edit::<DateText>(node).target_epoch_s(*at).mode(mode);
            }),
            style: move || TypedStyle::new()
                .font_size(15.0)
                .font_weight(600)
                .tabular_nums()
                .color(use_theme().text.primary),
        ) {}
    }
}

/// `now` reads the clock, in seconds since 1970.
#[component]
pub fn Auction(now: fn() -> i64) -> impl View {
    let opened = now();
    let last_bid = LocalSignal::new((180, opened - 48));
    let label = |text: &'static str| {
        view! {
            Text(
                text,
                style: move || TypedStyle::new().font_size(13.0).color(use_theme().text.secondary),
            )
        }
    };

    view! {
        Node(
            style: move || TypedStyle::col()
                .width_px(300.0)
                .gap(14.0)
                .padding(16.0)
                .radius(16.0)
                .border(1.0, use_theme().border.default),
        ) {
            Text(
                "Film camera, 1968",
                style: move || TypedStyle::new().font_size(17.0).font_weight(600).color(use_theme().text.primary),
            )
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween)) {
                {label("Ends in")}
                LiveTime(at: opened + 2 * 3600 + 15 * 60, mode: DateTextMode::BoundedCountdown, test_id: "auction-ends")
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween)) {
                {label("Time since the last bid")}
                LiveTime(at: move || last_bid.get().1, mode: DateTextMode::Relative, test_id: "auction-last-bid")
            }
            Button(
                label: move || format!("Bid ${}", last_bid.get().0 + 5),
                test_id: "auction-bid",
                on_press: move |()| last_bid.set((last_bid.peek().0 + 5, now())),
            )
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("date_text.rs"), "demo")
}

fn now() -> i64 {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        (js_sys::Date::now() / 1_000.0) as i64
    }
    #[cfg(all(target_arch = "wasm32", not(feature = "web")))]
    {
        (nativeview_abi::wasm_host_clock_ms(nativeview_abi::NV_HOST_CLOCK_WALL_UTC) / 1_000) as i64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        nativeview_engine::WallClock::system().now_epoch_ms(0) / 1_000
    }
}

#[component]
pub fn ModuleDateTextDemo() -> impl View {
    DemoPanel::new("pg-mod-date-text-root").demo(Auction::new(now)).build()
}
