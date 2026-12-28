//! Compiled source for the code blocks on `docs/content/guides/styling.mdx`.

use nativeview_style::tw;
use nativeview_view::{Node, Text, View, component};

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
