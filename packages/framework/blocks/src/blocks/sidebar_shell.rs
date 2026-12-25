//! Starter block: Responsive application sidebar shell (`sidebar-shell`).
//! Composes `nativeview_ui::Separator`.

use nativeview_style::tw;
use nativeview_ui::{Orientation, Separator};
use nativeview_view::{component, AnyView, Node, View};

/// Responsive sidebar + main workspace layout shell separated by a vertical [`Separator`].
#[component]
pub fn SidebarShell(sidebar: AnyView, content: AnyView) -> impl View {
    Node::new()
        .data_slot("sidebar-shell")
        .class(tw!("flex-row w-full h-full bg-background text-foreground"))
        .child(
            Node::new()
                .data_slot("sidebar-rail")
                .class(tw!("flex-col w-60 shrink-0 gap-2 p-4 bg-surface"))
                .child(sidebar),
        )
        .child(
            Separator::builder()
                .orientation(Orientation::Vertical)
                .build(),
        )
        .child(
            Node::new()
                .data_slot("sidebar-main")
                .class(tw!("flex-col flex-1 min-w-0 p-6"))
                .child(content),
        )
}
