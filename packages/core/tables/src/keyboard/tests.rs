use super::*;

#[test]
fn effective_bottom_inset_prevents_double_padding_and_home_indicator_sum() {
    // Keyboard closed -> respects bottom safe area regardless of resize mode.
    assert_eq!(effective_bottom_inset(34.0, KeyboardInsets::HIDDEN), 34.0);
    let closed_resize = KeyboardInsets::new(0.0, 0, KeyboardInsetFlags::OS_ADJUSTS_RESIZE);
    assert_eq!(effective_bottom_inset(24.0, closed_resize), 24.0);

    // Stale non-zero height while visible == false is ignored.
    let stale_closed =
        KeyboardInsets::new(310.0, 250, KeyboardInsetFlags::INTERACTIVE_DISMISS);
    assert_eq!(effective_bottom_inset(34.0, stale_closed), 34.0);
    let stale_closed_resize = KeyboardInsets::new(
        310.0,
        250,
        KeyboardInsetFlags::INTERACTIVE_DISMISS | KeyboardInsetFlags::OS_ADJUSTS_RESIZE,
    );
    assert_eq!(effective_bottom_inset(24.0, stale_closed_resize), 24.0);

    // iOS / edge-to-edge overlay: max(safe_area_bottom, keyboard.height), NEVER sum!
    let ios_open = KeyboardInsets::new(
        336.0,
        250,
        KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::INTERACTIVE_DISMISS,
    );
    assert_eq!(effective_bottom_inset(34.0, ios_open), 336.0);
    assert_eq!(ios_open.effective_bottom_inset(34.0), 336.0);

    // iOS interactive drag-dismiss below home-indicator height smoothly floors at safe area.
    let ios_dragging = KeyboardInsets::new(
        18.0,
        0,
        KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::INTERACTIVE_DISMISS,
    );
    assert_eq!(effective_bottom_inset(34.0, ios_dragging), 34.0);

    // Android adjustResize: zero double-padding when keyboard is open.
    let android_open = KeyboardInsets::new(
        300.0,
        200,
        KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::OS_ADJUSTS_RESIZE,
    );
    assert!(android_open.os_adjusts_resize());
    assert_eq!(effective_bottom_inset(24.0, android_open), 0.0);

    // Non-finite, negative & zero-height show notifications normalize to hidden (`!visible()`, RN #59559).
    let zero_show = KeyboardInsets::new(
        0.0,
        250,
        KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::INTERACTIVE_DISMISS,
    );
    assert_eq!(zero_show.height, 0.0);
    assert!(!zero_show.visible());
    assert!(zero_show.interactive_dismiss());
    assert_eq!(effective_bottom_inset(34.0, zero_show), 34.0);

    let mut raw_empty_show = [0u8; 8];
    raw_empty_show[4..6].copy_from_slice(&250u16.to_le_bytes());
    raw_empty_show[6..8].copy_from_slice(&KeyboardInsetFlags::VISIBLE.bits().to_le_bytes());
    let decoded_empty = KeyboardInsets::from_le_bytes(raw_empty_show);
    assert_eq!(decoded_empty.height, 0.0);
    assert!(!decoded_empty.visible());

    assert_eq!(
        effective_bottom_inset(
            f32::NAN,
            KeyboardInsets::new(-10.0, 0, KeyboardInsetFlags::VISIBLE),
        ),
        0.0
    );
    assert_eq!(
        effective_bottom_inset(
            -5.0,
            KeyboardInsets::new(f32::INFINITY, 0, KeyboardInsetFlags::VISIBLE),
        ),
        0.0
    );

    // Canonical 8-byte LE wire roundtrip truncates unknown reserved bits.
    let wire = ios_open.to_le_bytes();
    assert_eq!(KeyboardInsets::from_le_bytes(wire), ios_open);
    let mut polluted = wire;
    polluted[7] = 0xFF;
    assert_eq!(KeyboardInsets::from_le_bytes(polluted), ios_open);
}

#[test]
fn visual_viewport_derivation_handles_keyboard_chrome_and_pinch_zoom() {
    // Mobile Safari keyboard opens: layout=844, visual=508 -> occluded=336px.
    let kb = keyboard_insets_from_visual_viewport(844.0, 508.0, 0.0, 1.0);
    assert!(kb.visible());
    assert!(!kb.os_adjusts_resize());
    assert_eq!(kb.height, 336.0);

    // Account for visualViewport.offsetTop when scrolled.
    let kb_scrolled = keyboard_insets_from_visual_viewport(844.0, 508.0, 20.0, 1.0);
    assert!(kb_scrolled.visible());
    assert_eq!(kb_scrolled.height, 316.0);

    // Small URL-bar delta (< 80px) does not falsely report a keyboard.
    assert_eq!(
        keyboard_insets_from_visual_viewport(844.0, 790.0, 0.0, 1.0),
        KeyboardInsets::HIDDEN
    );

    // Pinch-zoom shrinks visualViewport.height without opening a keyboard.
    assert_eq!(
        keyboard_insets_from_visual_viewport(844.0, 422.0, 0.0, 2.0),
        KeyboardInsets::HIDDEN
    );
}

#[test]
fn layout_resize_derivation_reports_os_adjusted_keyboard() {
    // Chrome Android `resizes-content`: 852 -> 516 layout height = 336px keyboard.
    let kb = keyboard_insets_from_layout_resize(852.0, 516.0);
    assert!(kb.visible() && kb.os_adjusts_resize());
    assert_eq!(kb.height, 336.0);
    // The surface already shrank, so sticky bottom UI adds nothing.
    assert_eq!(effective_bottom_inset(34.0, kb), 0.0);

    // Exactly the threshold counts; toolbar-sized shrinks do not.
    assert!(keyboard_insets_from_layout_resize(852.0, 852.0 - VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX).visible());
    assert_eq!(keyboard_insets_from_layout_resize(852.0, 796.0), KeyboardInsets::HIDDEN);
    // Growth past the baseline, zero, negative and non-finite inputs are hidden.
    for (base, layout) in [
        (852.0, 900.0),
        (852.0, 0.0),
        (852.0, -10.0),
        (f32::NAN, 500.0),
        (852.0, f32::NAN),
        (f32::INFINITY, 500.0),
        (852.0, f32::INFINITY),
    ] {
        assert_eq!(keyboard_insets_from_layout_resize(base, layout), KeyboardInsets::HIDDEN, "{base} {layout}");
    }
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> KeyboardRect {
    KeyboardRect { x, y, width, height }
}

#[test]
fn virtual_keyboard_rect_reports_the_docked_overlay_exactly() {
    // Pixel 9 Chrome, 412x915 layout: Gboard rect at y=600 height 315 → 315 covered.
    let kb = keyboard_insets_from_virtual_keyboard(rect(0.0, 600.0, 412.0, 315.0), 412.0, 915.0, 1.0);
    assert_eq!(kb, KeyboardInsets::new(315.0, 0, KeyboardInsetFlags::VISIBLE));
    assert!(!kb.os_adjusts_resize());
    // The keyboard ends above a gesture bar inside the dock slack: still docked, covers to the bottom.
    let above_nav = keyboard_insets_from_virtual_keyboard(rect(0.0, 580.0, 412.0, 300.0), 412.0, 915.0, 1.0);
    assert_eq!(above_nav.height, 335.0);
    // Closed (empty rect), hardware keyboard (empty rect / 48px suggestion strip): hidden.
    for closed in [rect(0.0, 0.0, 0.0, 0.0), rect(0.0, 915.0, 412.0, 0.0), rect(0.0, 867.0, 412.0, 48.0)] {
        assert_eq!(keyboard_insets_from_virtual_keyboard(closed, 412.0, 915.0, 1.0), KeyboardInsets::HIDDEN, "{closed:?}");
    }
    // Exactly the threshold counts.
    let edge = keyboard_insets_from_virtual_keyboard(rect(0.0, 835.0, 412.0, 80.0), 412.0, 915.0, 1.0);
    assert_eq!(edge.height, VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX);
}

#[test]
fn virtual_keyboard_split_floating_zoom_and_garbage_report_hidden() {
    // iPad-style split keyboard: two halves → the rect spans less than the width.
    assert_eq!(keyboard_insets_from_virtual_keyboard(rect(0.0, 700.0, 400.0, 324.0), 1024.0, 1024.0, 1.0), KeyboardInsets::HIDDEN);
    // Floating keyboard in the middle of the screen: full-ish width would still be undocked.
    assert_eq!(keyboard_insets_from_virtual_keyboard(rect(0.0, 300.0, 412.0, 280.0), 412.0, 915.0, 1.0), KeyboardInsets::HIDDEN);
    assert_eq!(keyboard_insets_from_virtual_keyboard(rect(60.0, 500.0, 300.0, 250.0), 412.0, 915.0, 1.0), KeyboardInsets::HIDDEN);
    // Pinch zoom.
    assert_eq!(keyboard_insets_from_virtual_keyboard(rect(0.0, 600.0, 412.0, 315.0), 412.0, 915.0, 1.5), KeyboardInsets::HIDDEN);
    // Rect taller than the layout (landscape phone, keyboard reported in screen px): clamped.
    let tall = keyboard_insets_from_virtual_keyboard(rect(0.0, -20.0, 915.0, 420.0), 915.0, 400.0, 1.0);
    assert_eq!(tall.height, 400.0);
    for bad in [f32::NAN, f32::INFINITY, -1.0, 0.0] {
        assert_eq!(keyboard_insets_from_virtual_keyboard(rect(0.0, 600.0, 412.0, 315.0), bad, 915.0, 1.0), KeyboardInsets::HIDDEN);
        assert_eq!(keyboard_insets_from_virtual_keyboard(rect(0.0, 600.0, 412.0, 315.0), 412.0, bad, 1.0), KeyboardInsets::HIDDEN);
    }
    assert_eq!(keyboard_insets_from_virtual_keyboard(rect(0.0, f32::NAN, 412.0, 315.0), 412.0, 915.0, 1.0), KeyboardInsets::HIDDEN);
}

#[test]
fn safari_pan_is_undone_only_at_page_zoom_on_a_surface_owning_the_viewport() {
    // iOS Safari 27.0 measured: layout 714, visual 384 panned by 330.
    assert!(keyboard_pan_to_undo(330.0, 1.0, false));
    // Panned, the keyboard covers nothing of the (shifted) layout viewport…
    assert_eq!(keyboard_insets_from_visual_viewport(714.0, 384.0, 330.0, 1.0), KeyboardInsets::HIDDEN);
    // …once the pan is undone it covers 330.
    assert_eq!(keyboard_insets_from_visual_viewport(714.0, 384.0, 0.0, 1.0).height, 330.0);
    // A partial pan (field near the top) leaves part of the keyboard over the layout viewport.
    assert_eq!(keyboard_insets_from_visual_viewport(714.0, 384.0, 120.0, 1.0).height, 210.0);
    // Sub-pixel offsets, pinch-zoom pans, scrolling documents and garbage are left alone.
    assert!(!keyboard_pan_to_undo(0.5, 1.0, false));
    assert!(!keyboard_pan_to_undo(330.0, 2.0, false));
    assert!(!keyboard_pan_to_undo(330.0, 1.0, true));
    assert!(!keyboard_pan_to_undo(f32::NAN, 1.0, false));
    assert!(!keyboard_pan_to_undo(-30.0, 1.0, false));
    // Zoom within the tolerance (Safari reports 1.0000x jitter) still undoes.
    assert!(keyboard_pan_to_undo(330.0, PINCH_ZOOM_SCALE, false));
}

#[test]
fn reveal_limit_sits_above_an_overlay_and_at_the_bottom_of_a_resized_page() {
    let overlay = KeyboardInsets::new(330.0, 0, KeyboardInsetFlags::VISIBLE);
    assert_eq!(keyboard_reveal_limit(714.0, overlay), Some(714.0 - 330.0 - KEYBOARD_REVEAL_MARGIN_PX));
    let resized = KeyboardInsets::new(330.0, 0, KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::OS_ADJUSTS_RESIZE);
    assert_eq!(keyboard_reveal_limit(384.0, resized), Some(384.0));
    assert_eq!(keyboard_reveal_limit(714.0, KeyboardInsets::HIDDEN), None);
    // A keyboard taller than the page clamps to the top.
    assert_eq!(keyboard_reveal_limit(200.0, overlay), Some(0.0));
    for bad in [f32::NAN, 0.0, -5.0] {
        assert_eq!(keyboard_reveal_limit(bad, overlay), None);
    }
}

#[test]
fn keyboard_mode_names_round_trip() {
    for mode in KeyboardMode::ALL {
        assert_eq!(KeyboardMode::from_name(mode.name()), Some(mode));
    }
    assert_eq!(KeyboardMode::from_name(" Overlay "), Some(KeyboardMode::Overlay));
    assert_eq!(KeyboardMode::from_name("RESIZE"), Some(KeyboardMode::Resize));
    assert_eq!(KeyboardMode::from_name("pan"), None);
    assert_eq!(KeyboardMode::default(), KeyboardMode::Auto);
}
