//! Unit tests for pure Web drag-and-drop state, accept matching, hover transition planning,
//! internal payload construction, LRU eviction, and SSR `draggable` suppression.

use super::*;

#[test]
fn drag_node_meta_bit_packing_roundtrips_all_combinations() {
    for draggable in [false, true] {
        for accept in [
            DragAcceptMask::EMPTY,
            DragAcceptMask::INTERNAL,
            DragAcceptMask::FILES,
            DragAcceptMask::FILES | DragAcceptMask::TEXT | DragAcceptMask::URI_LIST,
            DragAcceptMask::ALL,
        ] {
            for effect in [
                DropEffect::None,
                DropEffect::Copy,
                DropEffect::Move,
                DropEffect::Link,
            ] {
                let meta = DragNodeMeta::from_parts(draggable, accept, effect);
                assert_eq!(meta.is_draggable(), draggable);
                assert_eq!(meta.accept(), accept);
                assert_eq!(meta.drop_effect(), effect);
                assert_eq!(meta.is_drop_target(), !accept.is_empty());
            }
        }
    }
}

#[test]
fn dropped_file_lru_enforces_256_cap_and_promotes_recently_read_handles() {
    let mut lru = DroppedFileLru::new();
    let mut first = 0;
    for i in 0..MAX_DROPPED_FILES {
        let id = lru.insert(i);
        if i == 0 {
            first = id;
        }
    }
    assert_eq!(lru.len(), MAX_DROPPED_FILES);
    // Touch `first` so entry #2 (index 1) becomes LRU.
    assert_eq!(lru.get(first), Some(&0));
    let newest = lru.insert(999);
    assert_eq!(lru.len(), MAX_DROPPED_FILES);
    assert_eq!(lru.peek(first), Some(&0));
    assert_eq!(lru.peek(first + 1), None);
    assert_eq!(lru.peek(newest), Some(&999));
}

#[test]
fn accept_matching_and_non_flickering_diff_work_across_nested_children() {
    assert!(data_transfer_matches_accept(
        DragAcceptMask::FILES,
        false,
        false,
        &["Files"]
    ));
    assert!(data_transfer_matches_accept(
        DragAcceptMask::FILES,
        false,
        true,
        &[]
    ));
    assert!(!data_transfer_matches_accept(
        DragAcceptMask::INTERNAL,
        false,
        true,
        &["Files"]
    ));
    assert!(data_transfer_matches_accept(
        DragAcceptMask::INTERNAL,
        true,
        false,
        &[]
    ));
    assert!(data_transfer_matches_accept(
        DragAcceptMask::CUSTOM,
        false,
        false,
        &["application/x-custom"]
    ));
    assert!(data_transfer_matches_accept(
        DragAcceptMask::URI_LIST,
        false,
        false,
        &["text/uri-list"]
    ));

    let zone = NodeId::from_raw_or_null(10);
    let outer = NodeId::from_raw_or_null(5);
    // Hovering into a child text inside the same drop zone produces identical zone chain.
    let (exited, entered) = diff_drag_enter_leave(&[zone, outer], &[zone, outer]);
    assert!(exited.is_empty() && entered.is_empty());

    // Moving out of inner zone to outer zone only exits `zone`.
    let (exited, entered) = diff_drag_enter_leave(&[zone, outer], &[outer]);
    assert_eq!(exited, vec![zone]);
    assert!(entered.is_empty());

    // URI list parser skips comments and blanks.
    let uris = parse_uri_list("# comment\r\nhttps://example.com/a\n\nfile:///tmp/b\n", 8);
    assert_eq!(uris, vec!["https://example.com/a", "file:///tmp/b"]);
}

#[test]
fn effect_allowed_internal_payload_and_lazy_listener_gates() {
    assert_eq!(effect_allowed_web_str(DropEffect::Move), "all");
    assert_eq!(effect_allowed_web_str(DropEffect::Copy), "all");
    assert_eq!(resolve_allowed_drop_effect(DropEffect::Copy, "all", true), DropEffect::Copy);
    assert_eq!(resolve_allowed_drop_effect(DropEffect::Copy, "move", true), DropEffect::Move);
    assert_eq!(resolve_allowed_drop_effect(DropEffect::Move, "copyLink", true), DropEffect::Copy);
    assert_eq!(resolve_allowed_drop_effect(DropEffect::Link, "copyLink", true), DropEffect::Link);
    assert_eq!(resolve_allowed_drop_effect(DropEffect::Copy, "none", true), DropEffect::None);
    assert_eq!(resolve_allowed_drop_effect(DropEffect::Copy, "none", false), DropEffect::Copy);

    let custom = build_internal_drag_payload("application/x-nve-ks-item", "Alpha");
    assert_eq!(custom.mime, "application/x-nve-ks-item");
    assert_eq!(custom.text, None);
    assert_eq!(custom.custom, b"Alpha");

    let plain = build_internal_drag_payload("", "hello");
    assert_eq!(plain.mime, "text/plain");
    assert_eq!(plain.text.as_deref(), Some("hello"));
    assert!(plain.custom.is_empty());

    let uris = build_internal_drag_payload("text/uri-list", "# c\nhttps://a.test\n");
    assert_eq!(uris.uris, vec!["https://a.test"]);
    assert_eq!(uris.text.as_deref(), Some("# c\nhttps://a.test\n"));

    // `draggable=false` leaves `want_drag_source_listeners == false`, and `accept=EMPTY`
    // (even with a Drop listener) leaves `want_drop_target_listeners == false`.
    let mut store = nve_store::NodeStore::new();
    let mut cs = nve_store::ChangeSet::default();
    let mut st = WebEventState::new();
    let (n_off, n_empty, n_disabled) = {
        let mut tx = store.tx();
        let a = tx.create();
        tx.edit::<DragDrop>(a).draggable(false);
        let b = tx.create();
        tx.edit::<DragDrop>(b)
            .accept(DragAcceptMask::EMPTY)
            .listen(DragDropEvent::Drop);
        let c = tx.create();
        tx.edit::<DragDrop>(c).draggable(true);
        tx.edit::<nve_tables::tables::Interaction>(c).disabled(true);
        tx.set_children(NodeId::ROOT, &[a, b, c]);
        tx.commit_into(&mut cs);
        (a, b, c)
    };
    st.sync(&store, &cs, |_, _, _| {});
    assert!(!want_drop_target_listeners(&st));
    assert!(!st.drag_meta(n_off).is_draggable());
    assert!(!st.drag_meta(n_empty).is_drop_target());
    assert!(st.is_disabled(n_disabled));

    // SSR omits `draggable="true"` when `Interaction::disabled == true`.
    let html = crate::table_system::WebStoreRenderer::new().render_ssr(&store, NodeId::ROOT);
    assert!(
        !html.contains("draggable=\"true\""),
        "disabled draggable must not emit draggable=\"true\" in SSR: {html}"
    );
}

#[test]
fn hover_transition_rejects_trusted_none_and_separates_enter_leave_effects() {
    let z_copy = NodeId::from_raw_or_null(21);
    let z_move = NodeId::from_raw_or_null(22);

    // 1. Trusted `effectAllowed == "none"` on `dragenter`: rejects without entering target
    //    (no `[data-nve-drag-over]` / `DragEnter` flicker) and clears external session.
    let rejected = plan_drag_hover_transition(
        &[],
        &[z_copy],
        Some(DropEffect::Copy),
        Some("none"),
        true,
        DragSourceKind::ExternalOs,
    );
    assert_eq!(rejected.resolved_effect, DropEffect::None);
    assert!(rejected.entered.is_empty());
    assert!(rejected.exited.is_empty());
    assert!(rejected.clear_external_session);

    // 2. Trusted `effectAllowed == "none"` while previously inside `z_copy` (e.g. `dragover`
    //    rejection): exits `z_copy`, enters nothing, and clears external session.
    let exit_on_none = plan_drag_hover_transition(
        &[z_copy],
        &[z_copy],
        Some(DropEffect::Copy),
        Some("none"),
        true,
        DragSourceKind::ExternalOs,
    );
    assert_eq!(exit_on_none.resolved_effect, DropEffect::None);
    assert_eq!(exit_on_none.exited, vec![z_copy]);
    assert!(exit_on_none.entered.is_empty());
    assert!(exit_on_none.clear_external_session);

    // 3. Constrained `effectAllowed == "move"` over a `Copy`-preferring drop zone transitioning
    //    from `z_move` -> `z_copy`: `DragLeave` carries `None`, `DragEnter` carries `Move`.
    let constrained = plan_drag_hover_transition(
        &[z_move],
        &[z_copy],
        Some(DropEffect::Copy),
        Some("move"),
        true,
        DragSourceKind::ExternalOs,
    );
    assert_eq!(constrained.resolved_effect, DropEffect::Move);
    assert_eq!(constrained.exited, vec![z_move]);
    assert_eq!(constrained.entered, vec![z_copy]);
    assert!(!constrained.clear_external_session);

    let (leave_meta, enter_meta) = drag_enter_leave_metas(
        DragSessionId(7),
        DragSourceKind::ExternalOs,
        NodeId::NULL,
        1,
        constrained.resolved_effect,
    );
    assert_eq!(leave_meta.drop_effect, DropEffect::None.as_u8());
    assert_eq!(enter_meta.drop_effect, DropEffect::Move.as_u8());
    assert_eq!(leave_meta.session_id, DragSessionId(7));
    assert_eq!(enter_meta.session_id, DragSessionId(7));
}
