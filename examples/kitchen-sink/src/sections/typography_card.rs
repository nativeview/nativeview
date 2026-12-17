//! OpenType typography card (Overview section): a balance whose digits are tabular figures and
//! whose cents are a superscript, so changing the amount never moves its width, next to the same
//! amount with proportional figures, plus numeric variants, fractions, ordinals, small caps,
//! stylistic sets and sub/superscripts, each written once and painted by every host's own text
//! engine.

use nativeview_reactive::{CopyProp, LocalSignal};
use nativeview_style::{tw, StyleSpec, TypedStyle};
use nativeview_ui::{use_theme, AttributedText, Button, ButtonSize, ButtonVariant, TextSpan};
use nativeview_view::{component, view, AnyView, Node, Prop, Text, View};

use crate::i18n_copy::copy;
use crate::sections::animation_card::row;
use crate::sections::DemoStage;

/// Amounts the "Next amount" button cycles through (pence): every digit changes, the width does not.
const AMOUNTS: [u32; 5] = [3250, 11_118, 80_888, 4_101, 99_999];

/// `£1,234.56` split into the pounds part and the two cent digits.
fn money(pence: u32) -> (String, String) {
    let pounds = pence / 100;
    let mut whole = String::new();
    let digits = pounds.to_string();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            whole.push(',');
        }
        whole.push(ch);
    }
    (format!("£{whole}"), format!(".{:02}", pence % 100))
}

/// A balance line: tabular or proportional figures, cents as a superscript.
fn balance(index: LocalSignal<usize>, tabular: bool, id: &'static str) -> AnyView {
    let figures = move || {
        let style = TypedStyle::new().font_weight(700);
        if tabular { style.tabular_nums() } else { style.proportional_nums() }
    };
    AnyView::new(view! {
        AttributedText(test_id: id, font_size: 44.0, nv_style: figures()) {
            TextSpan(text: move || money(AMOUNTS[index.get()]).0)
            TextSpan(text: move || money(AMOUNTS[index.get()]).1, nv_style: TypedStyle::new().superscript())
        }
    })
}

/// One labelled sample: the `tw!` classes as a caption, then `text` styled by them.
fn sample(pseudo: CopyProp<bool>, label: &'static str, class: StyleSpec, text: &'static str, id: &'static str) -> AnyView {
    let theme = use_theme();
    AnyView::new(
        Node::new()
            .style(TypedStyle::new().flex_col().gap(2.0))
            .child(Text(label).style(TypedStyle::new().font_size(11.0).color(theme.text.tertiary)))
            .child(
                Text(move || copy(text, pseudo.get()))
                    .test_id(id)
                    .class(class)
                    .style(TypedStyle::new().font_size(20.0).color(theme.text.primary)),
            ),
    )
}

/// Inline sub/superscripts inside running text: `x²`, `H₂O`, a footnote marker.
fn scripts() -> AnyView {
    AnyView::new(view! {
        AttributedText(test_id: "ks-type-scripts", font_size: 20.0) {
            TextSpan(text: "E = mc")
            TextSpan(text: "2", nv_style: TypedStyle::new().superscript())
            TextSpan(text: " · H")
            TextSpan(text: "2", nv_style: TypedStyle::new().subscript())
            TextSpan(text: "O · Footnote")
            TextSpan(text: "[1]", nv_style: TypedStyle::new().superscript())
        }
    })
}

/// Overview card: OpenType features and superscripts.
#[component]
pub fn TypographyCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let index = LocalSignal::new(0usize);
    let p = pseudo;
    let column = move || TypedStyle::new().flex_col().gap(10.0).min_width_px(260.0);
    let features = vec![
        sample(p, "oldstyle-nums", tw!("oldstyle-nums"), "Since 1984: 3,615 entries", "ks-type-oldstyle"),
        sample(p, "slashed-zero tabular-nums", tw!("slashed-zero tabular-nums"), "ID 0O0-8008", "ks-type-zero"),
        sample(p, "diagonal-fractions", tw!("diagonal-fractions"), "1/2 cup · 3/4 mile", "ks-type-fractions"),
        sample(p, "ordinal", tw!("ordinal"), "1st 2nd 3rd 4th", "ks-type-ordinal"),
    ];
    let letters = vec![
        sample(p, "font-features-['smcp']", tw!("font-features-['smcp']"), "Small Caps Heading", "ks-type-smcp"),
        sample(p, "font-features-['c2sc','smcp']", tw!("font-features-['c2sc','smcp']"), "ALL SMALL CAPS", "ks-type-c2sc"),
        sample(p, "font-features-['ss01']", tw!("font-features-['ss01']"), "a g 1 4 6 9", "ks-type-ss01"),
        sample(p, "font-features-['liga'_off]", tw!("font-features-['liga'_off]"), "office fluffy", "ks-type-noliga"),
    ];

    view! {
        DemoStage(test_id: "ks-typography-card", title: move || Some(copy("OpenType typography", pseudo.get()))) {
            Text(
                move || copy("Tabular figures keep a changing amount the same width; the cents are a superscript.", pseudo.get()),
                style: move || TypedStyle::new().font_size(12.0).color(use_theme().text.tertiary),
            )
            Node(style: row()) {
                Button(test_id: "ks-type-next", variant: ButtonVariant::Secondary, size: ButtonSize::Sm,
                    on_press: move |()| index.set((index.peek() + 1) % AMOUNTS.len())) {
                    Text(move || copy("Next amount", pseudo.get()))
                }
            }
            Node(style: TypedStyle::new().flex_col().gap(4.0)) {
                Text(move || copy("tabular-nums", pseudo.get()), style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.tertiary))
                Node(style: TypedStyle::new().flex_row()) { {balance(index, true, "ks-type-balance-tabular")} }
                Text(move || copy("proportional-nums", pseudo.get()), style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.tertiary))
                Node(style: TypedStyle::new().flex_row()) { {balance(index, false, "ks-type-balance-proportional")} }
            }
            {scripts()}
            Node(style: row().align_items(nativeview_abi::FlexAlign::FlexStart).gap(24.0).flex_wrap(nativeview_tables::tables::FlexWrap::Wrap)) {
                Node(style: column) { {features} }
                Node(style: column) { {letters} }
            }
        }
    }
}
