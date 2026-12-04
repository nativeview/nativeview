//! Edge-case tests for `FocusTrap` (wrap-around, disabled skipping, restore) and `RovingFocus`.

use nativeview_ui::prelude::*;

#[test]
fn focus_trap_wrap_around_disabled_skipping_and_restore_edge_cases() {
    let mut trap = FocusTrap::new([
        FocusableEntry::disabled("a", true),
        FocusableEntry::new("b"),
        FocusableEntry::disabled("c", true),
        FocusableEntry::new("d"),
    ]);

    // Ignored when closed.
    assert_eq!(trap.handle_key("Tab", false), FocusTrapAction::Ignored);
    assert_eq!(trap.handle_key("Escape", false), FocusTrapAction::Ignored);

    // Activates on first enabled ("b"), remembers previous focus.
    assert_eq!(trap.activate(Some("trigger-1".into())), Some("b"));
    assert_eq!(trap.previous_focus(), Some("trigger-1"));

    // Tab skips disabled "c" -> "d", wraps around skipping disabled "a" -> "b".
    assert_eq!(
        trap.handle_key("Tab", false),
        FocusTrapAction::FocusChanged("d".into())
    );
    assert_eq!(
        trap.handle_key("Tab", false),
        FocusTrapAction::FocusChanged("b".into())
    );
    // Shift+Tab wraps backward skipping disabled "a" -> "d".
    assert_eq!(
        trap.handle_key("Tab", true),
        FocusTrapAction::FocusChanged("d".into())
    );

    // Disabling active item moves focus to remaining enabled item.
    trap.scope_mut().set_disabled("d", true);
    assert_eq!(trap.active(), Some("b"));

    // Escape is a runtime close request, never the trap's: it stays open and focused.
    assert_eq!(trap.handle_key("Escape", false), FocusTrapAction::Ignored);
    assert!(trap.is_open());
    assert_eq!(trap.active(), Some("b"));

    // Deactivation clears focus and returns the previous focus.
    assert_eq!(trap.deactivate(), Some("trigger-1".into()));
    assert!(!trap.is_open());
    assert_eq!(trap.active(), None);

    // Empty and all-disabled traps never panic.
    let mut empty_trap = FocusTrap::new(Vec::<FocusableEntry>::new());
    assert_eq!(empty_trap.activate(None), None);
    assert_eq!(empty_trap.handle_key("Tab", false), FocusTrapAction::Ignored);
    assert_eq!(empty_trap.handle_key("Tab", true), FocusTrapAction::Ignored);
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

    // All-disabled roving focus returns None gracefully.
    let mut all_dis = RovingFocus::with_items(
        Orientation::Vertical,
        [FocusableEntry::disabled("x", true)],
    );
    assert_eq!(all_dis.active_index(), None);
    assert_eq!(all_dis.handle_key("ArrowDown"), None);
    assert_eq!(all_dis.tab_index_for(0), -1);
}
