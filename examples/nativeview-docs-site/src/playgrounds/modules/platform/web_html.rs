//! `module-web-html`: questions the browser folds and searches itself.

use nativeview_docs::DemoPanel;

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_svg::SvgPicture;
use nativeview_svg_macros::svg_picture;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::Display;
use nativeview_ui::{Icon, IconSize, IconSource, use_theme};
use nativeview_view::{AnyView, View, component, table_fn, view};
use nativeview_web_html::{HtmlSemantics, RawHtml, SemanticElement};

const DOWN: SvgPicture = svg_picture!("assets/media/chevron-down.svg");

#[component]
pub fn Questions() -> impl View {
    let text = move || TypedStyle::new().font_size(15.0).color(use_theme().text.secondary);

    view! {
        Node(style: TypedStyle::col().width_px(320.0).max_width_pct(100.0).gap(10.0)) {
            Question(title: "Do you ship abroad?", test_id: "question-ship") {
                Text("Yes, to every country in Europe. A parcel takes three to five days.", style: text)
            }
            Question(title: "How do I say the name of your tea?", test_id: "question-name") {
                // `<ruby>` puts the reading above the word. Only write HTML you trust.
                RawHtml(
                    "It is <ruby>抹茶<rt>matcha</rt></ruby>, which means ground tea.",
                    style: move || TypedStyle::new()
                        .display(Display::Block)
                        .font_size(15.0)
                        .color(use_theme().text.secondary),
                )
            }
            Question(title: "Can I send it back?", test_id: "question-return") {
                Text("Within 30 days, if the tin is closed.", style: text)
            }
        }
    }
}

/// `<details>` with its `<summary>`: opens with a click or the keyboard, without a script.
#[component]
fn Question(title: &'static str, test_id: &'static str, children: AnyView) -> impl View {
    view! {
        Node(
            test_id: test_id,
            with: table_fn(|tx, node| {
                tx.edit::<HtmlSemantics>(node).element(Some(SemanticElement::Details));
            }),
            style: move || TypedStyle::new()
                .display(Display::Block)
                .padding_xy(14.0, 10.0)
                .radius(12.0)
                .border(1.0, use_theme().border.default),
        ) {
            Node(
                test_id: format!("{test_id}-title"),
                with: table_fn(|tx, node| {
                    tx.edit::<HtmlSemantics>(node).element(Some(SemanticElement::Summary));
                }),
                style: move || TypedStyle::row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .cursor(CursorKind::Pointer)
                    .color(use_theme().text.primary),
            ) {
                Text(title, style: TypedStyle::new().font_size(15.0).font_weight(600))
                Icon(icon: IconSource::from(DOWN), size: IconSize::Px(18.0))
            }
            Node(style: TypedStyle::col().padding_top(8.0)) {
                {children}
            }
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("web_html.rs"), "demo")
}

#[component]
pub fn ModuleWebHtmlDemo() -> impl View {
    DemoPanel::new("pg-mod-web-html-root").demo(Questions::new()).build()
}
