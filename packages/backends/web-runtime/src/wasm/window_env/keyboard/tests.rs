use nativeview_abi::document_head::InteractiveWidget;
use nativeview_abi::keyboard::{
    effective_bottom_inset, KeyboardInsetFlags, KeyboardInsets, KeyboardMode,
};
use nativeview_abi::NvLayoutRect;
use nativeview_backend_web::{WebCap, WebCaps};

use super::*;

const VK: WebCaps = WebCaps::NONE.with(WebCap::VirtualKeyboard);
const IOS: WebCaps = WebCaps::NONE.with(WebCap::Touch).with(WebCap::TouchCallout);

#[test]
fn caps_pick_the_tier_and_its_document_settings() {
    assert_eq!(keyboard_tier(VK, KeyboardMode::Auto), BrowserKeyboardTier::VirtualKeyboard);
    assert_eq!(keyboard_tier(VK, KeyboardMode::Resize), BrowserKeyboardTier::VisualViewport);
    assert_eq!(keyboard_tier(IOS, KeyboardMode::Auto), BrowserKeyboardTier::VisualViewport);
    let chromium = document_policy(VK, keyboard_tier(VK, KeyboardMode::Auto), KeyboardMode::Auto);
    assert_eq!(chromium.overlays_content, Some(true));
    assert!(!chromium.suppress_focus_zoom);
    let ios = document_policy(IOS, keyboard_tier(IOS, KeyboardMode::Overlay), KeyboardMode::Overlay);
    assert_eq!(ios.overlays_content, None);
    assert_eq!(ios.interactive_widget, Some(InteractiveWidget::ResizesVisual));
    assert!(ios.suppress_focus_zoom);
}

#[test]
fn every_tier_listens_for_focus_moves_and_its_own_signal() {
    for tier in BrowserKeyboardTier::ALL {
        let sources = event_sources(tier);
        assert!(sources.contains(&(EnvEventSource::Document, "focusin")), "{tier:?}");
        assert!(sources.contains(&(EnvEventSource::Window, "resize")), "{tier:?}");
    }
    assert!(event_sources(BrowserKeyboardTier::VirtualKeyboard).contains(&(EnvEventSource::VirtualKeyboard, "geometrychange")));
    let vv = event_sources(BrowserKeyboardTier::VisualViewport);
    assert!(vv.contains(&(EnvEventSource::VisualViewport, "resize")));
    assert!(vv.contains(&(EnvEventSource::VisualViewport, "scroll")));
}

#[test]
fn visual_viewport_derivation_handles_keyboard_chrome_and_pinch_zoom() {
    let kb = keyboard_insets_from_visual_viewport(844.0, 508.0, 0.0, 1.0);
    assert!(kb.visible());
    assert!(!kb.os_adjusts_resize());
    assert_eq!(kb.height, 336.0);

    let kb_scrolled = keyboard_insets_from_visual_viewport(844.0, 508.0, 20.0, 1.0);
    assert!(kb_scrolled.visible());
    assert_eq!(kb_scrolled.height, 316.0);

    assert_eq!(
        keyboard_insets_from_visual_viewport(844.0, 790.0, 0.0, 1.0),
        KeyboardInsets::HIDDEN
    );
    assert_eq!(
        keyboard_insets_from_visual_viewport(844.0, 422.0, 0.0, 2.0),
        KeyboardInsets::HIDDEN
    );
}

#[test]
fn layout_resize_derivation_reports_os_adjusted_keyboard() {
    let kb = keyboard_insets_from_layout_resize(852.0, 516.0);
    assert!(kb.visible() && kb.os_adjusts_resize());
    assert_eq!(kb.height, 336.0);
    assert_eq!(effective_bottom_inset(34.0, kb), 0.0);

    assert!(keyboard_insets_from_layout_resize(852.0, 852.0 - VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX).visible());
    assert_eq!(keyboard_insets_from_layout_resize(852.0, 796.0), KeyboardInsets::HIDDEN);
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
    let kb = keyboard_insets_from_virtual_keyboard(rect(0.0, 600.0, 412.0, 315.0), 412.0, 915.0, 1.0);
    assert_eq!(kb, KeyboardInsets::new(315.0, 0, KeyboardInsetFlags::VISIBLE));
    assert!(!kb.os_adjusts_resize());
    let measured = keyboard_insets_from_virtual_keyboard(rect(0.0, 52.0, 411.0, 312.0), 411.43, 783.24, 1.0);
    assert_eq!(measured, KeyboardInsets::new(312.0, 0, KeyboardInsetFlags::VISIBLE));
    for closed in [rect(0.0, 0.0, 0.0, 0.0), rect(0.0, 915.0, 412.0, 0.0), rect(0.0, 867.0, 412.0, 48.0)] {
        assert_eq!(keyboard_insets_from_virtual_keyboard(closed, 412.0, 915.0, 1.0), KeyboardInsets::HIDDEN, "{closed:?}");
    }
    let edge = keyboard_insets_from_virtual_keyboard(rect(0.0, 835.0, 412.0, 80.0), 412.0, 915.0, 1.0);
    assert_eq!(edge.height, VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX);
}

#[test]
fn virtual_keyboard_split_floating_zoom_and_garbage_report_hidden() {
    assert_eq!(keyboard_insets_from_virtual_keyboard(rect(0.0, 700.0, 400.0, 324.0), 1024.0, 1024.0, 1.0), KeyboardInsets::HIDDEN);
    assert_eq!(keyboard_insets_from_virtual_keyboard(rect(60.0, 500.0, 300.0, 250.0), 412.0, 915.0, 1.0), KeyboardInsets::HIDDEN);
    assert_eq!(keyboard_insets_from_virtual_keyboard(rect(0.0, 600.0, 412.0, 315.0), 412.0, 915.0, 1.5), KeyboardInsets::HIDDEN);
    let at_ratio = 412.0 * KEYBOARD_DOCK_MIN_WIDTH_RATIO;
    assert!(keyboard_insets_from_virtual_keyboard(rect(0.0, 600.0, at_ratio, 315.0), 412.0, 915.0, 1.0).visible());
    assert!(!keyboard_insets_from_virtual_keyboard(rect(0.0, 600.0, at_ratio - 1.0, 315.0), 412.0, 915.0, 1.0).visible());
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
    assert!(keyboard_pan_to_undo(330.0, 1.0, false));
    assert_eq!(keyboard_insets_from_visual_viewport(714.0, 384.0, 330.0, 1.0), KeyboardInsets::HIDDEN);
    assert_eq!(keyboard_insets_from_visual_viewport(714.0, 384.0, 0.0, 1.0).height, 330.0);
    assert_eq!(keyboard_insets_from_visual_viewport(714.0, 384.0, 120.0, 1.0).height, 210.0);
    assert!(!keyboard_pan_to_undo(0.5, 1.0, false));
    assert!(!keyboard_pan_to_undo(330.0, 2.0, false));
    assert!(!keyboard_pan_to_undo(330.0, 1.0, true));
    assert!(!keyboard_pan_to_undo(f32::NAN, 1.0, false));
    assert!(!keyboard_pan_to_undo(-30.0, 1.0, false));
    assert!(keyboard_pan_to_undo(330.0, PINCH_ZOOM_SCALE, false));
}

#[test]
fn reveal_limit_sits_above_an_overlay_and_at_the_bottom_of_a_resized_page() {
    let overlay = KeyboardInsets::new(330.0, 0, KeyboardInsetFlags::VISIBLE);
    assert_eq!(keyboard_reveal_limit(714.0, overlay), Some(714.0 - 330.0 - KEYBOARD_REVEAL_MARGIN_PX));
    let resized = KeyboardInsets::new(330.0, 0, KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::OS_ADJUSTS_RESIZE);
    assert_eq!(keyboard_reveal_limit(384.0, resized), Some(384.0 - KEYBOARD_REVEAL_MARGIN_PX));
    assert_eq!(keyboard_reveal_limit(714.0, KeyboardInsets::HIDDEN), None);
    assert_eq!(keyboard_reveal_limit(200.0, overlay), Some(0.0));
    for bad in [f32::NAN, 0.0, -5.0] {
        assert_eq!(keyboard_reveal_limit(bad, overlay), None);
    }
}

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
    let chromium_resize = BrowserKeyboardTier::VisualViewport.document_policy(true, false, KeyboardMode::Resize);
    assert_eq!(
        chromium_resize,
        KeyboardDocumentPolicy {
            overlays_content: Some(false),
            interactive_widget: Some(InteractiveWidget::ResizesContent),
            suppress_focus_zoom: false,
        }
    );
    let vv = |mode| BrowserKeyboardTier::VisualViewport.document_policy(false, false, mode);
    assert_eq!(vv(KeyboardMode::Overlay).interactive_widget, Some(InteractiveWidget::ResizesVisual));
    assert_eq!(vv(KeyboardMode::Auto).interactive_widget, Some(InteractiveWidget::ResizesContent));
    assert_eq!(vv(KeyboardMode::Resize).interactive_widget, Some(InteractiveWidget::ResizesContent));
    assert!(KeyboardMode::ALL.iter().all(|&m| vv(m).overlays_content.is_none()));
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
    let shrunk = ViewportSample { visual_height: 600.0, ..vk_sample(412.0, 915.0, rect(0.0, 600.0, 412.0, 315.0)) };
    assert_eq!(insets(&mut t, shrunk).height, 315.0);
    assert_eq!(insets(&mut t, vk_sample(412.0, 915.0, rect(0.0, 0.0, 0.0, 0.0))), KeyboardInsets::HIDDEN);
    let land = insets(&mut t, vk_sample(915.0, 412.0, rect(0.0, 212.0, 915.0, 200.0)));
    assert_eq!(land, KeyboardInsets::new(200.0, 0, KeyboardInsetFlags::VISIBLE));
    assert_eq!(insets(&mut t, vk_sample(412.0, 915.0, rect(40.0, 400.0, 330.0, 250.0))), KeyboardInsets::HIDDEN);
    assert_eq!(insets(&mut t, vk_sample(1024.0, 1366.0, rect(0.0, 1000.0, 420.0, 366.0))), KeyboardInsets::HIDDEN);
    assert_eq!(insets(&mut t, vk_sample(412.0, 915.0, rect(0.0, 867.0, 412.0, 48.0))), KeyboardInsets::HIDDEN);
    let zoomed = ViewportSample { visual_scale: 2.0, ..vk_sample(412.0, 915.0, rect(0.0, 600.0, 412.0, 315.0)) };
    assert_eq!(insets(&mut t, zoomed), KeyboardInsets::HIDDEN);
}

#[test]
fn overlay_keyboard_reports_visual_viewport_occlusion() {
    let mut t = KeyboardTracker::new(BrowserKeyboardTier::VisualViewport, true);
    assert_eq!(insets(&mut t, sample(393.0, 852.0, 852.0, false)), KeyboardInsets::HIDDEN);
    assert_eq!(insets(&mut t, sample(393.0, 852.0, 516.0, true)), KeyboardInsets::new(336.0, 0, KeyboardInsetFlags::VISIBLE));
    assert!(insets(&mut t, sample(393.0, 852.0, 516.0, false)).visible());
    assert_eq!(insets(&mut t, sample(393.0, 852.0, 852.0, false)), KeyboardInsets::HIDDEN);
    let below = 852.0 - (VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX - 1.0);
    assert_eq!(insets(&mut t, sample(393.0, 852.0, below, true)), KeyboardInsets::HIDDEN);
    let at = 852.0 - VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX;
    assert!(insets(&mut t, sample(393.0, 852.0, at, true)).visible());
}

#[test]
fn safari_keyboard_pan_is_undone_and_reported_as_an_overlay() {
    let mut t = KeyboardTracker::new(BrowserKeyboardTier::VisualViewport, true);
    t.read(sample(402.0, 714.0, 714.0, false));
    let panned = ViewportSample { visual_offset_top: 330.0, ..sample(402.0, 714.0, 384.0, true) };
    assert_eq!(t.read(panned), KeyboardReading { insets: KeyboardInsets::new(330.0, 0, KeyboardInsetFlags::VISIBLE), undo_pan: true });
    assert_eq!(
        t.read(sample(402.0, 714.0, 384.0, true)),
        KeyboardReading { insets: KeyboardInsets::new(330.0, 0, KeyboardInsetFlags::VISIBLE), undo_pan: false }
    );
    let embedded = ViewportSample { page_scrolls: true, visual_offset_top: 120.0, ..sample(402.0, 714.0, 384.0, true) };
    assert_eq!(t.read(embedded), KeyboardReading { insets: KeyboardInsets::new(210.0, 0, KeyboardInsetFlags::VISIBLE), undo_pan: false });
    let pinch = ViewportSample { visual_scale: 2.0, visual_offset_top: 200.0, ..sample(402.0, 714.0, 357.0, false) };
    assert_eq!(t.read(pinch), KeyboardReading { insets: KeyboardInsets::HIDDEN, undo_pan: false });
    let ghost = ViewportSample { visual_offset_top: 330.0, ..sample(402.0, 714.0, 714.0, false) };
    assert_eq!(t.read(ghost), KeyboardReading { insets: KeyboardInsets::HIDDEN, undo_pan: true });
}

#[test]
fn layout_resize_keyboard_needs_touch_focus_and_a_same_width_baseline() {
    let mut t = KeyboardTracker::new(BrowserKeyboardTier::VisualViewport, true);
    assert_eq!(insets(&mut t, sample(393.0, 516.0, 516.0, true)), KeyboardInsets::HIDDEN);
    assert_eq!(insets(&mut t, sample(393.0, 852.0, 852.0, false)), KeyboardInsets::HIDDEN);
    assert_eq!(insets(&mut t, sample(393.0, 516.0, 516.0, true)), KeyboardInsets::new(336.0, 0, RESIZED));
    assert_eq!(insets(&mut t, sample(393.0, 516.0, 516.0, false)), KeyboardInsets::HIDDEN);
    assert_eq!(insets(&mut t, sample(852.0, 393.0, 393.0, false)), KeyboardInsets::HIDDEN);
    let landscape = insets(&mut t, sample(852.0, 200.0, 200.0, true));
    assert_eq!(landscape, KeyboardInsets::new(193.0, 0, RESIZED));
    assert_eq!(insets(&mut t, sample(393.0, 516.0, 516.0, true)), KeyboardInsets::HIDDEN);
}

#[test]
fn url_bar_collapse_in_resize_mode_is_not_a_keyboard() {
    let mut t = KeyboardTracker::new(BrowserKeyboardTier::VisualViewport, true);
    t.read(sample(393.0, 796.0, 796.0, false));
    t.read(sample(393.0, 852.0, 852.0, false));
    assert_eq!(insets(&mut t, sample(393.0, 796.0, 796.0, true)), KeyboardInsets::HIDDEN);
    assert_eq!(insets(&mut t, sample(393.0, 500.0, 500.0, false)), KeyboardInsets::HIDDEN);
    let kb = insets(&mut t, sample(393.0, 460.0, 460.0, true));
    assert_eq!(kb, KeyboardInsets::new(392.0, 0, RESIZED));
}

#[test]
fn layout_heights_past_the_screen_never_become_the_baseline() {
    let s = |h: f32, focus: bool| ViewportSample { screen_extent: 915.0, ..sample(412.0, h, h, focus) };
    let mut t = KeyboardTracker::new(BrowserKeyboardTier::VisualViewport, true);
    t.read(s(783.0, false));
    assert_eq!(t.read(s(1095.0, false)).insets, KeyboardInsets::HIDDEN);
    assert_eq!(insets(&mut t, s(423.0, true)), KeyboardInsets::new(360.0, 0, RESIZED));
    t.read(s(915.0, false));
    assert_eq!(insets(&mut t, s(423.0, true)).height, 492.0);
    let mut unknown = KeyboardTracker::new(BrowserKeyboardTier::VisualViewport, true);
    unknown.read(sample(412.0, 1095.0, 1095.0, false));
    assert_eq!(insets(&mut unknown, sample(412.0, 423.0, 423.0, true)).height, 672.0);
}

#[test]
fn hardware_keyboard_and_desktop_resizes_never_report_a_keyboard() {
    let mut ipad = KeyboardTracker::new(BrowserKeyboardTier::VisualViewport, true);
    ipad.read(sample(1024.0, 1366.0, 1366.0, false));
    assert_eq!(insets(&mut ipad, sample(1024.0, 1366.0, 1366.0, true)), KeyboardInsets::HIDDEN);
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
    let zoomed = ViewportSample { visual_scale: 2.0, ..sample(393.0, 852.0, 426.0, true) };
    assert_eq!(insets(&mut t, zoomed), KeyboardInsets::HIDDEN);
}
