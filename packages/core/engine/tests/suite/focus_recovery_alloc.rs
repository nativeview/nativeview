use nativeview_tables::semantics::StaticSemanticOracle;

use nativeview_abi::NodeId;
use nativeview_engine::{
    resolve_focus_recovery, snapshot_focus_anchor, FocusAnchor, FocusRecoveryResult,
    InteractionTracker,
};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_tables::interaction::{FocusModality, InteractionState};
use nativeview_tables::tables::{
    register_core_tables, Accessibility, AriaRole, Display, Interaction, Layout as LayoutTable,
    Overlay, OverlayFlags, OverlayLayer,
};

use nativeview_test_support::count_allocs;

#[test]
fn focus_recovery_handles_wrapper_rows_last_item_disable_display_none_modals_roving_and_zero_alloc() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    // Build list with 3 wrapper rows: list -> row[i] -> btn[i].
    let (list, rows, btns) = {
        let mut tx = store.tx();
        let list = tx.create();
        let mut rows = Vec::new();
        let mut btns = Vec::new();
        for _ in 0..3 {
            let row = tx.create();
            let btn = tx.create();
            tx.edit::<Interaction>(btn).focusable(true);
            tx.set_children(row, &[btn]);
            rows.push(row);
            btns.push(btn);
        }
        tx.set_children(list, &rows);
        tx.set_children(NodeId::ROOT, &[list]);
        tx.commit_into(&mut changes);
        (list, rows, btns)
    };

    let mut anchor = FocusAnchor::default();
    let mut scratch = Vec::with_capacity(32);

    // 1. Focus row 1's button via Keyboard -> unmount row 1 wrapper -> recovers to row 2's button with focus_visible=true!
    snapshot_focus_anchor(&store, &StaticSemanticOracle, &mut anchor, Some(btns[1]), FocusModality::Keyboard, &mut scratch);
    {
        let mut tx = store.tx();
        tx.set_children(list, &[rows[0], rows[2]]);
        tx.remove(rows[1]);
        tx.commit_into(&mut changes);
    }
    let (res, allocs) = count_allocs(|| {
        resolve_focus_recovery(&store, &StaticSemanticOracle, &mut anchor, FocusModality::Keyboard, None, None, &mut scratch)
    });
    assert_eq!(allocs, 0, "resolve_focus_recovery must perform 0 heap allocations in steady state");
    assert_eq!(
        res,
        FocusRecoveryResult::Moved {
            previous: Some(btns[1]),
            next: btns[2],
            modality: FocusModality::Programmatic,
            focus_visible: true,
        }
    );

    // 2. Unmount last remaining item (row 2) -> falls back to preceding sibling (row 0's button).
    {
        let mut tx = store.tx();
        tx.set_children(list, &[rows[0]]);
        tx.remove(rows[2]);
        tx.commit_into(&mut changes);
    }
    let res = resolve_focus_recovery(&store, &StaticSemanticOracle, &mut anchor, FocusModality::Pointer, None, None, &mut scratch);
    assert_eq!(
        res,
        FocusRecoveryResult::Moved {
            previous: Some(btns[2]),
            next: btns[0],
            modality: FocusModality::Programmatic,
            focus_visible: false, // pointer last_input suppresses focus-visible on non-text button
        }
    );

    // 3. Disable focused node -> clears when no other focusable sibling exists.
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(btns[0]).disabled(true);
        tx.commit_into(&mut changes);
    }
    let res = resolve_focus_recovery(
        &store,
        &StaticSemanticOracle,
        &mut anchor,
        FocusModality::Keyboard,
        Some(btns[0]),
        None,
        &mut scratch,
    );
    assert_eq!(res, FocusRecoveryResult::Cleared { previous: btns[0] });

    // Re-enable btn 0, add a modal overlay + autofocus input inside modal.
    let (modal, modal_input) = {
        let mut tx = store.tx();
        tx.edit::<Interaction>(btns[0]).disabled(false);
        let modal = tx.create();
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);
        let modal_btn = tx.create();
        tx.edit::<Interaction>(modal_btn).focusable(true);
        let modal_input = tx.create();
        tx.edit::<Interaction>(modal_input)
            .focusable(true)
            .autofocus(true)
            .captures_text_keys(true);
        tx.set_children(modal, &[modal_btn, modal_input]);
        tx.set_children(NodeId::ROOT, &[list]);
        tx.commit_into(&mut changes);
        (modal, modal_input)
    };
    snapshot_focus_anchor(&store, &StaticSemanticOracle, &mut anchor, Some(btns[0]), FocusModality::Keyboard, &mut scratch);

    // 4. Open modal -> pushes btn[0] onto pre_modal_focus, moves focus to modal_input (autofocus) with focus_visible=true.
    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &[list, modal]);
        tx.commit_into(&mut changes);
    }
    let res = resolve_focus_recovery(
        &store,
        &StaticSemanticOracle,
        &mut anchor,
        FocusModality::Pointer,
        Some(btns[0]),
        None,
        &mut scratch,
    );
    assert_eq!(
        res,
        FocusRecoveryResult::Moved {
            previous: Some(btns[0]),
            next: modal_input,
            modality: FocusModality::Programmatic,
            focus_visible: true, // text entry ALWAYS shows focus-visible even after pointer!
        }
    );

    // 5. Close modal -> restores focus automatically from pre_modal_focus stack to btn[0]!
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal).options(OverlayFlags::EMPTY);
        tx.commit_into(&mut changes);
    }
    let res = resolve_focus_recovery(
        &store,
        &StaticSemanticOracle,
        &mut anchor,
        FocusModality::Keyboard,
        Some(modal_input),
        None,
        &mut scratch,
    );
    assert_eq!(
        res,
        FocusRecoveryResult::Moved {
            previous: Some(modal_input),
            next: btns[0],
            modality: FocusModality::Programmatic,
            focus_visible: true,
        }
    );

    // 6. Roving tabindex 0 -> -1 inside composite ARIA tablist moves focus to new tab_index=0 item.
    let (tab0, tab1) = {
        let mut tx = store.tx();
        let tablist = tx.create();
        tx.edit::<Accessibility>(tablist).role(Some(AriaRole::TabList));
        let t0 = tx.create();
        tx.edit::<Interaction>(t0).focusable(true).tab_index(Some(0));
        let t1 = tx.create();
        tx.edit::<Interaction>(t1).focusable(true).tab_index(Some(-1));
        tx.set_children(tablist, &[t0, t1]);
        tx.set_children(NodeId::ROOT, &[list, tablist]);
        tx.commit_into(&mut changes);
        (t0, t1)
    };
    snapshot_focus_anchor(&store, &StaticSemanticOracle, &mut anchor, Some(tab0), FocusModality::Keyboard, &mut scratch);
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(tab0).tab_index(Some(-1));
        tx.edit::<Interaction>(tab1).tab_index(Some(0));
        tx.commit_into(&mut changes);
    }
    let res = resolve_focus_recovery(
        &store,
        &StaticSemanticOracle,
        &mut anchor,
        FocusModality::Keyboard,
        Some(tab0),
        None,
        &mut scratch,
    );
    assert_eq!(
        res,
        FocusRecoveryResult::Moved {
            previous: Some(tab0),
            next: tab1,
            modality: FocusModality::Programmatic,
            focus_visible: true,
        }
    );

    // 7. `display: none` on focused node triggers recovery to surviving sibling.
    {
        let mut tx = store.tx();
        tx.edit::<LayoutTable>(tab1).display(Display::None);
        tx.commit_into(&mut changes);
    }
    let res = resolve_focus_recovery(
        &store,
        &StaticSemanticOracle,
        &mut anchor,
        FocusModality::Keyboard,
        Some(tab1),
        None,
        &mut scratch,
    );
    assert_eq!(
        res,
        FocusRecoveryResult::Moved {
            previous: Some(tab1),
            next: tab0,
            modality: FocusModality::Programmatic,
            focus_visible: true,
        }
    );

    // 8. InteractionTracker `:focus-visible` resolution + 0-alloc steady state.
    let mut tracker = InteractionTracker::new();
    let _ = tracker.set_focus_ex(Some(btns[0]), FocusModality::Pointer, false);
    assert_eq!(
        tracker.state(btns[0]),
        InteractionState::FOCUS | InteractionState::FOCUS_WITHIN
    );
    let _ = tracker.set_focus_ex(Some(modal_input), FocusModality::Pointer, true);
    assert_eq!(
        tracker.state(modal_input),
        InteractionState::FOCUS | InteractionState::FOCUS_VISIBLE | InteractionState::FOCUS_WITHIN
    );
    tracker.record_input_modality(FocusModality::Keyboard);
    let (_, t_allocs) = count_allocs(|| {
        for _ in 0..200 {
            let _ = tracker.set_focus_ex(Some(btns[0]), FocusModality::Programmatic, false);
            let _ = tracker.set_focus_ex(Some(tab0), FocusModality::Programmatic, false);
        }
    });
    assert_eq!(t_allocs, 0);
    assert_eq!(
        tracker.state(tab0),
        InteractionState::FOCUS | InteractionState::FOCUS_VISIBLE | InteractionState::FOCUS_WITHIN
    );
}

#[test]
fn nested_keep_mounted_modals_and_atomic_modal_swap_preserve_return_stack_zero_alloc() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (trigger, modal_a, a_btn1, a_btn2, modal_b, b_btn1, modal_c, c_btn1) = {
        let mut tx = store.tx();
        let trigger = tx.create();
        tx.edit::<Interaction>(trigger).focusable(true).tab_index(Some(0));

        let modal_a = tx.create();
        tx.edit::<Overlay>(modal_a)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::EMPTY);
        let a_btn1 = tx.create();
        let a_btn2 = tx.create();
        tx.edit::<Interaction>(a_btn1).focusable(true).tab_index(Some(0));
        tx.edit::<Interaction>(a_btn2).focusable(true).tab_index(Some(0));
        tx.set_children(modal_a, &[a_btn1, a_btn2]);

        let modal_b = tx.create();
        tx.edit::<Overlay>(modal_b)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::EMPTY);
        let b_btn1 = tx.create();
        tx.edit::<Interaction>(b_btn1).focusable(true).tab_index(Some(0));
        tx.set_children(modal_b, &[b_btn1]);

        let modal_c = tx.create();
        tx.edit::<Overlay>(modal_c)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::EMPTY);
        let c_btn1 = tx.create();
        tx.edit::<Interaction>(c_btn1).focusable(true).tab_index(Some(0));
        tx.set_children(modal_c, &[c_btn1]);

        tx.set_children(NodeId::ROOT, &[trigger, modal_a, modal_b, modal_c]);
        tx.commit_into(&mut changes);
        (trigger, modal_a, a_btn1, a_btn2, modal_b, b_btn1, modal_c, c_btn1)
    };

    let mut anchor = FocusAnchor::default();
    anchor.trail.reserve(16);
    let mut scratch = Vec::with_capacity(32);

    // 1. Focus root trigger -> open Modal A -> lands on a_btn1.
    snapshot_focus_anchor(&store, &StaticSemanticOracle, &mut anchor, Some(trigger), FocusModality::Keyboard, &mut scratch);
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal_a).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    let r = resolve_focus_recovery(&store, &StaticSemanticOracle, &mut anchor, FocusModality::Keyboard, Some(trigger), None, &mut scratch);
    assert!(matches!(r, FocusRecoveryResult::Moved { next, .. } if next == a_btn1));

    // 2. Move focus to a_btn2 inside Modal A, then open keep_mounted Modal B -> lands on b_btn1.
    snapshot_focus_anchor(&store, &StaticSemanticOracle, &mut anchor, Some(a_btn2), FocusModality::Keyboard, &mut scratch);
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal_b).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    let (r, allocs_open_b) = count_allocs(|| {
        resolve_focus_recovery(&store, &StaticSemanticOracle, &mut anchor, FocusModality::Keyboard, Some(a_btn2), None, &mut scratch)
    });
    assert_eq!(allocs_open_b, 0);
    assert!(matches!(r, FocusRecoveryResult::Moved { next, .. } if next == b_btn1));

    // 3. Close keep_mounted Modal B while Modal A stays open -> MUST return to a_btn2 (NOT a_btn1!).
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal_b).options(OverlayFlags::EMPTY);
        tx.commit_into(&mut changes);
    }
    let (r, allocs_close_b) = count_allocs(|| {
        resolve_focus_recovery(&store, &StaticSemanticOracle, &mut anchor, FocusModality::Keyboard, Some(b_btn1), None, &mut scratch)
    });
    assert_eq!(allocs_close_b, 0);
    assert_eq!(
        r,
        FocusRecoveryResult::Moved {
            previous: Some(b_btn1),
            next: a_btn2,
            modality: FocusModality::Programmatic,
            focus_visible: true,
        }
    );

    // 4. Re-open Modal B from a_btn2, then atomically close Modal B and open Modal C in one commit.
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal_b).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    let r = resolve_focus_recovery(&store, &StaticSemanticOracle, &mut anchor, FocusModality::Keyboard, Some(a_btn2), None, &mut scratch);
    assert!(matches!(r, FocusRecoveryResult::Moved { next, .. } if next == b_btn1));
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal_b).options(OverlayFlags::EMPTY);
        tx.edit::<Overlay>(modal_c).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    let r = resolve_focus_recovery(&store, &StaticSemanticOracle, &mut anchor, FocusModality::Keyboard, Some(b_btn1), None, &mut scratch);
    assert!(matches!(r, FocusRecoveryResult::Moved { next, .. } if next == c_btn1));

    // 5. Close Modal C -> must return to a_btn2 (carried across swap; b_btn1 never pushed).
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal_c).options(OverlayFlags::EMPTY);
        tx.commit_into(&mut changes);
    }
    let r = resolve_focus_recovery(&store, &StaticSemanticOracle, &mut anchor, FocusModality::Keyboard, Some(c_btn1), None, &mut scratch);
    assert!(matches!(r, FocusRecoveryResult::Moved { next, .. } if next == a_btn2));

    // 6. Close outer Modal A -> returns cleanly to root trigger.
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal_a).options(OverlayFlags::EMPTY);
        tx.commit_into(&mut changes);
    }
    let r = resolve_focus_recovery(&store, &StaticSemanticOracle, &mut anchor, FocusModality::Keyboard, Some(a_btn2), None, &mut scratch);
    assert!(matches!(r, FocusRecoveryResult::Moved { next, .. } if next == trigger));
}

#[test]
fn downward_nested_modal_close_with_focus_already_in_outer_modal_does_not_fall_through() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (trigger, modal_a, a_btn1, a_btn2, a_btn3, modal_b, b_btn1) = {
        let mut tx = store.tx();
        let trigger = tx.create();
        tx.edit::<Interaction>(trigger).focusable(true).tab_index(Some(0));

        let modal_a = tx.create();
        tx.edit::<Overlay>(modal_a)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::EMPTY);
        let a_btn1 = tx.create();
        tx.edit::<Interaction>(a_btn1).focusable(true).tab_index(Some(0));
        let tablist = tx.create();
        tx.edit::<Accessibility>(tablist).role(Some(AriaRole::TabList));
        let a_btn2 = tx.create();
        let a_btn3 = tx.create();
        tx.edit::<Interaction>(a_btn2).focusable(true).tab_index(Some(0));
        tx.edit::<Interaction>(a_btn3).focusable(true).tab_index(Some(-1));
        tx.set_children(tablist, &[a_btn2, a_btn3]);
        tx.set_children(modal_a, &[a_btn1, tablist]);

        let modal_b = tx.create();
        tx.edit::<Overlay>(modal_b)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::EMPTY);
        let b_btn1 = tx.create();
        tx.edit::<Interaction>(b_btn1).focusable(true).tab_index(Some(0));
        tx.set_children(modal_b, &[b_btn1]);

        tx.set_children(NodeId::ROOT, &[trigger, modal_a, modal_b]);
        tx.commit_into(&mut changes);
        (trigger, modal_a, a_btn1, a_btn2, a_btn3, modal_b, b_btn1)
    };

    let mut anchor = FocusAnchor::default();
    anchor.trail.reserve(16);
    let mut scratch = Vec::with_capacity(32);

    // Open Modal A -> move focus onto roving-active `a_btn2` -> open nested Modal B.
    snapshot_focus_anchor(&store, &StaticSemanticOracle, &mut anchor, Some(trigger), FocusModality::Keyboard, &mut scratch);
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal_a).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    let r_open_a = resolve_focus_recovery(&store, &StaticSemanticOracle, &mut anchor, FocusModality::Keyboard, Some(trigger), None, &mut scratch);
    assert!(matches!(r_open_a, FocusRecoveryResult::Moved { next, .. } if next == a_btn1));
    snapshot_focus_anchor(&store, &StaticSemanticOracle, &mut anchor, Some(a_btn2), FocusModality::Keyboard, &mut scratch);
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal_b).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    let r = resolve_focus_recovery(&store, &StaticSemanticOracle, &mut anchor, FocusModality::Keyboard, Some(a_btn2), None, &mut scratch);
    assert!(matches!(r, FocusRecoveryResult::Moved { next, .. } if next == b_btn1));

    // Subcase (a): focus is already validly on `a_btn2` inside Modal A while Modal B is topmost,
    // and Modal B closes downward to Modal A with `current_focused == None` (e.g. DOM reorder blur).
    // Block 1 must unwind Modal B and flow to Block 3 (keeping `a_btn2`), NEVER falling into
    // Block 2 and hijacking focus to `pick_modal_initial_focus` (`a_btn1`).
    snapshot_focus_anchor(&store, &StaticSemanticOracle, &mut anchor, Some(a_btn2), FocusModality::Keyboard, &mut scratch);
    assert_eq!(anchor.active_modal, Some(modal_b));
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal_b).options(OverlayFlags::EMPTY);
        tx.commit_into(&mut changes);
    }
    let (r_a, allocs_a) = count_allocs(|| {
        resolve_focus_recovery(&store, &StaticSemanticOracle, &mut anchor, FocusModality::Keyboard, None, None, &mut scratch)
    });
    assert_eq!(allocs_a, 0);
    assert_eq!(r_a, FocusRecoveryResult::Unchanged);
    assert_eq!(anchor.focused, Some(a_btn2));
    assert_eq!(anchor.active_modal, Some(modal_a));

    // Subcase (b): Modal B closes downward to Modal A while `a_btn2` simultaneously undergoes
    // roving-tabindex `0 -> -1` demotion (promoting `a_btn3` to `0`). Must reach Block 3 and
    // move focus to `a_btn3` (both when `current_focused == Some(a_btn2)` and `None`).
    for current in [Some(a_btn2), None] {
        {
            let mut tx = store.tx();
            tx.edit::<Interaction>(a_btn2).tab_index(Some(0));
            tx.edit::<Interaction>(a_btn3).tab_index(Some(-1));
            tx.edit::<Overlay>(modal_b).options(OverlayFlags::OPEN);
            tx.commit_into(&mut changes);
        }
        let r = resolve_focus_recovery(
            &store,
            &StaticSemanticOracle,
            &mut anchor,
            FocusModality::Keyboard,
            Some(a_btn2),
            None,
            &mut scratch,
        );
        assert!(matches!(r, FocusRecoveryResult::Moved { next, .. } if next == b_btn1));
        snapshot_focus_anchor(&store, &StaticSemanticOracle, &mut anchor, Some(a_btn2), FocusModality::Keyboard, &mut scratch);
        {
            let mut tx = store.tx();
            tx.edit::<Overlay>(modal_b).options(OverlayFlags::EMPTY);
            tx.edit::<Interaction>(a_btn2).tab_index(Some(-1));
            tx.edit::<Interaction>(a_btn3).tab_index(Some(0));
            tx.commit_into(&mut changes);
        }
        let (r_b, allocs_b) = count_allocs(|| {
            resolve_focus_recovery(&store, &StaticSemanticOracle, &mut anchor, FocusModality::Keyboard, current, None, &mut scratch)
        });
        assert_eq!(allocs_b, 0);
        assert_eq!(
            r_b,
            FocusRecoveryResult::Moved {
                previous: Some(a_btn2),
                next: a_btn3,
                modality: FocusModality::Programmatic,
                focus_visible: true,
            }
        );
        assert_eq!(anchor.active_modal, Some(modal_a));
    }
}

#[test]
fn overlay_return_focus_id_restores_across_unmount_and_keep_mounted_with_zero_allocs() {
    use nativeview_tables::tables::DebugId;

    nativeview_test_support::assert_counts_only_this_thread();
    register_core_tables();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (other_btn, id_target, test_id_target, dlg_unmount, dlg_btn, dlg_km, dlg_km_btn) = {
        let mut tx = store.tx();
        let other_btn = tx.create();
        let id_target = tx.create();
        let test_id_target = tx.create();
        let dlg_unmount = tx.create();
        let dlg_btn = tx.create();
        let dlg_km = tx.create();
        let dlg_km_btn = tx.create();

        for n in [other_btn, id_target, test_id_target, dlg_btn, dlg_km_btn] {
            tx.edit::<Interaction>(n).focusable(true).tab_index(Some(0));
        }
        tx.edit::<DebugId>(id_target).id("search-trigger");
        tx.edit::<DebugId>(test_id_target).test_id("drawer-toggle");

        tx.edit::<Overlay>(dlg_unmount)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN)
            .return_focus_id("search-trigger");
        tx.set_children(dlg_unmount, &[dlg_btn]);

        tx.edit::<Overlay>(dlg_km)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::EMPTY)
            .return_focus_id("drawer-toggle");
        tx.set_children(dlg_km, &[dlg_km_btn]);

        tx.set_children(
            NodeId::ROOT,
            &[other_btn, id_target, test_id_target, dlg_unmount, dlg_km],
        );
        tx.commit_into(&mut changes);
        (
            other_btn,
            id_target,
            test_id_target,
            dlg_unmount,
            dlg_btn,
            dlg_km,
            dlg_km_btn,
        )
    };

    let mut anchor = FocusAnchor::default();
    let mut scratch = Vec::with_capacity(32);

    // 1. Open modal while `other_btn` was focused -> modal enters `dlg_btn`, records explicit target.
    snapshot_focus_anchor(
        &store,
        &StaticSemanticOracle,
        &mut anchor,
        Some(other_btn),
        FocusModality::Keyboard,
        &mut scratch,
    );
    // Re-open transition from closed state:
    anchor.clear();
    snapshot_focus_anchor(
        &store,
        &StaticSemanticOracle,
        &mut anchor,
        Some(other_btn),
        FocusModality::Keyboard,
        &mut scratch,
    );
    assert_eq!(anchor.active_modal, Some(dlg_unmount));

    // Unmount `dlg_unmount` completely (like `Show(open)`): must recover to `id_target`
    // (`DebugId::id == "search-trigger"`), NOT `other_btn`, with 0 heap allocations.
    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &[other_btn, id_target, test_id_target, dlg_km]);
        tx.remove(dlg_btn);
        tx.remove(dlg_unmount);
        tx.commit_into(&mut changes);
    }
    let (res_unmount, allocs_unmount) = count_allocs(|| {
        resolve_focus_recovery(
            &store,
            &StaticSemanticOracle,
            &mut anchor,
            FocusModality::Keyboard,
            Some(dlg_btn),
            None,
            &mut scratch,
        )
    });
    assert_eq!(allocs_unmount, 0, "unmount return-focus must allocate 0 bytes");
    assert_eq!(
        res_unmount,
        FocusRecoveryResult::Moved {
            previous: Some(dlg_btn),
            next: id_target,
            modality: FocusModality::Programmatic,
            focus_visible: true,
        }
    );

    // 2. Open `keep_mounted` modal (`return_focus_id == "drawer-toggle"` matching `DebugId::test_id`)
    // while `other_btn` is focused.
    snapshot_focus_anchor(
        &store,
        &StaticSemanticOracle,
        &mut anchor,
        Some(other_btn),
        FocusModality::Keyboard,
        &mut scratch,
    );
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(dlg_km).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    let r_open = resolve_focus_recovery(
        &store,
        &StaticSemanticOracle,
        &mut anchor,
        FocusModality::Keyboard,
        Some(other_btn),
        None,
        &mut scratch,
    );
    assert!(matches!(r_open, FocusRecoveryResult::Moved { next, .. } if next == dlg_km_btn));

    // Close `dlg_km` -> must restore to `test_id_target` with 0 heap allocations.
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(dlg_km).options(OverlayFlags::EMPTY);
        tx.commit_into(&mut changes);
    }
    let (res_km, allocs_km) = count_allocs(|| {
        resolve_focus_recovery(
            &store,
            &StaticSemanticOracle,
            &mut anchor,
            FocusModality::Keyboard,
            Some(dlg_km_btn),
            None,
            &mut scratch,
        )
    });
    assert_eq!(allocs_km, 0, "keep_mounted return-focus must allocate 0 bytes");
    assert_eq!(
        res_km,
        FocusRecoveryResult::Moved {
            previous: Some(dlg_km_btn),
            next: test_id_target,
            modality: FocusModality::Programmatic,
            focus_visible: true,
        }
    );

    // 3. Re-open `dlg_km`, then clear `return_focus_id` on the same close commit -> must fall back
    // to the saved pre-modal focused node (`test_id_target` was focused when reopened? Let's focus `other_btn` first).
    snapshot_focus_anchor(
        &store,
        &StaticSemanticOracle,
        &mut anchor,
        Some(other_btn),
        FocusModality::Keyboard,
        &mut scratch,
    );
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(dlg_km)
            .options(OverlayFlags::OPEN)
            .return_focus_id("drawer-toggle");
        tx.commit_into(&mut changes);
    }
    let _ = resolve_focus_recovery(
        &store,
        &StaticSemanticOracle,
        &mut anchor,
        FocusModality::Keyboard,
        Some(other_btn),
        None,
        &mut scratch,
    );
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(dlg_km)
            .options(OverlayFlags::EMPTY)
            .return_focus_id("");
        tx.commit_into(&mut changes);
    }
    let res_cleared = resolve_focus_recovery(
        &store,
        &StaticSemanticOracle,
        &mut anchor,
        FocusModality::Keyboard,
        Some(dlg_km_btn),
        None,
        &mut scratch,
    );
    assert_eq!(
        res_cleared,
        FocusRecoveryResult::Moved {
            previous: Some(dlg_km_btn),
            next: other_btn,
            modality: FocusModality::Programmatic,
            focus_visible: true,
        },
        "clearing return_focus_id on close must fall back to saved pre-modal focus"
    );
}

#[test]
fn simultaneous_nested_modal_close_preserves_outer_explicit_return_focus() {
    use nativeview_tables::tables::DebugId;

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (other_btn, outer_target, modal_a, a_btn, modal_b, b_btn) = {
        let mut tx = store.tx();
        let other = tx.create();
        tx.edit::<Interaction>(other).focusable(true).tab_index(Some(0));
        let target = tx.create();
        tx.edit::<DebugId>(target).id("outer-return-target");
        tx.edit::<Interaction>(target).focusable(true).tab_index(Some(0));

        let ma = tx.create();
        tx.edit::<Overlay>(ma)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::EMPTY)
            .return_focus_id("outer-return-target");
        let ab = tx.create();
        tx.edit::<Interaction>(ab).focusable(true).tab_index(Some(0));
        tx.set_children(ma, &[ab]);

        let mb = tx.create();
        tx.edit::<Overlay>(mb)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::EMPTY);
        let bb = tx.create();
        tx.edit::<Interaction>(bb).focusable(true).tab_index(Some(0));
        tx.set_children(mb, &[bb]);

        tx.set_children(NodeId::ROOT, &[other, target, ma, mb]);
        tx.commit_into(&mut changes);
        (other, target, ma, ab, mb, bb)
    };

    let mut anchor = FocusAnchor::default();
    let mut scratch = Vec::with_capacity(32);
    snapshot_focus_anchor(
        &store,
        &StaticSemanticOracle,
        &mut anchor,
        Some(other_btn),
        FocusModality::Keyboard,
        &mut scratch,
    );

    // Open outer modal_A (with explicit `return_focus_id = "outer-return-target"`).
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal_a).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    let r_open_a = resolve_focus_recovery(
        &store,
        &StaticSemanticOracle,
        &mut anchor,
        FocusModality::Keyboard,
        Some(other_btn),
        None,
        &mut scratch,
    );
    assert_eq!(
        r_open_a,
        FocusRecoveryResult::Moved {
            previous: Some(other_btn),
            next: a_btn,
            modality: FocusModality::Programmatic,
            focus_visible: true,
        }
    );

    // Open inner modal_B (`keep_mounted`, empty `return_focus_id`) atop modal_A.
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal_b).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    let r_open_b = resolve_focus_recovery(
        &store,
        &StaticSemanticOracle,
        &mut anchor,
        FocusModality::Keyboard,
        Some(a_btn),
        None,
        &mut scratch,
    );
    assert_eq!(
        r_open_b,
        FocusRecoveryResult::Moved {
            previous: Some(a_btn),
            next: b_btn,
            modality: FocusModality::Programmatic,
            focus_visible: true,
        }
    );

    // Close BOTH modal_B (`keep_mounted`, empty `return_focus_id`) and modal_A (unmounted) in one commit.
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal_b).options(OverlayFlags::EMPTY);
        tx.set_children(NodeId::ROOT, &[other_btn, outer_target, modal_b]);
        tx.remove(a_btn);
        tx.remove(modal_a);
        tx.commit_into(&mut changes);
    }
    let (res, allocs) = count_allocs(|| {
        resolve_focus_recovery(
            &store,
            &StaticSemanticOracle,
            &mut anchor,
            FocusModality::Keyboard,
            Some(b_btn),
            None,
            &mut scratch,
        )
    });
    assert_eq!(allocs, 0, "simultaneous nested modal close must allocate 0 bytes");
    assert_eq!(
        res,
        FocusRecoveryResult::Moved {
            previous: Some(b_btn),
            next: outer_target,
            modality: FocusModality::Programmatic,
            focus_visible: true,
        },
        "outer modal_A's explicit return_focus_id must be preserved when inner keep_mounted modal_B closes simultaneously with empty return_focus_id"
    );
}
