use super::*;
use nativeview_devtools::structure::{
    DRAG_THRESHOLD_PX, DropValidity, HOVER_EXPAND_DELAY_MS, InsertCategory, RowDragFeedback,
    can_accept_children, clamp_menu_position, compute_drop_zone, compute_drop_zone_norm,
    default_insert_args, exceeds_drag_threshold, filter_catalog_entries, find_node_for_place,
    is_descendant_of, is_editable_source_place, is_valid_component_name, same_source_file,
    sibling_move_target, update_hover_expand, validate_drop_target,
};

#[test]
fn pure_drag_hit_testing_guards_and_hover_expand_cover_all_edge_cases() {
    assert!(!exceeds_drag_threshold(10.0, 10.0, 12.0, 12.0));
    assert!(exceeds_drag_threshold(
        10.0,
        10.0,
        10.0 + DRAG_THRESHOLD_PX,
        10.0
    ));

    assert_eq!(compute_drop_zone_norm(0.0), SourcePlacement::Before);
    assert_eq!(compute_drop_zone_norm(0.24), SourcePlacement::Before);
    assert_eq!(compute_drop_zone_norm(0.25), SourcePlacement::InsideLast);
    assert_eq!(compute_drop_zone_norm(0.50), SourcePlacement::InsideLast);
    assert_eq!(compute_drop_zone_norm(0.75), SourcePlacement::InsideLast);
    assert_eq!(compute_drop_zone_norm(0.76), SourcePlacement::After);
    assert_eq!(
        compute_drop_zone(105.0, 100.0, 40.0),
        SourcePlacement::Before
    );
    assert_eq!(
        compute_drop_zone(120.0, 100.0, 40.0),
        SourcePlacement::InsideLast
    );
    assert_eq!(
        compute_drop_zone(135.0, 100.0, 40.0),
        SourcePlacement::After
    );

    let env = MockEnv::new();
    let tree = &env.tree;
    assert!(is_descendant_of(tree, 2, 2));
    assert!(is_descendant_of(tree, 3, 2));
    assert!(is_descendant_of(tree, 3, 1));
    assert!(!is_descendant_of(tree, 4, 2));

    let src_place = place("app/src/page.rs", 12, 9);
    // Cycle refusal: self and child.
    assert!(matches!(
        validate_drop_target(tree, 2, &src_place, &tree.nodes[1], SourcePlacement::Before),
        DropValidity::Invalid { .. }
    ));
    assert!(matches!(
        validate_drop_target(tree, 2, &src_place, &tree.nodes[2], SourcePlacement::Before),
        DropValidity::Invalid { .. }
    ));
    // Leaf refusal for InsideLast, allowed for Before/After.
    assert!(!can_accept_children(&tree.nodes[3]));
    assert!(matches!(
        validate_drop_target(
            tree,
            2,
            &src_place,
            &tree.nodes[3],
            SourcePlacement::InsideLast
        ),
        DropValidity::Invalid { .. }
    ));
    assert!(matches!(
        validate_drop_target(tree, 2, &src_place, &tree.nodes[3], SourcePlacement::After),
        DropValidity::Valid(_)
    ));
    // Cross-file refusal.
    assert!(matches!(
        validate_drop_target(tree, 2, &src_place, &tree.nodes[4], SourcePlacement::Before),
        DropValidity::Invalid { .. }
    ));
    // Library file refusal.
    assert!(!is_editable_source_place(&place(
        "nativeview-ui/src/components/button.rs",
        42,
        9
    )));
    assert!(matches!(
        validate_drop_target(tree, 2, &src_place, &tree.nodes[5], SourcePlacement::Before),
        DropValidity::Invalid { .. }
    ));

    // Hover-expand timer: starts at t=100, does not expand at t=549, expands once at t=550.
    let (s1, exp1) =
        update_hover_expand(None, Some(2), Some(SourcePlacement::InsideLast), true, 100);
    assert!(exp1.is_none());
    let (s2, exp2) = update_hover_expand(
        s1,
        Some(2),
        Some(SourcePlacement::InsideLast),
        true,
        100 + HOVER_EXPAND_DELAY_MS - 1,
    );
    assert!(exp2.is_none());
    let (s3, exp3) = update_hover_expand(
        s2,
        Some(2),
        Some(SourcePlacement::InsideLast),
        true,
        100 + HOVER_EXPAND_DELAY_MS,
    );
    assert_eq!(exp3, Some(2));
    let (_s4, exp4) = update_hover_expand(
        s3,
        Some(2),
        Some(SourcePlacement::InsideLast),
        true,
        100 + HOVER_EXPAND_DELAY_MS + 100,
    );
    assert!(exp4.is_none(), "must expand only once per dwell");

    // Path, validation, menu clamping, sibling, and default prop helpers.
    assert!(same_source_file("app/src/page.rs", "src/page.rs"));
    assert!(!same_source_file("app/src/page.rs", "app/src/other.rs"));
    assert!(is_valid_component_name("HeroCard").is_ok());
    assert!(is_valid_component_name("Hero_Card").is_ok());
    assert!(is_valid_component_name("heroCard").is_err());
    assert!(is_valid_component_name("Hero-Card").is_err());
    assert!(is_valid_component_name("Node").is_err());
    assert!(is_valid_component_name("LeafNode").is_err());
    assert!(is_valid_component_name("Text").is_err());
    assert!(is_valid_component_name("Self").is_err());
    assert_eq!(
        clamp_menu_position(300.0, 500.0, 320.0, 480.0, 196.0, 276.0),
        (120.0, 200.0)
    );
    assert_eq!(
        find_node_for_place(
            tree,
            &SourcePlace {
                file: "app/src/page.rs".into(),
                line: 0,
                col: 0,
                now: Some((16, 9)),
                ..SourcePlace::default()
            }
        ),
        Some(4)
    );
    assert_eq!(
        find_node_for_place(
            tree,
            &SourcePlace {
                file: "app/src/page.rs".into(),
                line: 0,
                col: 0,
                now: Some((999, 9)),
                ..SourcePlace::default()
            }
        ),
        None,
        "must not guess an unrelated sibling at an arbitrary line distance"
    );
    assert!(sibling_move_target(tree, 2, -1).is_none());
    assert_eq!(
        sibling_move_target(tree, 2, 1).unwrap().2,
        SourcePlacement::After
    );
    assert_eq!(
        sibling_move_target(tree, 4, -1).unwrap().2,
        SourcePlacement::Before
    );

    let cat = sample_catalog();
    assert_eq!(
        filter_catalog_entries(&cat, InsertCategory::Library, "b").len(),
        2
    );
    assert_eq!(default_insert_args(&cat[1]), (vec![], Some("Text".into())));
    assert_eq!(
        default_insert_args(&cat[2]),
        (
            vec![
                ("title".into(), "\"KpiCard\".into()".into()),
                ("count".into(), "0".into()),
            ],
            None
        )
    );
    assert_eq!(
        default_insert_args(&cat[3]),
        (vec![("label".into(), "\"Button\"".into())], None)
    );
    let text_prop_entry = ComponentCatalogEntry {
        name: "Callout".into(),
        source: "project".into(),
        accepts_children: false,
        file: None,
        props: vec![ComponentCatalogProp {
            name: "body".into(),
            ty: "TextProp".into(),
            required: true,
        }],
    };
    assert_eq!(
        default_insert_args(&text_prop_entry),
        (vec![("body".into(), "\"...\"".into())], None)
    );
}

#[test]
fn insert_picker_loads_catalog_filters_inserts_and_tracks_focus_place() {
    let mut h = Harness::new(MockEnv::new());
    assert!(h.has("nv-dt-structure-bar"));
    assert!(!h.has("nv-dt-insert-picker"));

    h.press("nv-dt-act-insert");
    assert!(h.has("nv-dt-insert-picker"));
    let reqs = h.take_requests();
    assert!(
        reqs.iter()
            .any(|r| matches!(r, SourceRequest::ListComponents))
    );
    assert!(h.has("nv-dt-insert-item-Node"));
    assert!(h.has("nv-dt-insert-item-Button"));

    // Filter to UI Library + ArrowDown/ArrowUp keyboard navigation + query "but" -> only Button.
    h.press("nv-dt-insert-cat-library");
    h.key("nv-dt-insert-search", "ArrowDown", EventFlags::EMPTY);
    h.key("nv-dt-insert-search", "ArrowUp", EventFlags::EMPTY);
    h.type_text("nv-dt-insert-search", "but");
    assert!(h.has("nv-dt-insert-item-Button"));
    assert!(!h.has("nv-dt-insert-item-Node"));
    assert!(!h.has("nv-dt-insert-item-Badge"));

    // Switch placement to Before and commit via Enter.
    h.press("nv-dt-insert-place-before");
    h.submit("nv-dt-insert-search", "but");
    assert!(!h.has("nv-dt-insert-picker"));

    let reqs = h.take_requests();
    let insert_req = reqs.iter().find_map(|r| match r {
        SourceRequest::Edit(e) => Some(e),
        _ => None,
    });
    let edit = insert_req.expect("Insert RPC sent");
    assert_eq!(
        edit.change,
        SourceChange::Insert {
            placement: SourcePlacement::Before,
            tag: "Button".into(),
            props: vec![("label".into(), "\"Button\"".into())],
            text: None,
        }
    );
    // Focus automatically locked onto the newly inserted node (#20)!
    assert_eq!(h.selected(), Some(20));
}

#[test]
fn pointer_drag_reorders_respects_threshold_auto_expands_and_cancels_on_escape() {
    let mut h = Harness::new(MockEnv::new());

    // 1. Sub-threshold movement (< 4px) does NOT activate drag or send Move.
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
        21.0,
        22.0,
        Some(0.9),
    );
    assert!(!h.has("nv-dt-drag-ghost"));
    h.pointer(
        "nv-dt-row-4",
        InteractionEvent::PointerUp,
        21.0,
        22.0,
        Some(0.9),
    );
    assert!(h.take_requests().is_empty());

    // 2. Active drag cancelled by Escape sends zero Move edits.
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
        48.0,
        Some(0.9),
    );
    assert!(h.has("nv-dt-drag-ghost"));
    assert!(h.has("nv-dt-drop-after-4"));
    assert_eq!(
        h.app
            .surface()
            .run_in_runtime(|| h.state.drag_indicator_for_row(2)),
        RowDragFeedback::DraggingSource
    );
    assert_eq!(
        h.app
            .surface()
            .run_in_runtime(|| h.state.drag_indicator_for_row(4)),
        RowDragFeedback::DropAfter
    );
    h.pointer(
        "nv-dt-row-4",
        InteractionEvent::PointerMove,
        20.0,
        44.0,
        Some(0.5),
    );
    assert_eq!(
        h.app
            .surface()
            .run_in_runtime(|| h.state.drag_indicator_for_row(4)),
        RowDragFeedback::DropInvalid
    );
    h.key("nv-devtools-tree-list", "Escape", EventFlags::EMPTY);
    assert!(!h.has("nv-dt-drag-ghost"));
    assert!(h.take_requests().is_empty());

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
        48.0,
        Some(0.1),
    );
    assert_eq!(
        h.app
            .surface()
            .run_in_runtime(|| h.state.drag_indicator_for_row(4)),
        RowDragFeedback::DropBefore
    );
    h.pointer(
        "nv-dt-row-4",
        InteractionEvent::PointerCancel,
        20.0,
        48.0,
        Some(0.1),
    );
    assert!(!h.has("nv-dt-drag-ghost"));
    assert!(h.take_requests().is_empty());

    // 3. Active drag over collapsed container auto-expands after 450ms dwell.
    h.app
        .surface()
        .run_in_runtime(|| h.state.toggle_collapse(2));
    h.draw();
    assert!(!h.has("nv-dt-row-3"), "child hidden while collapsed");
    h.app.surface().run_in_runtime(|| {
        h.state.begin_tree_drag_candidate(4, 20.0, 60.0);
        h.state
            .update_tree_drag_pointer(20.0, 30.0, Some((2, Some(0.5))), 1000);
        h.state
            .update_tree_drag_pointer(20.0, 30.0, Some((2, Some(0.5))), 1460);
    });
    h.draw();
    assert!(
        h.has("nv-dt-row-3"),
        "collapsed container auto-expanded after 450ms"
    );
    h.app
        .surface()
        .run_in_runtime(|| h.state.cancel_tree_drag());
    h.draw();

    // 4. Full pointer drag of #2 to After #4 commits Move and updates focus_place!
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
    assert!(h.has("nv-dt-drop-after-4"));
    h.pointer(
        "nv-dt-row-4",
        InteractionEvent::PointerUp,
        20.0,
        60.0,
        Some(0.9),
    );
    // Synthetic click on row #2 right after drop is suppressed so focus_place (#4) sticks.
    h.press("nv-dt-row-2");
    assert_eq!(h.selected(), Some(4));
    let reqs = h.take_requests();
    let mv = reqs.iter().find_map(|r| match r {
        SourceRequest::Edit(e) => Some(e),
        _ => None,
    });
    assert_eq!(
        mv.unwrap().change,
        SourceChange::Move {
            target: place("app/src/page.rs", 16, 9),
            placement: SourcePlacement::After,
        }
    );
    assert_eq!(h.selected(), Some(4));
}
