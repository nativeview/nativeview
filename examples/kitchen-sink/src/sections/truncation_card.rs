//! Text truncation card (Overview section): `truncate`, `line-clamp-*` and what marks the cut
//! (`text-ellipsis`, `text-clip`, a custom `text-overflow-[…]` token) side by side in a box
//! whose width toggles, so every host re-cuts the same text live.

use nativeview_reactive::LocalSignal;
use nativeview_style::{tw, TypedStyle};
use nativeview_ui::{use_theme, Button, ButtonSize, ButtonVariant};
use nativeview_view::{component, view, Node, Prop, Text, View};

use crate::i18n_copy::copy;
use crate::sections::animation_card::row;
use crate::sections::typography_card::labelled_text_sample;
use crate::sections::DemoStage;

const LINE: &str = "The quick brown fox jumps over the lazy dog near the riverbank";
const PARAGRAPH: &str = "Text that does not fit its line clamp ends at a cut. The mark at the cut is the platform ellipsis, nothing at all, or any string you choose, measured by each platform's own text engine.";
const MIXED: &str = "Emoji 👨‍👩‍👧‍👦 and flags 🇩🇪🇯🇵 are never split · שלום עולם";

/// Overview card: single-line and multi-line truncation with ellipsis, clip and custom tokens.
#[component]
pub fn TruncationCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let wide = LocalSignal::new(false);
    let p = pseudo;
    let column = move || {
        TypedStyle::new()
            .flex_col()
            .gap(10.0)
            .width_px(if wide.get() { 360.0 } else { 220.0 })
            .padding(10.0)
            .border(1.0, use_theme().border.subtle)
            .border_radius(8.0)
    };
    let single = vec![
        labelled_text_sample(p, "truncate", tw!("truncate"), LINE, "ks-trunc-ellipsis", None),
        labelled_text_sample(p, "truncate text-clip", tw!("truncate text-clip"), LINE, "ks-trunc-clip", None),
        labelled_text_sample(p, "truncate text-overflow-[…_more]", tw!("truncate text-overflow-[…_more]"), LINE, "ks-trunc-token", None),
        labelled_text_sample(p, "truncate text-overflow-[›]", tw!("truncate text-overflow-[›]"), MIXED, "ks-trunc-mixed", None),
    ];
    let multi = vec![
        labelled_text_sample(p, "line-clamp-2", tw!("line-clamp-2"), PARAGRAPH, "ks-clamp-ellipsis", None),
        labelled_text_sample(p, "line-clamp-2 text-clip", tw!("line-clamp-2 text-clip"), PARAGRAPH, "ks-clamp-clip", None),
        labelled_text_sample(p, "line-clamp-3 text-overflow-[…_Read_more]", tw!("line-clamp-3 text-overflow-[…_Read_more]"), PARAGRAPH, "ks-clamp-token", None),
    ];

    view! {
        DemoStage(test_id: "ks-truncation-card", title: move || Some(copy("Text truncation", pseudo.get()))) {
            Text(
                move || copy("Line clamps and the mark at their cut: ellipsis, clip or a custom token.", pseudo.get()),
                style: move || TypedStyle::new().font_size(12.0).color(use_theme().text.tertiary),
            )
            Node(style: row()) {
                Button(test_id: "ks-trunc-width", variant: ButtonVariant::Secondary, size: ButtonSize::Sm,
                    on_press: move |()| wide.set(!wide.peek())) {
                    Text(move || copy(if wide.get() { "Narrow" } else { "Widen" }, pseudo.get()))
                }
            }
            Node(style: row().align_items(nativeview_abi::FlexAlign::FlexStart).gap(24.0)) {
                Node(style: column) { {single} }
                Node(style: column) { {multi} }
            }
        }
    }
}
