//! OpenType typography card (Overview section): a pocket-money balance whose changed digits roll
//! (`TransitionText` with a numeric content transition), with tabular figures so the width never
//! moves and superscript cents, next to the same amount with proportional figures (unchanged
//! digits glide when widths change), plus numeric variants, fractions, ordinals, small caps,
//! stylistic sets and sub/superscripts, each written once and painted by every host's own text
//! engine.

use nativeview_motion::content::{ContentTransition, TransitionText};
use nativeview_reactive::{CopyProp, LocalSignal};
use nativeview_style::{tw, StyleSpec, TypedStyle};
use nativeview_ui::{use_theme, AttributedText, Button, ButtonSize, ButtonVariant, TextSpan};
use nativeview_view::{component, view, AnyView, Node, Prop, Text, View};

use crate::i18n_copy::copy;
use crate::sections::animation_card::row;
use crate::sections::DemoStage;

/// Amounts the "Next amount" button cycles through (pence): every digit changes; `£999.99` and
/// `+1p` cross into four digits and a grouping separator.
const AMOUNTS: [u32; 5] = [3250, 11_118, 80_888, 4_101, 99_999];

/// `£1,234` and `.56`: the pounds part and the two cent digits.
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

/// A rolling balance line: tabular or proportional figures, cents as a superscript.
fn balance(pence: LocalSignal<u32>, tabular: bool, id: &'static str) -> AnyView {
    let figures = move || {
        let style = TypedStyle::new().font_size(44.0).font_weight(700).color(use_theme().text.primary);
        if tabular { style.tabular_nums() } else { style.proportional_nums() }
    };
    AnyView::new(
        TransitionText::new(move || money(pence.get()).0, ContentTransition::numeric())
            .segment(move || money(pence.get()).1, TypedStyle::new().superscript())
            .value(move || f64::from(pence.get()))
            .style(figures)
            .test_id(id),
    )
}

/// A button changing the balance.
fn amount_button(pence: LocalSignal<u32>, pseudo: CopyProp<bool>, label: &'static str, id: &'static str, next: fn(u32) -> u32) -> AnyView {
    AnyView::new(view! {
        Button(test_id: id, variant: ButtonVariant::Secondary, size: ButtonSize::Sm, on_press: move |()| pence.set(next(pence.peek()))) {
            Text(move || copy(label, pseudo.get()))
        }
    })
}

/// One labelled sample: a caption above `text` styled by `class` at `font_size`
/// (`None` uses `theme.typography.ui.size`).
pub(super) fn labelled_text_sample(
    pseudo: CopyProp<bool>,
    label: &'static str,
    class: StyleSpec,
    text: &'static str,
    id: &'static str,
    font_size: Option<f32>,
) -> AnyView {
    AnyView::new(
        Node::new()
            .style(TypedStyle::new().flex_col().gap(2.0))
            .child(Text(label).style(|| TypedStyle::new().font_size(11.0).color(use_theme().text.tertiary)))
            .child(
                Text(move || copy(text, pseudo.get()))
                    .test_id(id)
                    .class(class)
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(font_size.unwrap_or(theme.typography.ui.size))
                            .color(theme.text.primary)
                    }),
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
    let pence = LocalSignal::new(AMOUNTS[0]);
    let p = pseudo;
    let column = move || TypedStyle::new().flex_col().gap(10.0).min_width_px(260.0);
    let features = vec![
        labelled_text_sample(p, "oldstyle-nums", tw!("oldstyle-nums"), "Since 1984: 3,615 entries", "ks-type-oldstyle", Some(20.0)),
        labelled_text_sample(p, "slashed-zero tabular-nums", tw!("slashed-zero tabular-nums"), "ID 0O0-8008", "ks-type-zero", Some(20.0)),
        labelled_text_sample(p, "diagonal-fractions", tw!("diagonal-fractions"), "1/2 cup · 3/4 mile", "ks-type-fractions", Some(20.0)),
        labelled_text_sample(p, "ordinal", tw!("ordinal"), "1st 2nd 3rd 4th", "ks-type-ordinal", Some(20.0)),
    ];
    let letters = vec![
        labelled_text_sample(p, "font-features-['smcp']", tw!("font-features-['smcp']"), "Small Caps Heading", "ks-type-smcp", Some(20.0)),
        labelled_text_sample(p, "font-features-['c2sc','smcp']", tw!("font-features-['c2sc','smcp']"), "ALL SMALL CAPS", "ks-type-c2sc", Some(20.0)),
        labelled_text_sample(p, "font-features-['ss01']", tw!("font-features-['ss01']"), "a g 1 4 6 9", "ks-type-ss01", Some(20.0)),
        labelled_text_sample(p, "font-features-['liga'_off]", tw!("font-features-['liga'_off]"), "office fluffy", "ks-type-noliga", Some(20.0)),
    ];

    view! {
        DemoStage(test_id: "ks-typography-card", title: move || Some(copy("OpenType typography", pseudo.get()))) {
            Text(
                move || copy("Changed digits roll up or down with the amount; tabular figures keep the width, the cents are a superscript.", pseudo.get()),
                style: move || TypedStyle::new().font_size(12.0).color(use_theme().text.tertiary),
            )
            Node(style: row()) {
                {amount_button(pence, p, "+1p", "ks-type-add-penny", |v| v + 1)}
                {amount_button(pence, p, "+£2.50", "ks-type-add", |v| v + 250)}
                {amount_button(pence, p, "−£2.50", "ks-type-spend", |v| v.saturating_sub(250))}
                {amount_button(pence, p, "Next amount", "ks-type-next", |v| {
                    let i = AMOUNTS.iter().position(|&a| a == v).map_or(0, |i| (i + 1) % AMOUNTS.len());
                    AMOUNTS[i]
                })}
            }
            Node(style: TypedStyle::new().flex_col().gap(4.0)) {
                Text(move || copy("tabular-nums", pseudo.get()), style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.tertiary))
                Node(style: TypedStyle::new().flex_row()) { {balance(pence, true, "ks-type-balance-tabular")} }
                Text(move || copy("proportional-nums", pseudo.get()), style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.tertiary))
                Node(style: TypedStyle::new().flex_row()) { {balance(pence, false, "ks-type-balance-proportional")} }
            }
            {scripts()}
            Node(style: row().align_items(nativeview_abi::FlexAlign::FlexStart).gap(24.0).flex_wrap(nativeview_tables::tables::FlexWrap::Wrap)) {
                Node(style: column) { {features} }
                Node(style: column) { {letters} }
            }
        }
    }
}
