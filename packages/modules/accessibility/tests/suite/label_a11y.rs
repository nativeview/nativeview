//! A text node's explicit label is what screen readers announce. AccessKit's platform adapters
//! (UIA, AT-SPI, NSAccessibility) name a `Role::Label` node by its *value*
//! (`accesskit_consumer::Node::label_comes_from_value`), so the label must arrive there: a
//! rolling number (`nativeview_motion::content::TransitionText`) hides its per-character glyphs
//! and labels the row with the final text.

use accesskit::{Node, Role, TreeUpdate};
use nativeview_accessibility::{A11yGeometryProvider, AccessKitTreeBridge};
use nativeview_engine::LayoutRect;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaRole, TextContent};

struct NoGeo;
impl A11yGeometryProvider for NoGeo {
    fn layout_rect(&self, _id: NodeId) -> Option<LayoutRect> {
        None
    }
}

fn node_of(bridge: &AccessKitTreeBridge, update: &TreeUpdate, id: NodeId) -> Node {
    let ak = bridge.encode_store_node_id(id);
    update.nodes.iter().find(|(nid, _)| *nid == ak).expect("node in tree").1.clone()
}

#[test]
fn labelled_text_row_with_hidden_glyphs_is_named_by_its_label() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (row, plain) = {
        let mut tx = store.tx();
        let [row, g1, g2, plain] = [(); 4].map(|_| tx.create());
        tx.set_children(NodeId::ROOT, &[row, plain]);
        tx.set_children(row, &[g1, g2]);
        tx.edit::<Accessibility>(row).role(Some(AriaRole::Text)).label("£32.50");
        for (g, t) in [(g1, "£3"), (g2, "2.50")] {
            tx.edit::<Accessibility>(g).hidden(true);
            tx.edit::<TextContent>(g).text(t);
        }
        tx.edit::<Accessibility>(plain).label("Balance");
        tx.edit::<TextContent>(plain).text("ignored");
        tx.commit_into(&mut changes);
        (row, plain)
    };
    let mut bridge = AccessKitTreeBridge::new();
    bridge.activate();
    let update = bridge.build_full_tree_update(&store, &NoGeo, "App");

    let row = node_of(&bridge, &update, row);
    assert_eq!(row.role(), Role::Label);
    assert_eq!(row.value(), Some("£32.50"), "a Label is named by its value");

    // A labelled plain text node: the label wins over its content, whatever role it maps to.
    let plain = node_of(&bridge, &update, plain);
    let name = if plain.role() == Role::Label { plain.value() } else { plain.label() };
    assert_eq!(name, Some("Balance"));
}
