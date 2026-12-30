//! Edge-case tests for `FocusTrap` (wrap-around, disabled skipping, restore) and `RovingFocus`.

use nativeview_ui::prelude::*;

#[test]
fn focus_trap_wrap_around_disabled_skipping_and_restore_edge_cases() {
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_tables::tables::{Accessibility, AriaRole, DebugId, Interaction};

    nativeview_tables::tables::register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (root, a, b, c, d, opener) = {
        let mut tx = store.tx();
        let opener = tx.create();
        tx.edit::<DebugId>(opener).id("trigger-1");
        tx.edit::<Accessibility>(opener).role(Some(AriaRole::Button));
        tx.edit::<Interaction>(opener).focusable(true);

        let root = tx.create();
        let a = tx.create();
        tx.edit::<DebugId>(a).id("a");
        tx.edit::<Accessibility>(a).role(Some(AriaRole::Button));
        tx.edit::<Interaction>(a).disabled(true);

        let b = tx.create();
        tx.edit::<DebugId>(b).id("b");
        tx.edit::<Accessibility>(b).role(Some(AriaRole::Button));

        let c = tx.create();
        tx.edit::<DebugId>(c).id("c");
        tx.edit::<Accessibility>(c).role(Some(AriaRole::Button));
        tx.edit::<Interaction>(c).disabled(true);

        let d = tx.create();
        tx.edit::<DebugId>(d).id("d");
        tx.edit::<Accessibility>(d).role(Some(AriaRole::Button));

        tx.set_children(root, &[a, b, c, d]);
        tx.set_children(NodeId::ROOT, &[opener, root]);
        tx.commit_into(&mut changes);
        (root, a, b, c, d, opener)
    };
    let _ = (a, c, opener);

    let mut trap = FocusTrap::default();

    // Ignored when closed.
    assert_eq!(trap.handle_key_in_store(&store, root, None, "Tab", false), FocusTrapAction::Ignored);
    assert_eq!(trap.handle_key_in_store(&store, root, None, "Escape", false), FocusTrapAction::Ignored);

    // Activates on first enabled ("b"), remembers previous focus.
    assert_eq!(trap.activate_in_store(&store, root, Some("trigger-1".into())), Some("b".into()));
    assert_eq!(trap.previous_focus(), Some("trigger-1"));
    assert_eq!(trap.active_dom_id(), Some("b"));

    // Tab skips disabled "c" -> "d", wraps around skipping disabled "a" -> "b".
    assert_eq!(
        trap.handle_key_in_store(&store, root, Some(b), "Tab", false),
        FocusTrapAction::FocusChanged("d".into())
    );
    assert_eq!(
        trap.handle_key_in_store(&store, root, Some(d), "Tab", false),
        FocusTrapAction::FocusChanged("b".into())
    );
    // Shift+Tab wraps backward skipping disabled "a" -> "d".
    assert_eq!(
        trap.handle_key_in_store(&store, root, Some(b), "Tab", true),
        FocusTrapAction::FocusChanged("d".into())
    );

    // Disabling active item "d" dynamically makes next Tab land cleanly on "b".
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(d).disabled(true);
        tx.commit_into(&mut changes);
    }
    assert_eq!(
        trap.handle_key_in_store(&store, root, Some(d), "Tab", false),
        FocusTrapAction::FocusChanged("b".into())
    );

    // Escape is a runtime close request, never the trap's: it stays open and focused.
    assert_eq!(trap.handle_key_in_store(&store, root, Some(b), "Escape", false), FocusTrapAction::Ignored);
    assert!(trap.is_open());
    assert_eq!(trap.active(), Some("b"));

    // Deactivation clears focus and restores the live validated trigger.
    assert_eq!(trap.deactivate_in_store(&store), Some("trigger-1".into()));
    assert!(!trap.is_open());
    assert_eq!(trap.active(), None);

    // Empty trap never panics.
    let empty_root = {
        let mut tx = store.tx();
        let e = tx.create();
        tx.set_children(NodeId::ROOT, &[opener, root, e]);
        tx.commit_into(&mut changes);
        e
    };
    let mut empty_trap = FocusTrap::default();
    assert_eq!(empty_trap.activate_in_store(&store, empty_root, None), None);
    assert_eq!(empty_trap.handle_key_in_store(&store, empty_root, None, "Tab", false), FocusTrapAction::Ignored);
    assert_eq!(empty_trap.handle_key_in_store(&store, empty_root, None, "Tab", true), FocusTrapAction::Ignored);

    // A container that asks for the focus keeps it, and Tab goes to its first element.
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(root).focusable(true).tab_index(Some(-1)).autofocus(true);
        tx.commit_into(&mut changes);
    }
    let mut trap = FocusTrap::default();
    assert!(trap.activate_in_store(&store, root, None).is_some());
    assert_eq!(trap.active_node(), Some(root));
    assert_eq!(trap.handle_key_in_store(&store, root, Some(root), "Tab", false), FocusTrapAction::FocusChanged("b".into()));
    // Unless an element in it asks for it that can take it.
    for (disabled, gets_it) in [(true, root), (false, d)] {
        let mut tx = store.tx();
        tx.edit::<Interaction>(d).autofocus(true).disabled(disabled);
        tx.commit_into(&mut changes);
        let mut trap = FocusTrap::default();
        assert!(trap.activate_in_store(&store, root, None).is_some());
        assert_eq!(trap.active_node(), Some(gets_it), "disabled: {disabled}");
    }
}

#[test]
fn roving_focus_horizontal_vertical_disabled_and_non_looping() {
    let mut h = RovingFocus::with_items(
        Orientation::Horizontal,
        [
            FocusableEntry::disabled("t0", true),
            FocusableEntry::new("t1"),
            FocusableEntry::disabled("t2", true),
            FocusableEntry::new("t3"),
            FocusableEntry::disabled("t4", true),
        ],
    );
    assert_eq!(h.active_index(), Some(1));
    assert_eq!(h.tab_index_for(0), -1);
    assert_eq!(h.tab_index_for(1), 0);
    assert_eq!(h.tab_index_for(3), -1);

    // Vertical keys ignored in horizontal mode.
    assert_eq!(h.handle_key("ArrowDown"), None);
    assert_eq!(h.handle_key("ArrowRight"), Some(3));
    assert_eq!(h.handle_key("ArrowRight"), Some(1)); // wraps skipping t4 and t0
    assert_eq!(h.handle_key("End"), Some(3));
    assert_eq!(h.handle_key("Home"), Some(1));

    // Non-looping vertical menu clamps at enabled ends.
    let mut v = RovingFocus::with_items(
        Orientation::Vertical,
        [
            FocusableEntry::new("m0"),
            FocusableEntry::disabled("m1", true),
            FocusableEntry::new("m2"),
        ],
    )
    .with_loop(false);
    assert_eq!(v.handle_key("ArrowUp"), Some(0));
    assert_eq!(v.handle_key("ArrowDown"), Some(2));
    assert_eq!(v.handle_key("ArrowDown"), Some(2));

    // What is disabled while it is active keeps its place: nothing is active, and the keys go on from there.
    let three = |off: &str| ["m0", "m1", "m2"].map(|id| FocusableEntry::disabled(id, id == off)).to_vec();
    v.set_items(three(""));
    v.set_active_id("m1");
    v.set_items(three("m1"));
    assert_eq!((v.active_id(), v.active_index()), (None, Some(1)));
    assert_eq!([0, 1, 2].map(|at| v.tab_index_for(at)), [0, -1, -1], "Tab still finds one");
    v.set_items(three(""));
    assert_eq!(v.active_id(), Some("m1"), "it is back");
    v.set_items(three("m1"));
    assert_eq!(v.handle_key("ArrowDown"), Some(2));
    v.set_active_id("m1");
    v.set_items(three("m1"));
    assert_eq!(v.handle_key("ArrowUp"), Some(0));

    // All-disabled roving focus returns None gracefully.
    let mut all_dis = RovingFocus::with_items(
        Orientation::Vertical,
        [FocusableEntry::disabled("x", true)],
    );
    assert_eq!(all_dis.active_index(), None);
    assert_eq!(all_dis.handle_key("ArrowDown"), None);
    assert_eq!(all_dis.tab_index_for(0), -1);
}
