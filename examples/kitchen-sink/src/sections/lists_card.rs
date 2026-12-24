//! Lists card (Overview section): ordered, unordered and custom-marker lists on the engine's
//! list primitive. Markers are numbered by the engine, so adding a step renumbers every item,
//! reversing counts down, and the inside / outside toggle moves every marker at once.

use nativeview_reactive::LocalSignal;
use nativeview_style::{tw, TypedStyle};
use nativeview_tables::tables::{ListStylePosition, ListStyleType};
use nativeview_ui::{use_theme, Button, ButtonSize, ButtonVariant};
use nativeview_view::{
    component, view, AnyView, AriaProps, For, ListItem, OrderedList, Prop, Text, UnorderedList,
    View,
};

use crate::i18n_copy::copy;
use crate::sections::animation_card::row;
use crate::sections::DemoStage;

const STEPS: [&str; 6] = [
    "Clone the repository",
    "Install the toolchain",
    "Run the kitchen sink",
    "Open the Lists card",
    "Add another step",
    "Reverse the order",
];

/// Items lay out as a wrapping row, so an inside marker sits before the text on its line.
fn row_item() -> nativeview_view::Node {
    ListItem().class(tw!("flex-row flex-wrap items-baseline"))
}

fn item(label: String) -> AnyView {
    AnyView::new(row_item().child(Text(label)))
}

/// Columns share the row from one definite width. An automatic one depends on the nested list,
/// whose `width: 100%` has no size to refer to while the column is measured: CSS takes its content,
/// Yoga the whole row.
fn column() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::new()
        .flex_col()
        .gap(6.0)
        .padding_left(28.0)
        .min_width_px(200.0)
        .flex_basis_px(200.0)
        .flex_grow(1.0)
        .font_size(theme.typography.ui.size)
        .color(theme.text.primary)
}

/// Overview card: nested ordered / unordered lists, `start`, `reversed`, marker templates and
/// colors, and live renumbering.
#[component]
pub fn ListsCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let t = move |s: &'static str| move || copy(s, pseudo.get());
    let steps = LocalSignal::new(3usize);
    let reversed = LocalSignal::new(false);
    let inside = LocalSignal::new(false);

    let ordered = OrderedList()
        .test_id("ks-lists-ordered")
        .aria(AriaProps::new().reversed(move || reversed.get()))
        .style(move || {
            column()
                .list_style_type(ListStyleType::Decimal)
                .list_style_position(if inside.get() { ListStylePosition::Inside } else { ListStylePosition::Outside })
        })
        .child(For::new(
            move || (0..steps.get()).collect::<Vec<_>>(),
            |&i| i,
            move |i| {
                let i = i.with(|i| *i);
                let label = STEPS[i % STEPS.len()];
                let li = row_item().test_id(format!("ks-lists-step-{i}")).child(Text(move || copy(label, pseudo.get())));
                if i != 1 {
                    return li;
                }
                // A nested unordered list keeps its own bullets and counter.
                li.child(
                    UnorderedList()
                        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(4.0).padding_left(20.0).list_style_type(ListStyleType::Circle))
                        .children(vec![item("rustup".into()), item("Xcode / Android SDK".into())]),
                )
            },
        ));

    let roman = OrderedList()
        .test_id("ks-lists-roman")
        .aria(AriaProps::new().list_start(Some(4)))
        .class(tw!("list-[upper-roman] marker:text-sky-600"))
        .style(column)
        .children(vec![item("Fourth".into()), item("Fifth".into()), item("Sixth".into())]);

    let custom = OrderedList()
        .test_id("ks-lists-template")
        .style(move || {
            column()
                .list_style_type(ListStyleType::LowerAlpha)
                .list_marker("Part {n} — ")
                .marker_color(use_theme().status.accent.text)
                .padding_left(76.0)
        })
        .children(vec![item("Layout".into()), item("Paint".into()), item("Semantics".into())]);

    let bullets = UnorderedList()
        .test_id("ks-lists-bullets")
        .class(tw!("list-[square] marker:text-emerald-600"))
        .style(column)
        .children(vec![item("Square bullets".into()), item("Marker color".into()), item("No marker text in the accessibility tree".into())]);

    view! {
        DemoStage(test_id: "ks-lists-card", title: move || Some(copy("Lists", pseudo.get()))) {
            Text(
                t("Engine-numbered list markers: start, reversed, nested lists, marker templates and colors."),
                style: move || TypedStyle::new().font_size(12.0).color(use_theme().text.tertiary),
            )
            Node(style: row()) {
                Button(test_id: "ks-lists-add", variant: ButtonVariant::Secondary, size: ButtonSize::Sm,
                    on_press: move |()| steps.set((steps.peek() + 1).min(STEPS.len()))) {
                    Text(t("Add step"))
                }
                Button(test_id: "ks-lists-remove", variant: ButtonVariant::Secondary, size: ButtonSize::Sm,
                    on_press: move |()| steps.set(steps.peek().saturating_sub(1).max(1))) {
                    Text(t("Remove step"))
                }
                Button(test_id: "ks-lists-reverse", variant: ButtonVariant::Secondary, size: ButtonSize::Sm,
                    on_press: move |()| reversed.set(!reversed.peek())) {
                    Text(move || copy(if reversed.get() { "Count up" } else { "Count down" }, pseudo.get()))
                }
                Button(test_id: "ks-lists-position", variant: ButtonVariant::Secondary, size: ButtonSize::Sm,
                    on_press: move |()| inside.set(!inside.peek())) {
                    Text(move || copy(if inside.get() { "Markers outside" } else { "Markers inside" }, pseudo.get()))
                }
            }
            Node(style: row().align_items(nativeview_abi::FlexAlign::FlexStart).gap(24.0)) {
                {ordered}
                {roman}
                {custom}
                {bullets}
            }
        }
    }
}
