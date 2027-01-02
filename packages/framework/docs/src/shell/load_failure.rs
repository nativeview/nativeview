//! Says why a page or the search index is not there, with a button that loads it again.

use nativeview_abi::FlexAlign;
use nativeview_reactive::Callback;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaRole;
use nativeview_ui::{Button, ButtonSize, ButtonVariant, link_href_modifier, use_theme};
use nativeview_view::{AnyView, AriaProps, Node, Show, Text, View, component};

use crate::render::{focusable_mod, html_hard_nav_mod};
use crate::state::{DocsState, RemoteLoad, RemoteLoadError};
use crate::tokens::text;

/// The button stays in place while the next attempt runs, so that the keyboard focus does too.
#[component]
pub(crate) fn LoadFailure(
    state: DocsState,
    test_id: &'static str,
    title: String,
    load: fn(&DocsState) -> RemoteLoad,
) -> impl View {
    let strings = state.ui_strings();
    let reload_label = strings.reload_page.clone();
    let retry_label = strings.try_again.clone();
    let is_outdated = move || load(&state).error().is_some_and(RemoteLoadError::is_outdated);
    Node::new()
        .test_id(test_id)
        .aria(AriaProps::new().role(AriaRole::Alert))
        .style(TypedStyle::new().width_pct(100.0).flex_col().align_items(FlexAlign::FlexStart).gap(12.0))
        .child(
            Node::new()
                .style(TypedStyle::new().flex_col().gap(4.0))
                .child(Text(title).style(move || {
                    let theme = use_theme();
                    text(theme.typography.body.size, 600, theme.text.primary)
                }))
                .child(
                    Text(move || load(&state).error().map_or_else(String::new, |e| e.explanation(&strings).to_owned()))
                        .style(move || {
                            let theme = use_theme();
                            text(theme.typography.ui.size, 400, theme.text.secondary).line_height_ratio(1.5)
                        }),
                ),
        )
        .child(
            Show::new(is_outdated, move || reload_link(state, test_id, reload_label.clone())).fallback(move || {
                Button::builder()
                    .test_id(format!("{test_id}-retry"))
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::Sm)
                    .loading(move || matches!(load(&state), RemoteLoad::Retrying(_)))
                    .on_press(Callback::new(move |()| {
                        state.retry_failed_loads();
                    }))
                    .children(AnyView::new(Text(retry_label.clone())))
                    .build()
            }),
        )
}

fn reload_link(state: DocsState, test_id: &'static str, label: String) -> impl View {
    let href = state.with_untracked(|s| s.config.resolve_href(s.active_route.as_str()));
    Node::new()
        .test_id(format!("{test_id}-reload"))
        .aria(AriaProps::new().role(AriaRole::Link).label(label.clone()))
        .with(focusable_mod())
        .with(link_href_modifier(href))
        .with(html_hard_nav_mod(true))
        .child(Text(label).style(move || {
            let theme = use_theme();
            text(theme.typography.ui.size, 600, theme.text.link)
        }))
}
