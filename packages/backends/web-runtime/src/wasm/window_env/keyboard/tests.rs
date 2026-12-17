use nativeview_backend_web::{WebCap, WebCaps};
use nativeview_tables::document_head::InteractiveWidget;
use nativeview_tables::keyboard::{
    KeyboardInsetFlags, KeyboardInsets, KeyboardMode, KeyboardRect, VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX,
};

use super::*;

const VK: WebCaps = WebCaps::NONE.with(WebCap::VirtualKeyboard);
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
        keyboard_rect: KeyboardRect::default(),
    }
}

fn vk_sample(w: f32, h: f32, rect: KeyboardRect) -> ViewportSample {
    ViewportSample { keyboard_rect: rect, ..sample(w, h, h, true) }
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> KeyboardRect {
    KeyboardRect { x, y, width, height }
}

fn insets(t: &mut KeyboardTracker, s: ViewportSample) -> KeyboardInsets {
    t.read(s).insets
}

#[test]
fn tier_follows_the_virtual_keyboard_cap_unless_the_app_wants_resize() {
    assert_eq!(KeyboardTier::detect(VK, KeyboardMode::Auto), KeyboardTier::VirtualKeyboard);
    assert_eq!(KeyboardTier::detect(VK, KeyboardMode::Overlay), KeyboardTier::VirtualKeyboard);
    assert_eq!(KeyboardTier::detect(VK, KeyboardMode::Resize), KeyboardTier::VisualViewport);
    for mode in KeyboardMode::ALL {
        assert_eq!(KeyboardTier::detect(WebCaps::NONE, mode), KeyboardTier::VisualViewport);
        assert_eq!(KeyboardTier::detect(WebCaps::NONE.with(WebCap::Touch), mode), KeyboardTier::VisualViewport);
    }
}

#[test]
fn document_policy_overlays_with_the_api_and_picks_the_interactive_widget_otherwise() {
    let vk = KeyboardTier::VirtualKeyboard.document_policy(VK, KeyboardMode::Auto);
    assert_eq!(vk, KeyboardDocumentPolicy { overlays_content: Some(true), interactive_widget: None });
    // Chromium asked to resize: the API stays off so `resizes-content` applies.
    let chromium_resize = KeyboardTier::VisualViewport.document_policy(VK, KeyboardMode::Resize);
    assert_eq!(
        chromium_resize,
        KeyboardDocumentPolicy { overlays_content: Some(false), interactive_widget: Some(InteractiveWidget::ResizesContent) }
    );
    // Safari / Firefox: overlay keeps a measurable visual viewport (`resizes-visual`, never
    // `overlays-content`, which would hide the keyboard from every signal).
    let vv = |mode| KeyboardTier::VisualViewport.document_policy(WebCaps::NONE, mode);
    assert_eq!(vv(KeyboardMode::Overlay).interactive_widget, Some(InteractiveWidget::ResizesVisual));
    assert_eq!(vv(KeyboardMode::Auto).interactive_widget, Some(InteractiveWidget::ResizesContent));
    assert_eq!(vv(KeyboardMode::Resize).interactive_widget, Some(InteractiveWidget::ResizesContent));
    assert!(KeyboardMode::ALL.iter().all(|&m| vv(m).overlays_content.is_none()));
}

#[test]
fn every_tier_listens_for_focus_moves_and_its_own_signal() {
    for tier in [KeyboardTier::VirtualKeyboard, KeyboardTier::VisualViewport] {
        let sources = tier.event_sources();
        assert!(sources.contains(&(EnvEventSource::Document, "focusin")), "{tier:?}");
        assert!(sources.contains(&(EnvEventSource::Window, "resize")), "{tier:?}");
    }
    assert!(KeyboardTier::VirtualKeyboard.event_sources().contains(&(EnvEventSource::VirtualKeyboard, "geometrychange")));
    let vv = KeyboardTier::VisualViewport.event_sources();
    assert!(vv.contains(&(EnvEventSource::VisualViewport, "resize")));
    assert!(vv.contains(&(EnvEventSource::VisualViewport, "scroll")));
}

#[test]
fn virtual_keyboard_tier_reports_the_exact_overlay_and_ignores_viewport_shrinks() {
    let mut t = KeyboardTracker::new(KeyboardTier::VirtualKeyboard, true);
    assert_eq!(insets(&mut t, vk_sample(412.0, 915.0, KeyboardRect::default())), KeyboardInsets::HIDDEN);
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
    // Floating (undocked) and split (narrow) keyboards cover no bottom band.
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
    let mut t = KeyboardTracker::new(KeyboardTier::VisualViewport, true);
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
    let mut t = KeyboardTracker::new(KeyboardTier::VisualViewport, true);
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
    let mut t = KeyboardTracker::new(KeyboardTier::VisualViewport, true);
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
    let mut t = KeyboardTracker::new(KeyboardTier::VisualViewport, true);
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
fn hardware_keyboard_and_desktop_resizes_never_report_a_keyboard() {
    // iPad with a hardware keyboard: focus changes nothing in the viewport.
    let mut ipad = KeyboardTracker::new(KeyboardTier::VisualViewport, true);
    ipad.read(sample(1024.0, 1366.0, 1366.0, false));
    assert_eq!(insets(&mut ipad, sample(1024.0, 1366.0, 1366.0, true)), KeyboardInsets::HIDDEN);
    // Desktop windows (no touch) resize freely.
    let mut desktop = KeyboardTracker::new(KeyboardTier::VisualViewport, false);
    assert_eq!(insets(&mut desktop, sample(1280.0, 900.0, 900.0, true)), KeyboardInsets::HIDDEN);
    assert_eq!(insets(&mut desktop, sample(1280.0, 400.0, 400.0, true)), KeyboardInsets::HIDDEN);
}

#[test]
fn switching_tiers_keeps_the_baseline() {
    let mut t = KeyboardTracker::new(KeyboardTier::VirtualKeyboard, true);
    t.read(vk_sample(412.0, 915.0, KeyboardRect::default()));
    t.set_tier(KeyboardTier::VisualViewport);
    assert_eq!(t.tier(), KeyboardTier::VisualViewport);
    assert_eq!(insets(&mut t, sample(412.0, 600.0, 600.0, true)), KeyboardInsets::new(315.0, 0, RESIZED));
}

#[test]
fn non_finite_and_zero_geometry_keep_the_baseline_and_report_hidden() {
    let mut t = KeyboardTracker::new(KeyboardTier::VisualViewport, true);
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
