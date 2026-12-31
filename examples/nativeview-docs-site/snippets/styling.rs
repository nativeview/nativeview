//! Compiled source for the code blocks on `docs/content/guides/styling.mdx`.

use nativeview_reactive::LocalSignal;
use nativeview_style::tw;
use nativeview_ui::prelude::Button;
use nativeview_view::{AnyView, Node, Text, View, component, scroll_to, table_effect};

// region: fading_edges
#[component]
pub fn TopicStrip() -> impl View {
    let mut row = Node::new().class(tw!(
        "flex-row gap-2 overflow-x-auto scrollbar-none fading-edge-5 scroll-px-5 md:fading-edge-6"
    ));
    for label in ["Overview", "Deployments", "Analytics", "Domains", "Webhooks", "Billing"] {
        row = row.child(
            Node::new()
                .class(tw!("shrink-0 whitespace-nowrap rounded-full border border-border px-3 py-1 text-sm"))
                .child(Text(label)),
        );
    }
    row
}
// endregion: fading_edges

// region: scroll_to
#[component]
pub fn Notes(notes: Vec<String>) -> impl View {
    let taps = LocalSignal::new(0u32);
    let list = Node::new().class(tw!("flex-col gap-2 h-64 overflow-y-auto")).with(table_effect(
        move || taps.get(),
        |tx, node, &taps: &u32| {
            if taps > 0 {
                scroll_to(tx, node, None, Some(0.0));
            }
        },
    ));
    let list = notes.into_iter().fold(list, |list, note| list.child(Text(note)));
    let to_the_start = Button::builder()
        .on_press(move |()| taps.with_mut(|taps| *taps += 1))
        .children(AnyView::new(Text("Back to the start")))
        .build();
    Node::new().class(tw!("flex-col gap-3")).child(list).child(to_the_start)
}
// endregion: scroll_to
