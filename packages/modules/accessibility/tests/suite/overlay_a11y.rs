//! AccessKit top-layer overlay accessibility tests:
//! 1. Closed overlays are excluded from the AccessKit tree.
//! 2. Open non-modal overlays elevate to `NodeId::ROOT` children (omitted from DOM parent) and
//!    carry viewport translation `Affine` inherited by descendants.
//! 3. Open modal overlays inert background document nodes (root children == only topmost modal and
//!    overlays above it).
//! 4. Scrolling a container dirties open anchored overlays so their AccessKit transforms update.

use std::collections::HashMap;

use accesskit::NodeId as AkNodeId;
use nativeview_accessibility::{A11yGeometryProvider, A11yOverlayInfo, AccessKitTreeBridge};
use nativeview_engine::LayoutRect;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer, Scroll, TextContent};

#[derive(Default)]
struct MockOverlayGeo {
    rects: HashMap<NodeId, LayoutRect>,
    overlays: Vec<A11yOverlayInfo>,
}

impl A11yGeometryProvider for MockOverlayGeo {
    fn layout_rect(&self, id: NodeId) -> Option<LayoutRect> {
        self.rects.get(&id).copied()
    }

    fn open_overlay_count(&self) -> usize {
        self.overlays.len()
    }

    fn open_overlay_at(&self, index: usize) -> Option<A11yOverlayInfo> {
        self.overlays.get(index).copied()
    }

    fn resolved_overlay(&self, id: NodeId) -> Option<A11yOverlayInfo> {
        self.overlays.iter().find(|o| o.node == id).copied()
    }
}

fn find_node(
    update: &accesskit::TreeUpdate,
    target: AkNodeId,
) -> Option<&accesskit::Node> {
    update
        .nodes
        .iter()
        .find(|(id, _)| *id == target)
        .map(|(_, n)| n)
}

#[test]
fn top_layer_overlays_hoist_to_root_apply_viewport_affine_and_inert_background_behind_modal() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut geo = MockOverlayGeo::default();

    let (card, bg_btn, pop, pop_label, dlg, dlg_btn) = {
        let mut tx = store.tx();
        let card = tx.create();
        let bg_btn = tx.create();
        let pop = tx.create();
        let pop_label = tx.create();
        let dlg = tx.create();
        let dlg_btn = tx.create();

        tx.edit::<Scroll>(card);
        tx.edit::<TextContent>(bg_btn).text("Background");
        tx.edit::<Overlay>(pop)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::NONE); // starts closed
        tx.edit::<TextContent>(pop_label).text("Popover item");
        tx.edit::<Overlay>(dlg)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::NONE); // starts closed
        tx.edit::<TextContent>(dlg_btn).text("Dialog OK");

        tx.set_children(pop, &[pop_label]);
        tx.set_children(dlg, &[dlg_btn]);
        tx.set_children(card, &[bg_btn, pop, dlg]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        (card, bg_btn, pop, pop_label, dlg, dlg_btn)
    };

    geo.rects.insert(NodeId::ROOT, LayoutRect { x: 0.0, y: 0.0, width: 800.0, height: 600.0 });
    geo.rects.insert(card, LayoutRect { x: 0.0, y: 0.0, width: 200.0, height: 200.0 });
    geo.rects.insert(bg_btn, LayoutRect { x: 10.0, y: 10.0, width: 80.0, height: 30.0 });
    geo.rects.insert(pop, LayoutRect { x: 0.0, y: 0.0, width: 120.0, height: 60.0 });
    geo.rects.insert(pop_label, LayoutRect { x: 8.0, y: 8.0, width: 100.0, height: 20.0 });
    geo.rects.insert(dlg, LayoutRect { x: 0.0, y: 0.0, width: 300.0, height: 200.0 });
    geo.rects.insert(dlg_btn, LayoutRect { x: 20.0, y: 140.0, width: 80.0, height: 32.0 });

    let mut bridge = AccessKitTreeBridge::new();
    bridge.activate();
    let init = bridge.build_full_tree_update(&store, &geo, "Overlay A11y");
    let root_id = bridge.encode_store_node_id(NodeId::ROOT);
    let card_id = bridge.encode_store_node_id(card);
    let pop_id = bridge.encode_store_node_id(pop);
    let dlg_id = bridge.encode_store_node_id(dlg);

    // 1. Both overlays closed: neither appears under card or root.
    let root_node = find_node(&init, root_id).expect("root");
    assert_eq!(root_node.children(), &[card_id]);
    let card_node = find_node(&init, card_id).expect("card");
    assert_eq!(card_node.children(), &[bridge.encode_store_node_id(bg_btn)]);
    assert!(find_node(&init, pop_id).is_none());
    assert!(find_node(&init, dlg_id).is_none());

    // 2. Open non-modal popover at viewport (240, 180): hoisted to root, omitted from card, carries Affine!
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(pop)
            .options(OverlayFlags::OPEN | OverlayFlags::LIGHT_DISMISS);
        tx.commit_into(&mut changes);
    }
    geo.overlays = vec![A11yOverlayInfo {
        node: pop,
        origin_x: 240.0,
        origin_y: 180.0,
        width: 120.0,
        height: 60.0,
        is_modal: false,
    }];
    let u2 = bridge
        .sync_changes(&store, &changes, &geo, "Overlay A11y", false)
        .expect("popover open update");
    assert_eq!(find_node(&u2, root_id).expect("root").children(), &[card_id, pop_id]);
    let pop_node = find_node(&u2, pop_id).expect("popover node");
    let tf = pop_node.transform().expect("popover viewport affine");
    assert!((tf.as_coeffs()[4] - 240.0).abs() < 1e-4 && (tf.as_coeffs()[5] - 180.0).abs() < 1e-4);

    // 3. Scrolling `card` updates anchored popover's transform via `sync_scroll_node`!
    geo.overlays[0].origin_y = 130.0;
    let u_scroll = bridge
        .sync_scroll_node(&store, &geo, "Overlay A11y", card)
        .expect("scroll updates anchored popover");
    let pop_after_scroll = find_node(&u_scroll, pop_id).expect("popover re-emitted on scroll");
    assert!((pop_after_scroll.transform().expect("tf").as_coeffs()[5] - 130.0).abs() < 1e-4);

    // 4. Open modal dialog above popover -> background (`card`) and `pop` are inerted; root emits ONLY `dlg`!
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(dlg)
            .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM);
        tx.commit_into(&mut changes);
    }
    geo.overlays.push(A11yOverlayInfo {
        node: dlg,
        origin_x: 250.0,
        origin_y: 200.0,
        width: 300.0,
        height: 200.0,
        is_modal: true,
    });
    let u3 = bridge
        .sync_changes(&store, &changes, &geo, "Overlay A11y", false)
        .expect("modal open update");
    assert_eq!(
        find_node(&u3, root_id).expect("root").children(),
        &[dlg_id],
        "open modal must inert background document and lower overlays under root"
    );
    assert!(find_node(&u3, dlg_id).expect("dlg").is_modal());
}
