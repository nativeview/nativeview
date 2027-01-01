//! Compiled source for the docking layout section of `docs/content/guides/ui-components.mdx` and its live demo.

use nativeview_style::{TypedStyle, tw};
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, Node, ScrollProps, Text, View, component, view};

// region: dock_layout
fn workspace() -> DockTreeState<&'static str> {
    let files = DockTreeState::single(vec![DockPanel::new("files", "Files").min_width_px(120.0)]);
    let editor = DockTreeState::single(vec![
        DockPanel::new("main", "main.rs").min_width_px(160.0),
        DockPanel::new("lib", "lib.rs"),
    ]);
    let output = DockTreeState::single(vec![
        DockPanel::new("problems", "Problems").min_height_px(80.0),
        DockPanel::new("terminal", "Terminal"),
    ]);
    let right = DockTreeState::split(Orientation::Vertical, 0.65, editor, output);
    let mut tree = DockTreeState::split(Orientation::Horizontal, 0.28, files, right);
    // Dragged narrower than 80 pixels, the files fold to a spine.
    if let Some((group, _)) = tree.find_panel(&"files") {
        tree.set_group_constraints(group, DockSizeConstraints::NONE.with_collapse_threshold_px(80.0));
    }
    tree
}

#[component]
pub fn EditorWorkspace() -> impl View {
    let dock = use_dock_state(workspace());
    view! {
        DockLayout(dock: dock, test_id: "workspace", render_panel: panel_content)
    }
}
// endregion: dock_layout

fn panel_content(panel: &'static str) -> AnyView {
    let (lines, is_code): (&[&str], bool) = match panel {
        "files" => (&["src", "  lib.rs", "  main.rs", "tests", "Cargo.toml", "README.md"], false),
        "main" => (
            &[
                "use inventory::Stock;",
                "",
                "fn main() {",
                "    let stock = Stock::open(\"stock.db\");",
                "    for item in stock.running_low(10) {",
                "        println!(\"{}: {}\", item.name, item.count);",
                "    }",
                "}",
            ],
            true,
        ),
        "lib" => (
            &["pub struct Item {", "    pub name: String,", "    pub count: u32,", "}"],
            true,
        ),
        "problems" => (&["No problems in this workspace."], false),
        _ => (&["$ cargo run", "Screws M4: 6", "Hinges: 2", "Wood glue: 1"], true),
    };
    let mut text = Node::new().class(tw!("flex-col p-3 gap-1"));
    for line in lines {
        let line = Text(line.replace(' ', "\u{a0}")).class(tw!("text-sm text-foreground whitespace-nowrap"));
        text = text.child(if is_code { line.class(tw!("text-sm text-foreground whitespace-nowrap font-mono")) } else { line });
    }
    AnyView::new(
        Node::new()
            .with(ScrollProps::new())
            .style(TypedStyle::new().width_pct(100.0).height_pct(100.0))
            .child(text),
    )
}

// region: dock_save
/// Writes the layout when something in it changed, and reads it at the next start.
pub fn save(dock: DockHandle<String>) -> Option<Vec<u8>> {
    dock.encode_binary().ok()
}

pub fn restore(saved: &[u8], fallback: DockTreeState<String>) -> DockTreeState<String> {
    DockTreeState::decode_binary(saved).unwrap_or(fallback)
}
// endregion: dock_save
