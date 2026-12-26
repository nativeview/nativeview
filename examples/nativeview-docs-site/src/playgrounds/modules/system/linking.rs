//! `module-linking`: a contact card that opens the browser, the phone, and the mail app.

use nativeview_docs::DemoPanel;

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_linking::{Link, LinkTarget};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, View, component, table_effect, view};

const CONTACT: [(&str, &str, &str); 4] = [
    ("Website", "example.com", "https://example.com"),
    ("Phone", "+1 555 0142", "tel:+15550142"),
    ("Mail", "hello@example.com", "mailto:hello@example.com?subject=Table%20for%20two"),
    ("Directions", "Riva degli Schiavoni", "https://www.openstreetmap.org/?mlat=45.4338&mlon=12.3459#map=17/45.4338/12.3459"),
];

#[component]
pub fn ContactCard() -> impl View {
    let rows: Vec<AnyView> = CONTACT
        .iter()
        .enumerate()
        .map(|(row, &(name, value, url))| {
            AnyView::new(view! {
                Node(
                    test_id: format!("contact-{row}"),
                    with: table_effect(|| (), move |tx, node, ()| {
                        tx.edit::<Link>(node).href(url).target(LinkTarget::Blank);
                    }),
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::SpaceBetween)
                            .gap(12.0)
                            .padding(12.0)
                            .radius(10.0)
                            .background(theme.surface.subtle)
                            .on_hover_with(|on| on.background(theme.surface.raised))
                    },
                ) {
                    Text(name, style: move || TypedStyle::new().font_size(15.0).color(use_theme().text.secondary))
                    Text(value, style: move || TypedStyle::new().font_size(15.0).color(use_theme().status.accent.text))
                }
            })
        })
        .collect();

    view! {
        Node(style: TypedStyle::col().width_px(320.0).max_width_pct(100.0).gap(6.0)) {
            Text(
                "Café Laguna",
                style: move || TypedStyle::new()
                    .font_size(20.0)
                    .font_weight(600)
                    .margin_bottom(8.0)
                    .color(use_theme().text.primary),
            ) {}
            {rows}
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("linking.rs"), "demo")
}

#[component]
pub fn ModuleLinkingDemo() -> impl View {
    DemoPanel::new("pg-mod-linking-root").demo(ContactCard::new()).build()
}
