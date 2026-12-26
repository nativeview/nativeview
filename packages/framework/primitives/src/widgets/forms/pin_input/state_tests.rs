//! Unit tests for [`super::PinInputState`] and [`super::PinInputStatus`].

use super::*;

#[test]
fn pin_input_status_tokens_and_default() {
    assert_eq!(PinInputStatus::default(), PinInputStatus::Idle);
    assert_eq!(PinInputStatus::Idle.as_str(), "idle");
    assert_eq!(PinInputStatus::Verifying.as_str(), "verifying");
    assert_eq!(PinInputStatus::Error.as_str(), "error");
    assert_eq!(PinInputStatus::Success.as_str(), "success");
}

#[test]
fn pin_input_paste_split_numeric_filter_and_backspace() {
    let mut s = PinInputState::new(4, true);
    assert!(s.insert_text("12-a34"));
    assert_eq!(s.value(), "1234");
    assert!(s.is_complete());
    assert!(s.backspace());
    assert_eq!(s.value(), "123");
    assert!(!s.is_complete());
}

#[test]
fn pin_input_separator_stripping_in_numeric_and_alphanumeric_modes() {
    let mut num = PinInputState::new(6, true);
    assert!(num.set_value("331-342"));
    assert_eq!(num.value(), "331342");
    assert_eq!(num.active_index(), 5);

    let mut spaced = PinInputState::new(6, true);
    assert!(spaced.set_value("331 342"));
    assert_eq!(spaced.value(), "331342");

    // En-dash, em-dash, middle dot, whitespace, and control chars stripped in alphanumeric mode too.
    let mut alpha = PinInputState::new(6, false);
    assert!(alpha.set_value("AB\u{2013}CD\u{2014}E\u{00B7}F\t\n\0"));
    assert_eq!(alpha.value(), "ABCDEF");
    assert!(alpha.is_complete());
}

#[test]
fn pin_input_set_value_clear_delete_and_set_slot() {
    let mut s = PinInputState::new(6, true);
    assert!(!s.clear());
    assert!(!s.delete());

    assert!(s.set_value("012"));
    assert_eq!(s.slot(0), Some('0'));
    assert_eq!(s.slot(1), Some('1'));
    assert_eq!(s.slot(2), Some('2'));
    assert_eq!(s.slot(3), None);
    assert_eq!(s.active_index(), 3);
    // Idempotent set_value reports unchanged.
    assert!(!s.set_value("01-2"));

    // Delete clears active slot without stepping backward.
    s.focus(1);
    assert!(s.delete());
    assert_eq!(s.slot(1), None);
    assert_eq!(s.active_index(), 1);
    assert!(!s.delete());

    // set_slot replaces a single slot and advances active_index.
    assert!(s.set_slot(1, '0'));
    assert_eq!(s.slot(1), Some('0'));
    assert_eq!(s.active_index(), 2);
    assert!(!s.set_slot(2, 'x'));
    assert!(!s.set_slot(99, '5'));

    assert!(s.clear());
    assert!(s.is_empty());
    assert_eq!(s.active_index(), 0);
    assert!(!s.clear());
}

#[test]
fn pin_input_apply_text_input_edge_cases() {
    // 1. SelectAll + Backspace (`next_text = ""`) clears all slots even when active_index < len - 1.
    let mut s = PinInputState::new(6, true);
    s.set_value("123456");
    s.focus(2);
    assert!(s.apply_text_input("123456", ""));
    assert!(s.is_empty());
    assert_eq!(s.active_index(), 0);

    // 2. Typing a single digit while focused on an already-filled middle slot replaces ONLY that
    //    slot and preserves all later slots (both when native caret is at end or in middle).
    s.set_value("123456");
    s.focus(1);
    assert!(s.apply_text_input("123456", "1234569"));
    assert_eq!(s.value(), "193456");
    assert_eq!(s.active_index(), 2);

    assert!(s.apply_text_input("193456", "1903456"));
    assert_eq!(s.value(), "190456");
    assert_eq!(s.slot(2), Some('0'));
    assert_eq!(s.active_index(), 3);

    // 3. Full paste while focused on non-zero slot fills from slot 0.
    s.clear();
    s.set_value("12");
    assert_eq!(s.active_index(), 2);
    assert!(s.apply_text_input("12", "12331-342"));
    assert_eq!(s.value(), "331342");
    assert!(s.is_complete());

    s.clear();
    s.focus(2);
    assert!(s.apply_text_input("", "331 342"));
    assert_eq!(s.value(), "331342");
    assert!(s.is_complete());

    // 4. Typing '0' into an empty slot sets Some('0') distinct from None.
    s.clear();
    assert!(s.apply_text_input("", "0"));
    assert_eq!(s.slot(0), Some('0'));
    assert_eq!(s.slot(1), None);
    assert_eq!(s.active_index(), 1);
}

#[test]
fn pin_input_visual_navigation_and_group_predicates() {
    let mut s = PinInputState::new(6, true);
    assert!(s.is_group_active(0, 3));
    assert!(!s.is_group_active(3, 6));
    assert!(!s.is_group_filled(0, 3));
    assert!(!s.is_group_filled(3, 3));
    assert!(!s.is_group_active(6, 8));

    // LTR: +1 moves right (index increases), -1 moves left (index decreases).
    s.move_visual(1, false);
    assert_eq!(s.active_index(), 1);
    s.move_visual(-1, false);
    assert_eq!(s.active_index(), 0);

    // RTL: ArrowLeft (-1) advances visually right-to-left (index increases), ArrowRight (+1) decreases.
    s.move_visual(-1, true);
    assert_eq!(s.active_index(), 1);
    s.move_visual(-1, true);
    assert_eq!(s.active_index(), 2);
    s.move_visual(1, true);
    assert_eq!(s.active_index(), 1);

    s.set_value("123");
    assert!(s.is_group_filled(0, 3));
    assert!(!s.is_group_filled(3, 6));
    assert!(!s.is_group_active(0, 3));
    assert!(s.is_group_active(3, 6));
}

#[test]
fn pin_input_hit_test_slot_exact_gap_rtl_and_empty() {
    use nativeview_engine::LayoutRect;
    use super::state::hit_test_slot;

    let rect = |x: f32, y: f32, w: f32, h: f32| {
        Some(LayoutRect { x, y, width: w, height: h })
    };

    // Empty / all-None / degenerate rects / non-finite pointer coordinates.
    assert_eq!(hit_test_slot(&[], 10.0, 10.0), None);
    assert_eq!(hit_test_slot(&[None, None], 10.0, 10.0), None);
    assert_eq!(hit_test_slot(&[rect(0.0, 0.0, 0.0, 40.0)], 0.0, 20.0), None);
    assert_eq!(
        hit_test_slot(&[rect(0.0, 0.0, 40.0, 40.0)], f32::NAN, 10.0),
        None
    );

    // 6-slot LTR layout with a 40px separator gap between group 0..3 and group 3..6.
    let ltr = [
        rect(0.0, 0.0, 40.0, 48.0),
        rect(48.0, 0.0, 40.0, 48.0),
        rect(96.0, 0.0, 40.0, 48.0),
        rect(176.0, 0.0, 40.0, 48.0),
        rect(224.0, 0.0, 40.0, 48.0),
        rect(272.0, 0.0, 40.0, 48.0),
    ];
    // Exact interior and boundary hits.
    assert_eq!(hit_test_slot(&ltr, 20.0, 24.0), Some(0));
    assert_eq!(hit_test_slot(&ltr, 224.0, 0.0), Some(4));
    assert_eq!(hit_test_slot(&ltr, 312.0, 48.0), Some(5));
    // Gap between groups (slot 2 center = 116, slot 3 center = 196; midpoint = 156).
    assert_eq!(hit_test_slot(&ltr, 150.0, 24.0), Some(2));
    assert_eq!(hit_test_slot(&ltr, 162.0, 24.0), Some(3));
    // Vertical scroll offset: y outside rect still resolves by horizontal center.
    assert_eq!(hit_test_slot(&ltr, 244.0, 220.0), Some(4));

    // RTL layout: logical index 0 is rightmost, index 2 is leftmost.
    let rtl = [
        rect(200.0, 0.0, 40.0, 48.0),
        rect(150.0, 0.0, 40.0, 48.0),
        rect(100.0, 0.0, 40.0, 48.0),
    ];
    assert_eq!(hit_test_slot(&rtl, 220.0, 20.0), Some(0));
    assert_eq!(hit_test_slot(&rtl, 120.0, 20.0), Some(2));
    assert_eq!(hit_test_slot(&rtl, 142.0, 20.0), Some(2));
    assert_eq!(hit_test_slot(&rtl, 148.0, 20.0), Some(1));
}
