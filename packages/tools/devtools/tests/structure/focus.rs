use super::*;
use nativeview_devtools::structure::structural_place_of;

#[test]
fn component_boundary_rows_target_call_site_and_offer_jump_to_usage() {
    let mut env = MockEnv::new();
    let card_def = place("app/src/card.rs", 4, 5);
    let card_use = place("app/src/page.rs", 12, 9);
    let btn_def = place("nativeview-ui/src/components/button.rs", 42, 9);
    let btn_use = place("app/src/page.rs", 18, 9);
    let card_inner = place("app/src/card.rs", 8, 13);
    env.tree.nodes = vec![
        node(
            1,
            0,
            0,
            2,
            "nv.layout",
            Some("Page"),
            None,
            Some(place("app/src/page.rs", 10, 5)),
        ),
        node_with_used(
            2,
            1,
            1,
            1,
            "nv.visual",
            Some("Card"),
            None,
            Some(card_def.clone()),
            Some(card_use.clone()),
        ),
        node(
            3,
            2,
            2,
            0,
            "nv.text",
            None,
            Some("Inner"),
            Some(card_inner.clone()),
        ),
        node_with_used(
            4,
            1,
            1,
            0,
            "nv.visual",
            Some("Button"),
            None,
            Some(btn_def.clone()),
            Some(btn_use.clone()),
        ),
    ];
    env.tree.total_live_nodes = 4;
    env.tree.selected_node = Some(2);

    assert_eq!(
        structural_place_of(&env.tree.nodes[1], None),
        Some(card_use.clone())
    );
    assert_eq!(
        structural_place_of(&env.tree.nodes[2], None),
        Some(card_inner.clone())
    );
    assert_eq!(
        structural_place_of(&env.tree.nodes[3], None),
        Some(btn_use.clone())
    );

    let mut h = Harness::new(env);
    // Card boundary row targets call site in page.rs, not card.rs!
    h.press("nv-dt-act-wrap");
    let wrap_edit = h
        .take_requests()
        .into_iter()
        .find_map(|r| match r {
            SourceRequest::Edit(e) => Some(e),
            _ => None,
        })
        .expect("Wrap edit sent");
    assert_eq!(wrap_edit.place, card_use);

    // Library Button row is editable via its call site in page.rs!
    h.app.surface().run_in_runtime(|| h.state.select_node(4));
    h.draw();
    h.take_requests();
    assert!(
        h.app
            .surface()
            .run_in_runtime(|| h.state.can_edit_selected_structure())
    );
    h.press("nv-dt-act-delete");
    let del_edit = h
        .take_requests()
        .into_iter()
        .find_map(|r| match r {
            SourceRequest::Edit(e) => Some(e),
            _ => None,
        })
        .expect("Delete edit sent on library component call site");
    assert_eq!(del_edit.place, btn_use);

    // Dragging Card after Button targets both call sites in page.rs!
    h.pointer(
        "nv-dt-row-2",
        InteractionEvent::PointerDown,
        20.0,
        20.0,
        Some(0.5),
    );
    h.pointer(
        "nv-dt-row-4",
        InteractionEvent::PointerMove,
        20.0,
        60.0,
        Some(0.9),
    );
    h.pointer(
        "nv-dt-row-4",
        InteractionEvent::PointerUp,
        20.0,
        60.0,
        Some(0.9),
    );
    let mv_edit = h
        .take_requests()
        .into_iter()
        .find_map(|r| match r {
            SourceRequest::Edit(e) => Some(e),
            _ => None,
        })
        .expect("Move edit sent");
    assert_eq!(mv_edit.place, card_use);
    assert_eq!(
        mv_edit.change,
        SourceChange::Move {
            target: btn_use,
            placement: SourcePlacement::After,
        }
    );

    // Context menu on Card offers both Jump to Usage (page.rs) and Jump to Source (card.rs).
    h.context_menu("nv-dt-row-2", 50.0, 70.0);
    assert!(h.has("nv-dt-ctx-jump-usage"));
    assert!(h.has("nv-dt-ctx-jump-source"));
    h.press("nv-dt-ctx-jump-usage");
    let opened = h
        .take_requests()
        .into_iter()
        .find_map(|r| match r {
            SourceRequest::Open(p) => Some(p),
            _ => None,
        })
        .expect("Jump to Usage opens call site");
    assert_eq!(opened, card_use);

    // Internal child Text still targets its own place in card.rs.
    h.app.surface().run_in_runtime(|| h.state.select_node(3));
    h.draw();
    h.take_requests();
    h.press("nv-dt-act-delete");
    let inner_del = h
        .take_requests()
        .into_iter()
        .find_map(|r| match r {
            SourceRequest::Edit(e) => Some(e),
            _ => None,
        })
        .expect("Internal element delete sent");
    assert_eq!(inner_del.place, card_inner);
}

#[test]
fn focus_place_lock_on_survives_stale_refresh_uses_pre_edit_diff_and_syncs_overlay() {
    let mut env = MockEnv::new();
    env.stale_insert_refreshes = 1;
    let mut h = Harness::new(env);

    // Insert triggers 1 immediate stale GetTree (no new node yet). Selection stays at #2.
    h.press("nv-dt-act-insert");
    h.press("nv-dt-insert-item-Node");
    assert_eq!(
        h.selected(),
        Some(2),
        "stale first refresh must not jump to an unrelated sibling"
    );

    // Next refresh delivers the Tier-1 synthetic node #20 (line: 0) -> locks on via pre_edit_ids!
    h.app.surface().run_in_runtime(|| h.state.refresh());
    h.draw();
    assert_eq!(h.selected(), Some(20));
    assert!(
        h.env.borrow().overlay_selected.contains(&Some(20)),
        "host box-model overlay must sync to focused node #20"
    );

    // Explicit user select_node cancels any pending focus so later refreshes never yank selection.
    h.env.borrow_mut().stale_insert_refreshes = 1;
    h.app.surface().run_in_runtime(|| h.state.select_node(2));
    h.draw();
    h.press("nv-dt-act-insert");
    h.press("nv-dt-insert-item-Node");
    h.app.surface().run_in_runtime(|| h.state.select_node(4));
    h.draw();
    h.app.surface().run_in_runtime(|| h.state.refresh());
    h.draw();
    assert_eq!(h.selected(), Some(4));
}

#[test]
fn root_shortcuts_orphaned_drag_catalog_error_retry_and_extract_catalog_refresh() {
    let mut env = MockEnv::new();
    env.next_catalog_error = Some("catalog scan failed".into());
    let mut h = Harness::new(env);

    // 1. Catalog error shows inline error + Retry recovers.
    h.press("nv-dt-act-insert");
    assert!(h.has("nv-dt-insert-error"));
    assert!(h.text("nv-dt-insert-error").contains("catalog scan failed"));
    h.press("nv-dt-insert-retry");
    assert!(!h.has("nv-dt-insert-error"));
    assert!(h.has("nv-dt-insert-item-Button"));

    // 2. Global Escape on nv-devtools-root closes Insert picker.
    h.key("nv-devtools-root", "Escape", EventFlags::EMPTY);
    assert!(!h.has("nv-dt-insert-picker"));

    // 3. Global Cmd+Z / Cmd+Shift+Z on nv-devtools-root trigger Undo/Redo (blocked in text inputs).
    h.press("nv-dt-act-wrap");
    h.take_requests();
    h.key(
        "nv-devtools-root",
        "z",
        EventFlags::MOD_META | EventFlags::IN_TEXT_INPUT,
    );
    assert!(h.take_requests().is_empty());
    h.key("nv-devtools-root", "z", EventFlags::MOD_META);
    assert!(
        h.take_requests()
            .iter()
            .any(|r| matches!(r, SourceRequest::Undo))
    );
    h.key(
        "nv-devtools-root",
        "z",
        EventFlags::MOD_META | EventFlags::MOD_SHIFT,
    );
    assert!(
        h.take_requests()
            .iter()
            .any(|r| matches!(r, SourceRequest::Redo))
    );

    // 4. Orphaned drag (pointer button released outside surface -> buttons == 0 on next move) cancels.
    h.pointer_buttons(
        "nv-dt-row-2",
        InteractionEvent::PointerDown,
        20.0,
        20.0,
        Some(0.5),
        1,
    );
    h.pointer_buttons(
        "nv-dt-row-4",
        InteractionEvent::PointerMove,
        20.0,
        60.0,
        Some(0.9),
        1,
    );
    assert!(h.has("nv-dt-drag-ghost"));
    h.pointer_buttons(
        "nv-dt-row-4",
        InteractionEvent::PointerMove,
        20.0,
        62.0,
        Some(0.9),
        0,
    );
    assert!(!h.has("nv-dt-drag-ghost"));
    assert!(h.take_requests().is_empty());

    // 5. PointerUp fallback on nv-devtools-root commits active drag cleanly.
    h.pointer(
        "nv-dt-row-2",
        InteractionEvent::PointerDown,
        20.0,
        20.0,
        Some(0.5),
    );
    h.pointer(
        "nv-dt-row-4",
        InteractionEvent::PointerMove,
        20.0,
        60.0,
        Some(0.9),
    );
    h.pointer(
        "nv-devtools-root",
        InteractionEvent::PointerUp,
        20.0,
        60.0,
        None,
    );
    assert!(!h.has("nv-dt-drag-ghost"));
    assert!(h.take_requests().iter().any(|r| matches!(
        r,
        SourceRequest::Edit(SourceEdit {
            change: SourceChange::Move { .. },
            ..
        })
    )));

    // 6. Successful ExtractComponent refreshes component catalog automatically.
    h.app.surface().run_in_runtime(|| h.state.select_node(2));
    h.draw();
    h.take_requests();
    h.press("nv-dt-act-extract");
    h.type_text("nv-dt-extract-input", "Summary_Card");
    assert!(!h.has("nv-dt-extract-error"));
    h.submit("nv-dt-extract-input", "Summary_Card");
    let reqs = h.take_requests();
    assert!(reqs.iter().any(|r| matches!(
        r,
        SourceRequest::Edit(SourceEdit {
            change: SourceChange::ExtractComponent { name },
            ..
        }) if name == "Summary_Card"
    )));
    assert!(
        reqs.iter()
            .any(|r| matches!(r, SourceRequest::ListComponents)),
        "ExtractComponent success must refresh the component catalog"
    );
}
