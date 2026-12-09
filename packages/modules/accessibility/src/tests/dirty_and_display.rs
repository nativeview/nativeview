use super::*;

#[test]
fn targeted_dirty_sync_updates_scroll_and_text_input_in_o1_on_large_tree() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroll, input) = {
        let mut tx = store.tx();
        let scroll = tx.create();
        tx.edit::<Scroll>(scroll).axes(ScrollAxes::Vertical);
        let mut rows = Vec::with_capacity(280);
        for i in 0..280u32 {
            let row = tx.create();
            tx.edit::<TextContent>(row).text(&format!("Item {i}"));
            rows.push(row);
        }
        tx.set_children(scroll, &rows);
        let input = tx.create();
        tx.edit::<TextInput>(input).value("initial");
        tx.set_children(NodeId::ROOT, &[scroll, input]);
        tx.commit_into(&mut changes);
        (scroll, input)
    };

    let mut geo = MapGeo::new(1.0);
    geo.rects.insert(NodeId::ROOT, LayoutRect { x: 0.0, y: 0.0, width: 400.0, height: 300.0 });
    geo.rects.insert(scroll, LayoutRect { x: 0.0, y: 0.0, width: 400.0, height: 240.0 });
    geo.rects.insert(input, LayoutRect { x: 0.0, y: 250.0, width: 200.0, height: 32.0 });
    geo.scroll_contents.insert(scroll, (400.0, 2800.0));
    geo.values.insert(input, "initial".into());

    let mut bridge = AccessKitTreeBridge::new();
    let full = bridge.build_full_tree_update(&store, &geo, "Large");
    assert!(full.nodes.len() > 280);

    geo.scroll_offsets.insert(scroll, (0.0, 144.0));
    let scroll_upd = bridge
        .sync_scroll_node(&store, &geo, "Large", scroll)
        .expect("targeted scroll update");
    assert_eq!(bridge.last_sync_nodes_built(), 1, "scroll sync must be O(1)");
    assert_eq!(scroll_upd.nodes.len(), 1);
    assert_eq!(scroll_upd.nodes[0].1.scroll_y(), Some(144.0));

    geo.focused = Some(input);
    geo.values.insert(input, "edited".into());
    geo.selections.insert(input, (2, 6));
    let text_upd = bridge
        .sync_text_input_node(&store, &geo, "Large", input)
        .expect("targeted text input update");
    assert_eq!(bridge.last_sync_nodes_built(), 1, "text input sync must be O(1)");
    let by_id: HashMap<_, _> = text_upd.nodes.into_iter().collect();
    assert_eq!(by_id[&bridge.encode_store_node_id(input)].value(), Some("edited"));
}

#[test]
fn virtualized_scroll_and_sticky_descendant_transforms_align_coordinates() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroll, sticky_hdr, sticky_btn) = {
        let mut tx = store.tx();
        let scroll = tx.create();
        tx.edit::<Scroll>(scroll)
            .axes(ScrollAxes::Vertical)
            .virtual_top_spacer(Some(960.0));
        let hdr = tx.create();
        tx.edit::<Layout>(hdr).position(Position::Sticky);
        let btn = tx.create();
        tx.edit::<Accessibility>(btn).role(Some(AriaRole::Button)).label("Pin");
        tx.set_children(hdr, &[btn]);

        let mut children = vec![hdr];
        for i in 0..100u32 {
            let row = tx.create();
            tx.edit::<TextContent>(row).text(&format!("Row {i}"));
            children.push(row);
        }
        tx.set_children(scroll, &children);
        tx.set_children(NodeId::ROOT, &[scroll]);
        tx.commit_into(&mut changes);
        (scroll, hdr, btn)
    };

    let mut geo = MapGeo::new(1.0);
    geo.rects.insert(NodeId::ROOT, LayoutRect { x: 0.0, y: 0.0, width: 320.0, height: 240.0 });
    geo.rects.insert(scroll, LayoutRect { x: 0.0, y: 0.0, width: 320.0, height: 200.0 });
    geo.rects.insert(sticky_hdr, LayoutRect { x: 0.0, y: 100.0, width: 320.0, height: 32.0 });
    geo.rects.insert(sticky_btn, LayoutRect { x: 12.0, y: 106.0, width: 64.0, height: 20.0 });
    geo.scroll_contents.insert(scroll, (320.0, 4000.0));
    geo.scroll_offsets.insert(scroll, (0.0, 1000.0));
    geo.sticky_deltas.insert(sticky_hdr, (0.0, 40.0));

    let mut bridge = AccessKitTreeBridge::new();
    let full = bridge.build_full_tree_update(&store, &geo, "VirtSticky");
    let by_id: HashMap<_, _> = full.nodes.into_iter().collect();
    let sc = &by_id[&bridge.encode_store_node_id(scroll)];
    // Absolute scroll_y reported as 1000.0, while visual shift is 1000.0 - 960.0 = 40.0!
    assert_eq!(sc.scroll_y(), Some(1000.0));
    assert_eq!(sc.transform(), Some(&Affine::translate((0.0, -40.0))));
    assert_eq!(sc.bounds(), Some(Rect { x0: 0.0, y0: 40.0, x1: 320.0, y1: 240.0 }));

    // Sticky delta lives in transform(), leaving sticky header bounds unmutated so child inherits it.
    let hdr_node = &by_id[&bridge.encode_store_node_id(sticky_hdr)];
    assert_eq!(hdr_node.bounds(), Some(Rect { x0: 0.0, y0: 100.0, x1: 320.0, y1: 132.0 }));
    assert_eq!(hdr_node.transform(), Some(&Affine::translate((0.0, 40.0))));

    // Advancing scroll updates BOTH scroll container and sticky header in O(1 + sticky_count).
    geo.scroll_offsets.insert(scroll, (0.0, 1020.0));
    geo.sticky_deltas.insert(sticky_hdr, (0.0, 60.0));
    let inc = bridge
        .sync_scroll_node(&store, &geo, "VirtSticky", scroll)
        .expect("scroll + sticky update");
    assert_eq!(bridge.last_sync_nodes_built(), 2, "must rebuild only scroll + sticky node");
    let inc_map: HashMap<_, _> = inc.nodes.into_iter().collect();
    assert_eq!(
        inc_map[&bridge.encode_store_node_id(scroll)].transform(),
        Some(&Affine::translate((0.0, -60.0)))
    );
    assert_eq!(
        inc_map[&bridge.encode_store_node_id(sticky_hdr)].transform(),
        Some(&Affine::translate((0.0, 60.0)))
    );
}

#[test]
fn set_text_selection_rejects_mismatched_text_run_owner() {
    let bridge = AccessKitTreeBridge::new();
    let node_a = NodeId::new(10, 0);
    let node_b = NodeId::new(11, 0);
    let run_a = encode_text_run_id(bridge.epoch(), node_a);
    let run_b = encode_text_run_id(bridge.epoch(), node_b);
    let req = ActionRequest {
        action: Action::SetTextSelection,
        target_tree: TreeId::ROOT,
        target_node: run_a,
        data: Some(ActionData::SetTextSelection(TextSelection {
            anchor: TextPosition { node: run_b, character_index: 0 },
            focus: TextPosition { node: run_b, character_index: 3 },
        })),
    };
    assert_eq!(
        bridge.translate_action(&req),
        None,
        "SetTextSelection targeting TextRun(A) with positions on TextRun(B) must be rejected"
    );
}

#[test]
fn effective_display_provider_overrides_static_display_none_and_contents() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (restored_none, restored_contents, inner_btn) = {
        let mut tx = store.tx();
        let none_node = tx.create();
        tx.edit::<Layout>(none_node).display(Display::None);
        tx.edit::<Accessibility>(none_node)
            .role(Some(AriaRole::Button))
            .label("Restored From None");

        let contents_node = tx.create();
        tx.edit::<Layout>(contents_node).display(Display::Contents);
        tx.edit::<Accessibility>(contents_node)
            .role(Some(AriaRole::Group))
            .label("Restored From Contents");
        let inner = tx.create();
        tx.edit::<Accessibility>(inner)
            .role(Some(AriaRole::Button))
            .label("Inner Button");
        tx.set_children(contents_node, &[inner]);

        tx.set_children(NodeId::ROOT, &[none_node, contents_node]);
        tx.commit_into(&mut changes);
        (none_node, contents_node, inner)
    };

    let mut geo = MapGeo::new(1.0);
    geo.rects.insert(NodeId::ROOT, LayoutRect { x: 0.0, y: 0.0, width: 320.0, height: 240.0 });
    geo.rects.insert(restored_none, LayoutRect { x: 0.0, y: 0.0, width: 120.0, height: 32.0 });
    geo.rects.insert(restored_contents, LayoutRect { x: 0.0, y: 40.0, width: 200.0, height: 64.0 });
    geo.rects.insert(inner_btn, LayoutRect { x: 8.0, y: 48.0, width: 100.0, height: 32.0 });

    // 1. Without provider overrides, static Layout::Display rules apply.
    let mut bridge = AccessKitTreeBridge::new();
    let static_full = bridge.build_full_tree_update(&store, &geo, "Display Overrides");
    let static_map: HashMap<_, _> = static_full.nodes.into_iter().collect();
    assert!(!static_map.contains_key(&bridge.encode_store_node_id(restored_none)));
    assert!(!static_map.contains_key(&bridge.encode_store_node_id(restored_contents)));
    assert_eq!(
        static_map[&bridge.encode_store_node_id(NodeId::ROOT)].children(),
        &[bridge.encode_store_node_id(inner_btn)]
    );

    // 2. Host StateRules restore Display::None -> Display::Flex and Display::Contents -> Display::Block.
    geo.display_none.insert(restored_none, false);
    geo.display_contents.insert(restored_contents, false);
    let restored_upd = bridge
        .sync_changes(&store, &ChangeSet::default(), &geo, "Display Overrides", true)
        .expect("restoring display via effective provider must update tree");
    let restored_map: HashMap<_, _> = restored_upd.nodes.into_iter().collect();

    let root = &restored_map[&bridge.encode_store_node_id(NodeId::ROOT)];
    assert_eq!(
        root.children(),
        &[
            bridge.encode_store_node_id(restored_none),
            bridge.encode_store_node_id(restored_contents),
        ]
    );
    let btn = &restored_map[&bridge.encode_store_node_id(restored_none)];
    assert_eq!(btn.role(), Role::Button);
    assert_eq!(btn.label(), Some("Restored From None"));

    let grp = &restored_map[&bridge.encode_store_node_id(restored_contents)];
    assert_eq!(grp.role(), Role::Group);
    assert_eq!(grp.label(), Some("Restored From Contents"));
    assert_eq!(grp.children(), &[bridge.encode_store_node_id(inner_btn)]);
}
