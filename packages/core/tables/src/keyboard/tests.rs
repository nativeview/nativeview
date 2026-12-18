use nativeview_abi::NvLayoutRect;

use super::*;
use nativeview_abi::document_head::InteractiveWidget;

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

fn rect(x: f32, y: f32, width: f32, height: f32) -> NvLayoutRect {
    NvLayoutRect { x, y, width, height }
}

#[test]
fn virtual_keyboard_rect_reports_the_docked_overlay_exactly() {
    // Pixel 9 Chrome, 412x915 layout: Gboard rect at y=600 height 315 → 315 covered.
    let kb = keyboard_insets_from_virtual_keyboard(rect(0.0, 600.0, 412.0, 315.0), 412.0, 915.0, 1.0);
    assert_eq!(kb, KeyboardInsets::new(315.0, 0, KeyboardInsetFlags::VISIBLE));
    assert!(!kb.os_adjusts_resize());
    // Chrome for Android 124 (Android 15 emulator, Gboard), measured: a docked 312px keyboard over
    // a 783px layout reported at y=52. Only the size counts.
    let measured = keyboard_insets_from_virtual_keyboard(rect(0.0, 52.0, 411.0, 312.0), 411.43, 783.24, 1.0);
    assert_eq!(measured, KeyboardInsets::new(312.0, 0, KeyboardInsetFlags::VISIBLE));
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
    // Floating keyboards are narrower than the page.
    assert_eq!(keyboard_insets_from_virtual_keyboard(rect(60.0, 500.0, 300.0, 250.0), 412.0, 915.0, 1.0), KeyboardInsets::HIDDEN);
    // Pinch zoom.
    assert_eq!(keyboard_insets_from_virtual_keyboard(rect(0.0, 600.0, 412.0, 315.0), 412.0, 915.0, 1.5), KeyboardInsets::HIDDEN);
    // Width at the dock ratio counts, just below does not.
    let at_ratio = 412.0 * KEYBOARD_DOCK_MIN_WIDTH_RATIO;
    assert!(keyboard_insets_from_virtual_keyboard(rect(0.0, 600.0, at_ratio, 315.0), 412.0, 915.0, 1.0).visible());
    assert!(!keyboard_insets_from_virtual_keyboard(rect(0.0, 600.0, at_ratio - 1.0, 315.0), 412.0, 915.0, 1.0).visible());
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
    assert_eq!(keyboard_reveal_limit(384.0, resized), Some(384.0 - KEYBOARD_REVEAL_MARGIN_PX));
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

// Browser keyboard tracker (`tracker.rs`).

const RESIZED: KeyboardInsetFlags = KeyboardInsetFlags::VISIBLE.union(KeyboardInsetFlags::OS_ADJUSTS_RESIZE);

fn sample(w: f32, h: f32, vh: f32, focus: bool) -> ViewportSample {
    ViewportSample {
        layout_width: w,
        layout_height: h,
        visual_height: vh,
        visual_offset_top: 0.0,
        visual_scale: 1.0,
        editable_focus: focus,
        page_scrolls: false,
        screen_extent: 0.0,
        keyboard_rect: NvLayoutRect::default(),
    }
}

fn vk_sample(w: f32, h: f32, rect: NvLayoutRect) -> ViewportSample {
    ViewportSample { keyboard_rect: rect, ..sample(w, h, h, true) }
}

fn insets(t: &mut KeyboardTracker, s: ViewportSample) -> KeyboardInsets {
    t.read(s).insets
}

#[test]
fn tier_follows_the_virtual_keyboard_api_unless_the_app_wants_resize() {
    assert_eq!(BrowserKeyboardTier::detect(true, KeyboardMode::Auto), BrowserKeyboardTier::VirtualKeyboard);
    assert_eq!(BrowserKeyboardTier::detect(true, KeyboardMode::Overlay), BrowserKeyboardTier::VirtualKeyboard);
    assert_eq!(BrowserKeyboardTier::detect(true, KeyboardMode::Resize), BrowserKeyboardTier::VisualViewport);
    for mode in KeyboardMode::ALL {
        assert_eq!(BrowserKeyboardTier::detect(false, mode), BrowserKeyboardTier::VisualViewport);
    }
    assert_eq!(BrowserKeyboardTier::VirtualKeyboard.name(), "virtual-keyboard");
    assert_eq!(BrowserKeyboardTier::VisualViewport.name(), "visual-viewport");
}

#[test]
fn document_policy_overlays_with_the_api_and_picks_the_interactive_widget_otherwise() {
    let vk = BrowserKeyboardTier::VirtualKeyboard.document_policy(true, false, KeyboardMode::Auto);
    assert_eq!(vk, KeyboardDocumentPolicy { overlays_content: Some(true), interactive_widget: None, suppress_focus_zoom: false });
    // Chromium asked to resize: the API stays off so `resizes-content` applies.
    let chromium_resize = BrowserKeyboardTier::VisualViewport.document_policy(true, false, KeyboardMode::Resize);
    assert_eq!(
        chromium_resize,
        KeyboardDocumentPolicy {
            overlays_content: Some(false),
            interactive_widget: Some(InteractiveWidget::ResizesContent),
            suppress_focus_zoom: false,
        }
    );
    // Safari / Firefox: overlay keeps a measurable visual viewport (`resizes-visual`, never
    // `overlays-content`, which would hide the keyboard from every signal).
    let vv = |mode| BrowserKeyboardTier::VisualViewport.document_policy(false, false, mode);
    assert_eq!(vv(KeyboardMode::Overlay).interactive_widget, Some(InteractiveWidget::ResizesVisual));
    assert_eq!(vv(KeyboardMode::Auto).interactive_widget, Some(InteractiveWidget::ResizesContent));
    assert_eq!(vv(KeyboardMode::Resize).interactive_widget, Some(InteractiveWidget::ResizesContent));
    assert!(KeyboardMode::ALL.iter().all(|&m| vv(m).overlays_content.is_none()));
    // iOS WebKit: focus zoom is suppressed in every tier and mode.
    for tier in BrowserKeyboardTier::ALL {
        for mode in KeyboardMode::ALL {
            assert!(tier.document_policy(false, true, mode).suppress_focus_zoom);
            assert!(!tier.document_policy(true, false, mode).suppress_focus_zoom);
        }
    }
}

#[test]
fn virtual_keyboard_tier_reports_the_exact_overlay_and_ignores_viewport_shrinks() {
    let mut t = KeyboardTracker::new(BrowserKeyboardTier::VirtualKeyboard, true);
    assert_eq!(insets(&mut t, vk_sample(412.0, 915.0, NvLayoutRect::default())), KeyboardInsets::HIDDEN);
    let open = t.read(vk_sample(412.0, 915.0, rect(0.0, 600.0, 412.0, 315.0)));
    assert_eq!(open, KeyboardReading { insets: KeyboardInsets::new(315.0, 0, KeyboardInsetFlags::VISIBLE), undo_pan: false });
    // The visual viewport is irrelevant to this tier (no double counting with a shrunk one).
    let shrunk = ViewportSample { visual_height: 600.0, ..vk_sample(412.0, 915.0, rect(0.0, 600.0, 412.0, 315.0)) };
    assert_eq!(insets(&mut t, shrunk).height, 315.0);
    // Close.
    assert_eq!(insets(&mut t, vk_sample(412.0, 915.0, rect(0.0, 0.0, 0.0, 0.0))), KeyboardInsets::HIDDEN);
    // Rotation: landscape keyboard measured against the landscape layout.
    let land = insets(&mut t, vk_sample(915.0, 412.0, rect(0.0, 212.0, 915.0, 200.0)));
    assert_eq!(land, KeyboardInsets::new(200.0, 0, KeyboardInsetFlags::VISIBLE));
    // Floating and split keyboards (narrower than the page) cover no bottom band.
    assert_eq!(insets(&mut t, vk_sample(412.0, 915.0, rect(40.0, 400.0, 330.0, 250.0))), KeyboardInsets::HIDDEN);
    assert_eq!(insets(&mut t, vk_sample(1024.0, 1366.0, rect(0.0, 1000.0, 420.0, 366.0))), KeyboardInsets::HIDDEN);
    // Hardware keyboard: suggestion strip only.
    assert_eq!(insets(&mut t, vk_sample(412.0, 915.0, rect(0.0, 867.0, 412.0, 48.0))), KeyboardInsets::HIDDEN);
    // Pinch zoom.
    let zoomed = ViewportSample { visual_scale: 2.0, ..vk_sample(412.0, 915.0, rect(0.0, 600.0, 412.0, 315.0)) };
    assert_eq!(insets(&mut t, zoomed), KeyboardInsets::HIDDEN);
}

#[test]
fn overlay_keyboard_reports_visual_viewport_occlusion() {
    let mut t = KeyboardTracker::new(BrowserKeyboardTier::VisualViewport, true);
    assert_eq!(insets(&mut t, sample(393.0, 852.0, 852.0, false)), KeyboardInsets::HIDDEN);
    // iOS Safari / `resizes-visual` overlay: layout stays 852, visual shrinks to 516.
    assert_eq!(insets(&mut t, sample(393.0, 852.0, 516.0, true)), KeyboardInsets::new(336.0, 0, KeyboardInsetFlags::VISIBLE));
    // Overlay is reported even without a focused editable (e.g. focus moved into an iframe).
    assert!(insets(&mut t, sample(393.0, 852.0, 516.0, false)).visible());
    assert_eq!(insets(&mut t, sample(393.0, 852.0, 852.0, false)), KeyboardInsets::HIDDEN);
    // Threshold jitter: 79px of chrome is not a keyboard, 80px is.
    let below = 852.0 - (VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX - 1.0);
    assert_eq!(insets(&mut t, sample(393.0, 852.0, below, true)), KeyboardInsets::HIDDEN);
    let at = 852.0 - VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX;
    assert!(insets(&mut t, sample(393.0, 852.0, at, true)).visible());
}

#[test]
fn safari_keyboard_pan_is_undone_and_reported_as_an_overlay() {
    let mut t = KeyboardTracker::new(BrowserKeyboardTier::VisualViewport, true);
    t.read(sample(402.0, 714.0, 714.0, false));
    // iOS Simulator Safari 27.0, measured: 100dvh stays 714, visual viewport 384 panned by 330.
    let panned = ViewportSample { visual_offset_top: 330.0, ..sample(402.0, 714.0, 384.0, true) };
    assert_eq!(t.read(panned), KeyboardReading { insets: KeyboardInsets::new(330.0, 0, KeyboardInsetFlags::VISIBLE), undo_pan: true });
    // After the window scrolled back: same insets, nothing left to undo.
    assert_eq!(
        t.read(sample(402.0, 714.0, 384.0, true)),
        KeyboardReading { insets: KeyboardInsets::new(330.0, 0, KeyboardInsetFlags::VISIBLE), undo_pan: false }
    );
    // A document that scrolls on its own keeps the pan; only the still-covered part counts.
    let embedded = ViewportSample { page_scrolls: true, visual_offset_top: 120.0, ..sample(402.0, 714.0, 384.0, true) };
    assert_eq!(t.read(embedded), KeyboardReading { insets: KeyboardInsets::new(210.0, 0, KeyboardInsetFlags::VISIBLE), undo_pan: false });
    // A pinch-zoom pan is the user's: neither undone nor a keyboard.
    let pinch = ViewportSample { visual_scale: 2.0, visual_offset_top: 200.0, ..sample(402.0, 714.0, 357.0, false) };
    assert_eq!(t.read(pinch), KeyboardReading { insets: KeyboardInsets::HIDDEN, undo_pan: false });
    // iOS 26+ leaves a stale offset after the keyboard closes: undone, no keyboard.
    let ghost = ViewportSample { visual_offset_top: 330.0, ..sample(402.0, 714.0, 714.0, false) };
    assert_eq!(t.read(ghost), KeyboardReading { insets: KeyboardInsets::HIDDEN, undo_pan: true });
}

#[test]
fn layout_resize_keyboard_needs_touch_focus_and_a_same_width_baseline() {
    let mut t = KeyboardTracker::new(BrowserKeyboardTier::VisualViewport, true);
    // No baseline yet: the first sample becomes it, nothing is reported.
    assert_eq!(insets(&mut t, sample(393.0, 516.0, 516.0, true)), KeyboardInsets::HIDDEN);
    // Taller sample raises the baseline; the keyboard then shows as a resize.
    assert_eq!(insets(&mut t, sample(393.0, 852.0, 852.0, false)), KeyboardInsets::HIDDEN);
    assert_eq!(insets(&mut t, sample(393.0, 516.0, 516.0, true)), KeyboardInsets::new(336.0, 0, RESIZED));
    // Same shrink without an editable focus is a toolbar or split screen, not a keyboard.
    assert_eq!(insets(&mut t, sample(393.0, 516.0, 516.0, false)), KeyboardInsets::HIDDEN);
    // Rotation restarts the baseline at the new width.
    assert_eq!(insets(&mut t, sample(852.0, 393.0, 393.0, false)), KeyboardInsets::HIDDEN);
    let landscape = insets(&mut t, sample(852.0, 200.0, 200.0, true));
    assert_eq!(landscape, KeyboardInsets::new(193.0, 0, RESIZED));
    // Back in portrait the old baseline is gone too.
    assert_eq!(insets(&mut t, sample(393.0, 516.0, 516.0, true)), KeyboardInsets::HIDDEN);
}

#[test]
fn url_bar_collapse_in_resize_mode_is_not_a_keyboard() {
    let mut t = KeyboardTracker::new(BrowserKeyboardTier::VisualViewport, true);
    // URL bar visible (796), then collapsed by scrolling (852): the baseline is the taller one.
    t.read(sample(393.0, 796.0, 796.0, false));
    t.read(sample(393.0, 852.0, 852.0, false));
    // The bar re-expanding while a field has focus shrinks the page by 56px: below the threshold.
    assert_eq!(insets(&mut t, sample(393.0, 796.0, 796.0, true)), KeyboardInsets::HIDDEN);
    // Without focus, even a large shrink (split screen) is not a keyboard.
    assert_eq!(insets(&mut t, sample(393.0, 500.0, 500.0, false)), KeyboardInsets::HIDDEN);
    // With the bar expanded and the keyboard open, the shrink includes the bar; the surface sits
    // above both, so the `OS_ADJUSTS_RESIZE` result still pads nothing.
    let kb = insets(&mut t, sample(393.0, 460.0, 460.0, true));
    assert_eq!(kb, KeyboardInsets::new(392.0, 0, RESIZED));
}

#[test]
fn layout_heights_past_the_screen_never_become_the_baseline() {
    // Chrome for Android 124, measured: switching `overlaysContent` off reported `100dvh` as
    // 783 + 312 once; the next keyboard (layout 423) then read 672 instead of 360.
    let s = |h: f32, focus: bool| ViewportSample { screen_extent: 915.0, ..sample(412.0, h, h, focus) };
    let mut t = KeyboardTracker::new(BrowserKeyboardTier::VisualViewport, true);
    t.read(s(783.0, false));
    assert_eq!(t.read(s(1095.0, false)).insets, KeyboardInsets::HIDDEN);
    assert_eq!(insets(&mut t, s(423.0, true)), KeyboardInsets::new(360.0, 0, RESIZED));
    // The screen itself (layout = screen, e.g. fullscreen) still counts; unknown screens do not cap.
    t.read(s(915.0, false));
    assert_eq!(insets(&mut t, s(423.0, true)).height, 492.0);
    let mut unknown = KeyboardTracker::new(BrowserKeyboardTier::VisualViewport, true);
    unknown.read(sample(412.0, 1095.0, 1095.0, false));
    assert_eq!(insets(&mut unknown, sample(412.0, 423.0, 423.0, true)).height, 672.0);
}

#[test]
fn hardware_keyboard_and_desktop_resizes_never_report_a_keyboard() {
    // iPad with a hardware keyboard: focus changes nothing in the viewport.
    let mut ipad = KeyboardTracker::new(BrowserKeyboardTier::VisualViewport, true);
    ipad.read(sample(1024.0, 1366.0, 1366.0, false));
    assert_eq!(insets(&mut ipad, sample(1024.0, 1366.0, 1366.0, true)), KeyboardInsets::HIDDEN);
    // Desktop windows (no touch) resize freely.
    let mut desktop = KeyboardTracker::new(BrowserKeyboardTier::VisualViewport, false);
    assert_eq!(insets(&mut desktop, sample(1280.0, 900.0, 900.0, true)), KeyboardInsets::HIDDEN);
    assert_eq!(insets(&mut desktop, sample(1280.0, 400.0, 400.0, true)), KeyboardInsets::HIDDEN);
}

#[test]
fn switching_tiers_keeps_the_baseline() {
    let mut t = KeyboardTracker::new(BrowserKeyboardTier::VirtualKeyboard, true);
    t.read(vk_sample(412.0, 915.0, NvLayoutRect::default()));
    t.set_tier(BrowserKeyboardTier::VisualViewport);
    assert_eq!(t.tier(), BrowserKeyboardTier::VisualViewport);
    assert_eq!(insets(&mut t, sample(412.0, 600.0, 600.0, true)), KeyboardInsets::new(315.0, 0, RESIZED));
}

#[test]
fn non_finite_and_zero_geometry_keep_the_baseline_and_report_hidden() {
    let mut t = KeyboardTracker::new(BrowserKeyboardTier::VisualViewport, true);
    t.read(sample(393.0, 852.0, 852.0, false));
    for bad in [sample(f32::NAN, 500.0, 500.0, true), sample(393.0, 0.0, 0.0, true), sample(393.0, f32::INFINITY, 1.0, true)] {
        assert_eq!(insets(&mut t, bad), KeyboardInsets::HIDDEN);
    }
    let bad_pan = ViewportSample { visual_offset_top: f32::NAN, ..sample(393.0, 852.0, 852.0, true) };
    assert!(!t.read(bad_pan).undo_pan);
    assert!(insets(&mut t, sample(393.0, 516.0, 516.0, true)).os_adjusts_resize());
    // Pinch zoom with focus is neither overlay nor resize.
    let zoomed = ViewportSample { visual_scale: 2.0, ..sample(393.0, 852.0, 426.0, true) };
    assert_eq!(insets(&mut t, zoomed), KeyboardInsets::HIDDEN);
}
