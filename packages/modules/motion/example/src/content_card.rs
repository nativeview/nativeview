//! Content transition card of the Motion showcase: a balance whose changed digits roll
//! (`TransitionText` with `ContentTransition::numeric()`), tabular figures and superscript cents,
//! and a status word that cross-fades (`ContentTransition::opacity()`).

use nativeview_abi::FlexAlign;
use nativeview_motion::content::{ContentTransition, TransitionText};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{use_theme, Button, ButtonSize, ButtonVariant};
use nativeview_view::{component, view, AnyView, View};

use crate::card_style;

/// Starting balance (pence).
pub const START_PENCE: u32 = 3250;

/// `£1,234` and `.56`.
#[must_use]
pub fn money(pence: u32) -> (String, String) {
    let digits = (pence / 100).to_string();
    let mut whole = String::from("£");
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            whole.push(',');
        }
        whole.push(ch);
    }
    (whole, format!(".{:02}", pence % 100))
}

fn button(pence: LocalSignal<u32>, label: &'static str, id: &'static str, next: fn(u32) -> u32) -> AnyView {
    AnyView::new(view! {
        Button(test_id: id, size: ButtonSize::Sm, variant: ButtonVariant::Secondary, on_press: move |()| pence.set(next(pence.peek()))) {
            Text(label)
        }
    })
}

/// Rolling balance and cross-fading status card.
#[component]
pub fn ContentCard() -> impl View {
    let pence = LocalSignal::new(START_PENCE);
    let balance = TransitionText::new(move || money(pence.get()).0, ContentTransition::numeric())
        .segment(move || money(pence.get()).1, TypedStyle::new().superscript())
        .value(move || f64::from(pence.get()))
        .style(move || TypedStyle::new().font_size(44.0).font_weight(700).tabular_nums().color(use_theme().text.primary))
        .test_id("content-balance");
    let status = TransitionText::new(
        move || if pence.get() >= 100_000 { "Goal reached" } else { "Saving up" },
        ContentTransition::opacity(),
    )
    .style(move || TypedStyle::new().font_size(13.0).color(use_theme().text.secondary))
    .test_id("content-status");
    view! {
        Node(test_id: "content-card", style: card_style().gap(10.0)) {
            Node(style: TypedStyle::row().align(FlexAlign::Center).gap(16.0)) {
                {balance}
                {status}
            }
            Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                {button(pence, "+1p", "content-add-penny", |v| v + 1)}
                {button(pence, "+£2.50", "content-add", |v| v + 250)}
                {button(pence, "−£2.50", "content-spend", |v| v.saturating_sub(250))}
                {button(pence, "£999.99", "content-almost", |_| 99_999)}
            }
        }
    }
}
