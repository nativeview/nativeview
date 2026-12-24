use super::*;

#[test]
fn incremental_updates_emit_minimal_diffs_and_scroll_mutates_only_scroll_container() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroll, btn_a, btn_b) = {
        let mut tx = store.tx();
        let scroll = tx.create();
        tx.edit::<Scroll>(scroll).axes(ScrollAxes::Vertical);
        let btn_a = tx.create();
        tx.edit::<Interaction>(btn_a).listen(InteractionEvent::Press);
        tx.edit::<Accessibility>(btn_a).label("First");
        tx.edit::<Visual>(btn_a).opacity(1.0);
        let btn_b = tx.create();
        tx.edit::<Interaction>(btn_b).listen(InteractionEvent::Press);
        tx.edit::<Accessibility>(btn_b).label("Second");
        tx.set_children(scroll, &[btn_a, btn_b]);
        tx.set_children(NodeId::ROOT, &[scroll]);
        tx.commit_into(&mut changes);
        (scroll, btn_a, btn_b)
    };

    let mut geo = MapGeo::new(1.0);
    geo.rects.insert(NodeId::ROOT, LayoutRect { x: 0.0, y: 0.0, width: 300.0, height: 200.0 });
    geo.rects.insert(scroll, LayoutRect { x: 0.0, y: 0.0, width: 300.0, height: 200.0 });
    geo.rects.insert(btn_a, LayoutRect { x: 0.0, y: 0.0, width: 200.0, height: 40.0 });
    geo.rects.insert(btn_b, LayoutRect { x: 0.0, y: 50.0, width: 200.0, height: 40.0 });
    geo.scroll_contents.insert(scroll, (300.0, 600.0));

    let mut bridge = AccessKitTreeBridge::new();
    // Inactive bridge produces None.
    assert!(bridge.sync_changes(&store, &changes, &geo, "App", false).is_none());

    bridge.activate();
    let full = bridge.build_full_tree_update(&store, &geo, "App");
    assert_eq!(full.nodes.len(), 4);

    // 1a. Visual::opacity-only COMPOSITE edit -> 0-alloc None!
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(btn_a).opacity(0.6);
        tx.commit_into(&mut changes);
    }
    assert!(bridge.sync_changes(&store, &changes, &geo, "App", false).is_none());
    assert_eq!(bridge.last_sync_nodes_built(), 0);

    // 1b. Static Transform-only edit -> O(1) targeted transform update!
    {
        let mut tx = store.tx();
        tx.edit::<Transform>(btn_a).translate_x(4.0);
        tx.commit_into(&mut changes);
    }
    let tf_upd = bridge
        .sync_changes(&store, &changes, &geo, "App", false)
        .expect("Transform-only edit must emit targeted update");
    assert_eq!(bridge.last_sync_nodes_built(), 1);
    assert_eq!(tf_upd.nodes.len(), 1);
    assert_eq!(tf_upd.nodes[0].0, bridge.encode_store_node_id(btn_a));
    assert_eq!(tf_upd.nodes[0].1.transform(), Some(&Affine::translate((4.0, 0.0))));

    // 1c. Resetting Transform back to identity clears transform() in O(1)!
    {
        let mut tx = store.tx();
        tx.edit::<Transform>(btn_a).translate_x(0.0);
        tx.commit_into(&mut changes);
    }
    let tf_clear = bridge
        .sync_changes(&store, &changes, &geo, "App", false)
        .expect("Transform reset to identity must emit targeted update");
    assert_eq!(bridge.last_sync_nodes_built(), 1);
    assert_eq!(tf_clear.nodes.len(), 1);
    assert_eq!(tf_clear.nodes[0].0, bridge.encode_store_node_id(btn_a));
    assert_eq!(tf_clear.nodes[0].1.transform(), None);

    // 2. Single label change -> emits ONLY `btn_a` (1 node)!
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(btn_a).label("Updated");
        tx.commit_into(&mut changes);
    }
    let inc = bridge.sync_changes(&store, &changes, &geo, "App", false).expect("incremental");
    assert!(inc.tree.is_none());
    assert_eq!(inc.nodes.len(), 1);
    assert_eq!(inc.nodes[0].0, bridge.encode_store_node_id(btn_a));
    assert_eq!(inc.nodes[0].1.label(), Some("Updated"));

    // 3. Scroll offset change -> emits ONLY the `scroll` container (O(1), zero children re-emitted)!
    geo.scroll_offsets.insert(scroll, (0.0, 120.0));
    let scroll_upd = bridge
        .sync_changes(&store, &ChangeSet::default(), &geo, "App", true)
        .expect("scroll update");
    assert_eq!(scroll_upd.nodes.len(), 1);
    assert_eq!(scroll_upd.nodes[0].0, bridge.encode_store_node_id(scroll));
    assert_eq!(scroll_upd.nodes[0].1.scroll_y(), Some(120.0));
    assert_eq!(scroll_upd.nodes[0].1.scroll_y_max(), Some(400.0));
    assert_eq!(scroll_upd.nodes[0].1.transform(), Some(&Affine::translate((0.0, -120.0))));
    assert_eq!(
        scroll_upd.nodes[0].1.bounds(),
        Some(Rect { x0: 0.0, y0: 120.0, x1: 300.0, y1: 320.0 })
    );

    // 4. Removal of `btn_b` -> emits ONLY parent `scroll` with updated children (never removed node!).
    {
        let mut tx = store.tx();
        tx.set_children(scroll, &[btn_a]);
        tx.remove(btn_b);
        tx.commit_into(&mut changes);
    }
    let rem = bridge.sync_changes(&store, &changes, &geo, "App", false).expect("remove update");
    assert_eq!(rem.nodes.len(), 1);
    assert_eq!(rem.nodes[0].0, bridge.encode_store_node_id(scroll));
    assert_eq!(rem.nodes[0].1.children(), &[bridge.encode_store_node_id(btn_a)]);

    // 5. Focus on live `btn_a` updates focus, then focus on removed `btn_b` falls back to ROOT.
    geo.focused = Some(btn_a);
    let focus_a = bridge
        .sync_changes(&store, &ChangeSet::default(), &geo, "App", false)
        .expect("focus on btn_a");
    assert_eq!(focus_a.focus, bridge.encode_store_node_id(btn_a));

    geo.focused = Some(btn_b);
    let focus_upd = bridge
        .sync_changes(&store, &ChangeSet::default(), &geo, "App", false)
        .expect("focus fallback");
    assert_eq!(focus_upd.focus, bridge.encode_store_node_id(NodeId::ROOT));

    // 6. All InputKind variants map to their native AccessKit roles.
    let kinds = [
        (InputKind::Text, Role::TextInput),
        (InputKind::Email, Role::EmailInput),
        (InputKind::Password, Role::PasswordInput),
        (InputKind::Tel, Role::PhoneNumberInput),
        (InputKind::Url, Role::UrlInput),
        (InputKind::Number, Role::NumberInput),
        (InputKind::Search, Role::SearchInput),
        (InputKind::Date, Role::DateInput),
        (InputKind::Time, Role::TimeInput),
    ];
    for (kind, expected) in kinds {
        let mut s = NodeStore::new();
        let n = {
            let mut tx = s.tx();
            let id = tx.create();
            tx.edit::<TextInput>(id).input_kind(kind);
            tx.set_children(NodeId::ROOT, &[id]);
            tx.commit_into(&mut changes);
            id
        };
        assert_eq!(crate::resolve_node_role(&s, n, |n| nativeview_tables::tables::is_node_display_none(&s, n)), expected);
    }
}

#[test]
fn epoch_advancement_rejects_stale_actions_and_translates_all_action_types() {
    let mut bridge = AccessKitTreeBridge::new();
    let node = NodeId::new(42, 0);
    let epoch1 = bridge.epoch();
    assert_eq!(epoch1, StoreEpoch::INITIAL);
    let old_id = encode_store_node_id(epoch1, node);
    let old_run = encode_text_run_id(epoch1, node);

    // Translate Click, Focus, Blur, SetValue, ReplaceSelectedText, SetTextSelection, Scroll*.
    let click = bridge.translate_action(&ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: old_id,
        data: None,
    });
    assert_eq!(click, Some(ResolvedA11yAction { target: node, action: A11yAction::Click }));

    let set_val = bridge.translate_action(&ActionRequest {
        action: Action::SetValue,
        target_tree: TreeId::ROOT,
        target_node: old_id,
        data: Some(ActionData::Value("hello".into())),
    });
    assert_eq!(
        set_val,
        Some(ResolvedA11yAction {
            target: node,
            action: A11yAction::SetValue("hello".into()),
        })
    );

    let sel = bridge.translate_action(&ActionRequest {
        action: Action::SetTextSelection,
        target_tree: TreeId::ROOT,
        target_node: old_run,
        data: Some(ActionData::SetTextSelection(TextSelection {
            anchor: TextPosition { node: old_run, character_index: 1 },
            focus: TextPosition { node: old_run, character_index: 4 },
        })),
    });
    assert_eq!(
        sel,
        Some(ResolvedA11yAction {
            target: node,
            action: A11yAction::SetTextSelection { anchor_char: 1, focus_char: 4 },
        })
    );

    let scroll_pg = bridge.translate_action(&ActionRequest {
        action: Action::ScrollDown,
        target_tree: TreeId::ROOT,
        target_node: old_id,
        data: Some(ActionData::ScrollUnit(ScrollUnit::Page)),
    });
    assert_eq!(
        scroll_pg,
        Some(ResolvedA11yAction {
            target: node,
            action: A11yAction::ScrollBy { dx: 0.0, dy: 240.0 },
        })
    );

    let scroll_abs = bridge.translate_action(&ActionRequest {
        action: Action::SetScrollOffset,
        target_tree: TreeId::ROOT,
        target_node: old_id,
        data: Some(ActionData::SetScrollOffset(Point { x: 10.0, y: 88.5 })),
    });
    assert_eq!(
        scroll_abs,
        Some(ResolvedA11yAction {
            target: node,
            action: A11yAction::SetScrollOffset { x: 10.0, y: 88.5 },
        })
    );

    // Non-finite scroll offset is rejected.
    assert!(bridge
        .translate_action(&ActionRequest {
            action: Action::SetScrollOffset,
            target_tree: TreeId::ROOT,
            target_node: old_id,
            data: Some(ActionData::SetScrollOffset(Point { x: f64::NAN, y: 0.0 })),
        })
        .is_none());

    // Advance epoch (Tier-2 DylibReload): ALL old-epoch requests MUST return None!
    bridge.advance_epoch();
    assert_ne!(bridge.epoch(), epoch1);
    assert!(bridge
        .translate_action(&ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: old_id,
            data: None,
        })
        .is_none());

    // UTF-8 byte <-> char index helpers handle multibyte characters & out-of-range offsets safely.
    let s = "a€🚀b";
    assert_eq!(byte_offset_to_char_index(s, 0), 0);
    assert_eq!(byte_offset_to_char_index(s, 1), 1);
    assert_eq!(byte_offset_to_char_index(s, 4), 2);
    assert_eq!(byte_offset_to_char_index(s, 8), 3);
    assert_eq!(byte_offset_to_char_index(s, 999), 4);
    assert_eq!(char_index_to_byte_offset(s, 2), 4);
    assert_eq!(char_index_to_byte_offset(s, 3), 8);
    assert_eq!(char_index_to_byte_offset(s, 99), s.len());
}

#[test]
fn secure_text_input_never_leaks_plaintext_with_explicit_non_textbox_aria_roles() {
    let explicit_roles = [
        AriaRole::SearchBox,
        AriaRole::ComboBox,
        AriaRole::Group,
        AriaRole::Presentation,
    ];
    let secret = "S3cr3t!Pass";
    let expected_mask = "•".repeat(secret.chars().count());

    for &explicit_role in &explicit_roles {
        for use_input_kind in [false, true] {
            let mut store = NodeStore::new();
            let mut changes = ChangeSet::default();
            let pw = {
                let mut tx = store.tx();
                let id = tx.create();
                tx.edit::<Accessibility>(id).role(Some(explicit_role));
                let ti = tx.edit::<TextInput>(id);
                if use_input_kind {
                    ti.input_kind(InputKind::Password).value(secret);
                } else {
                    ti.secure(true).value(secret);
                }
                tx.set_children(NodeId::ROOT, &[id]);
                tx.commit_into(&mut changes);
                id
            };

            assert_eq!(
                crate::resolve_node_role(&store, pw, |n| nativeview_tables::tables::is_node_display_none(&store, n)),
                Role::PasswordInput,
                "secure TextInput must keep Role::PasswordInput even with {explicit_role:?}"
            );

            let mut geo = MapGeo::new(1.0);
            geo.rects.insert(
                pw,
                LayoutRect { x: 0.0, y: 0.0, width: 160.0, height: 32.0 },
            );
            geo.values.insert(pw, secret.to_owned());

            let mut bridge = AccessKitTreeBridge::new();
            let update = bridge.build_full_tree_update(&store, &geo, "Login");
            let by_id: HashMap<_, _> = update.nodes.into_iter().collect();
            let node = &by_id[&bridge.encode_store_node_id(pw)];
            assert_eq!(node.role(), Role::PasswordInput);
            assert_eq!(node.value(), Some(expected_mask.as_str()));
            assert_ne!(node.value(), Some(secret));

            let run_id = encode_text_run_id(bridge.epoch(), pw);
            let run = &by_id[&run_id];
            assert_eq!(run.role(), Role::TextRun);
            assert_eq!(run.value(), Some(expected_mask.as_str()));
            assert_ne!(run.value(), Some(secret));
        }
    }
}

#[test]
fn display_contents_subtrees_flatten_transparently_and_respect_aria_hidden() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (outer_wrap, inner_wrap, btn_a, btn_b, hidden_wrap, hidden_btn) = {
        let mut tx = store.tx();
        let outer = tx.create();
        tx.edit::<Layout>(outer).display(Display::Contents);
        let inner = tx.create();
        tx.edit::<Layout>(inner).display(Display::Contents);
        let a = tx.create();
        tx.edit::<Accessibility>(a).role(Some(AriaRole::Button)).label("Visible A");
        let b = tx.create();
        tx.edit::<Accessibility>(b).role(Some(AriaRole::Button)).label("Visible B");
        tx.set_children(inner, &[a]);
        tx.set_children(outer, &[inner, b]);

        let h_wrap = tx.create();
        tx.edit::<Layout>(h_wrap).display(Display::Contents);
        tx.edit::<Accessibility>(h_wrap).hidden(true);
        let h_btn = tx.create();
        tx.edit::<Accessibility>(h_btn).role(Some(AriaRole::Button)).label("Hidden");
        tx.set_children(h_wrap, &[h_btn]);

        tx.set_children(NodeId::ROOT, &[outer, h_wrap]);
        tx.commit_into(&mut changes);
        (outer, inner, a, b, h_wrap, h_btn)
    };

    let mut geo = MapGeo::new(1.0);
    geo.rects.insert(NodeId::ROOT, LayoutRect { x: 0.0, y: 0.0, width: 300.0, height: 200.0 });
    geo.rects.insert(btn_a, LayoutRect { x: 10.0, y: 10.0, width: 80.0, height: 32.0 });
    geo.rects.insert(btn_b, LayoutRect { x: 100.0, y: 10.0, width: 80.0, height: 32.0 });
    geo.display_contents.insert(outer_wrap, true);
    geo.display_contents.insert(inner_wrap, true);
    geo.display_contents.insert(hidden_wrap, true);

    let mut bridge = AccessKitTreeBridge::new();
    let full = bridge.build_full_tree_update(&store, &geo, "Contents Demo");
    let by_id: HashMap<_, _> = full.nodes.into_iter().collect();
    let root = &by_id[&bridge.encode_store_node_id(NodeId::ROOT)];
    assert_eq!(
        root.children(),
        &[bridge.encode_store_node_id(btn_a), bridge.encode_store_node_id(btn_b)]
    );
    assert!(!by_id.contains_key(&bridge.encode_store_node_id(outer_wrap)));
    assert!(!by_id.contains_key(&bridge.encode_store_node_id(inner_wrap)));
    assert!(!by_id.contains_key(&bridge.encode_store_node_id(hidden_wrap)));
    assert!(!by_id.contains_key(&bridge.encode_store_node_id(hidden_btn)));

    // Toggling aria-hidden on the transparent display:contents wrapper removes flattened children!
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(outer_wrap).hidden(true);
        tx.commit_into(&mut changes);
    }
    let inc = bridge
        .sync_changes(&store, &changes, &geo, "Contents Demo", false)
        .expect("aria-hidden toggle on display:contents wrapper must update root");
    let root_upd = inc
        .nodes
        .iter()
        .find(|(id, _)| *id == bridge.encode_store_node_id(NodeId::ROOT))
        .expect("root updated");
    assert!(root_upd.1.children().is_empty());
}

#[test]
fn aria_relations_exclude_detached_and_ancestor_hidden_debug_ids() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (target, visible_dup) = {
        let mut tx = store.tx();
        // Detached node (never attached to ROOT).
        let detached = tx.create();
        tx.edit::<DebugId>(detached).id("detached-id");

        // Ancestor aria-hidden subtree.
        let hidden_a11y = tx.create();
        tx.edit::<Accessibility>(hidden_a11y).hidden(true);
        let hidden_a11y_child = tx.create();
        tx.edit::<DebugId>(hidden_a11y_child).id("hidden-a11y-id");
        let hidden_dup = tx.create();
        tx.edit::<DebugId>(hidden_dup).id("shared-label");
        tx.set_children(hidden_a11y, &[hidden_a11y_child, hidden_dup]);

        // Ancestor display:none subtree.
        let hidden_disp = tx.create();
        tx.edit::<Layout>(hidden_disp).display(Display::None);
        let hidden_disp_child = tx.create();
        tx.edit::<DebugId>(hidden_disp_child).id("hidden-disp-id");
        tx.set_children(hidden_disp, &[hidden_disp_child]);

        // Visible node sharing the same DebugId as `hidden_dup` MUST win!
        let vis = tx.create();
        tx.edit::<DebugId>(vis).id("shared-label");
        tx.edit::<TextContent>(vis).text("Real Label");

        let tgt = tx.create();
        tx.edit::<Accessibility>(tgt)
            .role(Some(AriaRole::Button))
            .relations(Some(&AriaRelations {
                labelled_by: "detached-id shared-label hidden-a11y-id".into(),
                described_by: "hidden-a11y-id".into(),
                controls: "hidden-disp-id".into(),
                active_descendant: "detached-id".into(),
            }));

        tx.set_children(NodeId::ROOT, &[hidden_a11y, hidden_disp, vis, tgt]);
        tx.commit_into(&mut changes);
        (tgt, vis)
    };

    let geo = MapGeo::new(1.0);
    let mut bridge = AccessKitTreeBridge::new();
    let full = bridge.build_full_tree_update(&store, &geo, "Relations");
    let by_id: HashMap<_, _> = full.nodes.into_iter().collect();
    let t = &by_id[&bridge.encode_store_node_id(target)];
    assert_eq!(t.labelled_by(), &[bridge.encode_store_node_id(visible_dup)]);
    assert!(t.described_by().is_empty());
    assert!(t.controls().is_empty());
    assert_eq!(t.active_descendant(), None);
}

