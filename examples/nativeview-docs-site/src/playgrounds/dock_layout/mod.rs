//! Interactive `"dock-layout"` demo: the workspace of `snippets/dock.rs`.

use nativeview_style::{TypedStyle, tw};
use nativeview_view::{Node, View, component};

use super::source::file_region;

#[allow(dead_code)]
#[path = "../../../snippets/dock.rs"]
mod snippet;

/// The `Code` tab: the compiled `dock_layout` region of `snippets/dock.rs`.
pub fn dock_layout_source() -> String {
    file_region("snippets/dock.rs", "dock_layout").to_owned()
}

#[component]
pub fn DockLayoutDemo() -> impl View {
    Node::new()
        .test_id("pg-dock-layout")
        .class(tw!("overflow-hidden rounded-xl border border-border"))
        .style(TypedStyle::new().width_pct(100.0).height_px(420.0))
        .child(snippet::EditorWorkspace::new())
}
