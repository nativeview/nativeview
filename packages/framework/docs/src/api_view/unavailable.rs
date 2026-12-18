//! Shared "not available in `<language>`" cards and language-switch pills for `/api` views.

use nativeview_abi::FlexAlign;
use nativeview_mdx::ApiLanguage;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_ui::{link_href_modifier, use_theme, with_subtle_nav_states};
use nativeview_view::{AnyView, AriaProps, Node, Text, View, component};

use crate::render::focusable_mod;
use crate::shell::Breadcrumbs;
use crate::state::{DocsLanguage, DocsState, navigate_to, use_docs_state};
use crate::tokens::{control_radius, row_radius, text};

/// Compact pill showing the active SDK language in API headings and cards.
#[component]
pub(crate) fn ApiLanguagePill(language: DocsLanguage) -> impl View {
    Node::new()
        .test_id(format!("docs-api-lang-pill-{}", language.as_str()))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_shrink(0.0)
                .padding_xy(8.0, 2.0)
                .radius(5.0)
                .bg(theme.status.accent.subtle)
                .border(1.0, theme.status.accent.border)
        })
        .child(Text(language.label()).style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.caption.size)
                .font_weight(600)
                .color(theme.status.accent.text)
        }))
}

/// Interactive row of language buttons switching the site's [`DocsLanguage`] to an available language.
pub(crate) fn available_language_pills(state: DocsState, languages: &[ApiLanguage]) -> Option<AnyView> {
    if languages.is_empty() {
        return None;
    }
    let pills: Vec<AnyView> = languages
        .iter()
        .copied()
        .map(|lang| {
            let docs_lang = DocsLanguage::from_api(lang);
            let label = docs_lang.label();
            AnyView::new(
                Node::new()
                    .test_id(format!("docs-api-switch-lang-{}", docs_lang.as_str()))
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::Button)
                            .label(format!("Switch API reference to {label}")),
                    )
                    .with(focusable_mod())
                    .style(move || {
                        let theme = use_theme();
                        with_subtle_nav_states(
                            TypedStyle::new()
                                .padding_xy(10.0, 4.0)
                                .radius(row_radius(&theme))
                                .bg(theme.surface.subtle)
                                .border(1.0, theme.border.default),
                            &theme,
                            false,
                        )
                    })
                    .on_press(move |_| state.set_language(docs_lang))
                    .child(Text(label).style(move || {
                        let theme = use_theme();
                        text(theme.typography.caption.size, 600, theme.text.link)
                    })),
            )
        })
        .collect();

    Some(AnyView::new(
        Node::new()
            .style(
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(8.0)
                    .padding_top(4.0),
            )
            .child(Text("Available in:").style(move || {
                let theme = use_theme();
                text(theme.typography.caption.size, 600, theme.text.secondary)
            }))
            .children(pills),
    ))
}

/// Reusable empty-state panel rendered when a crate or item has no API in `language`.
#[component]
pub(crate) fn ApiUnavailableCard(
    test_id: String,
    title: String,
    detail: String,
    available: Vec<ApiLanguage>,
    #[prop(default)]
    back_label: Option<String>,
    #[prop(default)]
    back_route: Option<String>,
) -> impl View {
    let state = use_docs_state();
    let config = state.config();
    let pills = available_language_pills(state, &available);
    let back_link = back_route.map(|content_route| {
        let target = config.docs_route_for_content(&content_route);
        let href = config.resolve_href(target.as_str());
        let label = back_label.unwrap_or_else(|| "← Back to API Reference".to_owned());
        Node::new()
            .test_id("docs-api-unavailable-back")
            .aria(AriaProps::new().role(AriaRole::Link).label(label.clone()))
            .with(focusable_mod())
            .with(link_href_modifier(href))
            .on_press(move |_| navigate_to(state, target.clone()))
            .child(Text(label).style(move || {
                let theme = use_theme();
                text(theme.typography.ui.size, 600, theme.text.link)
            }))
    });

    Node::new()
        .test_id(test_id)
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .gap(10.0)
                .padding(20.0)
                .radius(control_radius(&theme))
                .bg(theme.surface.base)
                .border(1.0, theme.border.default)
        })
        .child(Text(title).style(move || {
            let theme = use_theme();
            text(theme.typography.body.size, 600, theme.text.primary)
        }))
        .child(Text(detail).style(move || {
            let theme = use_theme();
            text(theme.typography.ui.size, 400, theme.text.secondary).line_height_ratio(1.5)
        }))
        .child(pills)
        .child(back_link)
}

/// Full-page unavailable state when navigating to `/api/<crate>/<kind>.<Item>` in a language
/// where that crate or item does not exist.
#[component]
pub(crate) fn ApiItemUnavailableView(
    crate_name: String,
    crate_route: String,
    crate_available_in_lang: bool,
    item_name: String,
    language: DocsLanguage,
    available_languages: Vec<ApiLanguage>,
) -> impl View {
    let lang_label = language.label();
    let (title, detail, back_label, back_route) = if crate_available_in_lang {
        (
            format!("{item_name} is not available in {lang_label}"),
            format!(
                "`{crate_name}` has a {lang_label} API, but `{item_name}` does not exist under this path in {lang_label}."
            ),
            Some(format!("← View {crate_name} in {lang_label}")),
            Some(crate_route),
        )
    } else {
        (
            format!("{crate_name} is not available in {lang_label}"),
            format!(
                "No {lang_label} API items are indexed for `{crate_name}` (including `{item_name}`)."
            ),
            Some("← Back to API Reference".to_owned()),
            Some("/api".to_owned()),
        )
    };

    Node::new()
        .test_id("docs-api-item-unavailable")
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(14.0))
        .child(Breadcrumbs::new())
        .child(
            ApiUnavailableCard::new(
                "docs-api-unavailable-card".to_owned(),
                title,
                detail,
                available_languages,
            )
            .back_label(back_label)
            .back_route(back_route),
        )
}
