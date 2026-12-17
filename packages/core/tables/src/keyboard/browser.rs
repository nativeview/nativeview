//! Browser soft-keyboard geometry: how much of the layout viewport an on-screen keyboard covers,
//! read from whichever signal the browser offers (the VirtualKeyboard API's `boundingRect`,
//! `window.visualViewport`, or a layout viewport that shrinks above the keyboard), when to undo
//! iOS Safari's keyboard pan, and where a focused field has to end to stay above the keyboard.

use super::{KeyboardInsetFlags, KeyboardInsets};

/// Minimum vertical occlusion (CSS px) treated as a soft keyboard rather than browser chrome
/// (URL bar, toolbars), a hardware keyboard's suggestion strip, or rounding jitter.
pub const VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX: f32 = 80.0;

/// `visualViewport.scale` above which the page counts as pinch-zoomed: a zoomed visual viewport
/// is smaller than the layout viewport without any keyboard, so no tier reports one.
pub const PINCH_ZOOM_SCALE: f32 = 1.05;

/// How far (CSS px) a keyboard's bottom edge may sit above the layout viewport's bottom edge and
/// still count as docked. Floating keyboards end higher and cover no bottom band.
pub const KEYBOARD_DOCK_SLACK_PX: f32 = 40.0;

/// Minimum keyboard width as a share of the layout width for a docked keyboard. Split and
/// floating (iPad, foldables) keyboards are narrower and cover no full-width bottom band.
pub const KEYBOARD_DOCK_MIN_WIDTH_RATIO: f32 = 0.9;

/// Gap (CSS px) kept between a revealed focused field and the keyboard's top edge.
pub const KEYBOARD_REVEAL_MARGIN_PX: f32 = 8.0;

#[inline]
fn zoomed(visual_scale: f32) -> bool {
    visual_scale.is_finite() && visual_scale > PINCH_ZOOM_SCALE
}

#[inline]
fn overlay(occluded: f32) -> KeyboardInsets {
    if occluded >= VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX {
        KeyboardInsets::new(occluded, 0, KeyboardInsetFlags::VISIBLE)
    } else {
        KeyboardInsets::HIDDEN
    }
}

/// Derives [`KeyboardInsets`] for a keyboard that overlays the page and shrinks the visual
/// viewport: the part of the layout viewport (`layout_height`, sized like `100dvh`) below the
/// visual viewport (`visualViewport.height` + `offsetTop`).
///
/// With a panned visual viewport (`offsetTop > 0`) only the part of the layout viewport the
/// keyboard still covers counts; [`keyboard_pan_to_undo`] decides when to scroll the pan away.
/// Pinch-zoomed viewports ([`PINCH_ZOOM_SCALE`]) and shrinks below
/// [`VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX`] report hidden.
#[inline]
pub fn keyboard_insets_from_visual_viewport(
    layout_height: f32,
    visual_height: f32,
    visual_offset_top: f32,
    visual_scale: f32,
) -> KeyboardInsets {
    if !layout_height.is_finite()
        || !visual_height.is_finite()
        || layout_height <= 0.0
        || visual_height <= 0.0
        || zoomed(visual_scale)
    {
        return KeyboardInsets::HIDDEN;
    }
    let offset = if visual_offset_top.is_finite() { visual_offset_top.max(0.0) } else { 0.0 };
    overlay((layout_height - (visual_height + offset)).max(0.0))
}

/// Derives [`KeyboardInsets`] for a browser that resizes the layout viewport when the soft keyboard
/// opens (`interactive-widget=resizes-content`): the keyboard covers `baseline_height -
/// layout_height`, where `baseline_height` is the tallest layout height seen at the current width.
///
/// The surface already sits above the keyboard, so a visible result carries
/// [`KeyboardInsetFlags::OS_ADJUSTS_RESIZE`]. Shrinks below
/// [`VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX`] (browser toolbars) report hidden.
#[inline]
pub fn keyboard_insets_from_layout_resize(baseline_height: f32, layout_height: f32) -> KeyboardInsets {
    if !baseline_height.is_finite() || !layout_height.is_finite() || layout_height <= 0.0 {
        return KeyboardInsets::HIDDEN;
    }
    let shrink = baseline_height - layout_height;
    if shrink >= VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX {
        KeyboardInsets::new(
            shrink,
            0,
            KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::OS_ADJUSTS_RESIZE,
        )
    } else {
        KeyboardInsets::HIDDEN
    }
}

/// `navigator.virtualKeyboard.boundingRect` (CSS px, layout-viewport coordinates).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct KeyboardRect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width (`0` while hidden).
    pub width: f32,
    /// Height (`0` while hidden).
    pub height: f32,
}

impl KeyboardRect {
    fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.width.is_finite() && self.height.is_finite()
    }
}

/// Derives [`KeyboardInsets`] from the VirtualKeyboard API with `overlaysContent = true`: the
/// browser leaves both viewports alone and reports the keyboard's exact rectangle, so the
/// occlusion is the layout viewport below the keyboard's top edge.
///
/// Only a docked keyboard occludes: one whose bottom edge reaches the layout bottom (within
/// [`KEYBOARD_DOCK_SLACK_PX`]) and that spans the width ([`KEYBOARD_DOCK_MIN_WIDTH_RATIO`]).
/// Split and floating keyboards, hardware keyboards (an empty rect or a suggestion strip below
/// [`VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX`]) and pinch-zoomed pages report hidden.
#[inline]
pub fn keyboard_insets_from_virtual_keyboard(
    rect: KeyboardRect,
    layout_width: f32,
    layout_height: f32,
    visual_scale: f32,
) -> KeyboardInsets {
    if !rect.is_finite()
        || !layout_width.is_finite()
        || !layout_height.is_finite()
        || layout_width <= 0.0
        || layout_height <= 0.0
        || rect.width <= 0.0
        || rect.height <= 0.0
        || zoomed(visual_scale)
    {
        return KeyboardInsets::HIDDEN;
    }
    let docked = rect.y + rect.height >= layout_height - KEYBOARD_DOCK_SLACK_PX;
    let full_width = rect.width >= layout_width * KEYBOARD_DOCK_MIN_WIDTH_RATIO;
    if !(docked && full_width) {
        return KeyboardInsets::HIDDEN;
    }
    overlay((layout_height - rect.y.max(0.0)).clamp(0.0, layout_height))
}

/// Whether to scroll the window back to its origin because iOS Safari panned the page for the
/// keyboard: Safari versions that ignore `interactive-widget` neither resize the layout viewport
/// nor overlay in place; they pan the visual viewport (`offsetTop > 0`) until the focused field
/// shows, moving the whole surface up and its top off screen. A surface that owns the viewport
/// (the document itself does not scroll, `page_scrolls == false`) lifts its content with
/// [`KeyboardInsets`] instead, so the pan is undone. Pinch-zoom pans are left alone.
#[inline]
pub fn keyboard_pan_to_undo(visual_offset_top: f32, visual_scale: f32, page_scrolls: bool) -> bool {
    !page_scrolls && visual_offset_top.is_finite() && visual_offset_top >= 1.0 && !zoomed(visual_scale)
}

/// The layout-viewport y (CSS px) a focused field's bottom edge has to stay above while
/// `keyboard` shows: the keyboard's top edge minus [`KEYBOARD_REVEAL_MARGIN_PX`] for an overlaying
/// keyboard, the layout bottom when the browser already resized the page above it, and `None`
/// while no keyboard shows (nothing to reveal).
#[inline]
pub fn keyboard_reveal_limit(layout_height: f32, keyboard: KeyboardInsets) -> Option<f32> {
    if !keyboard.visible() || !layout_height.is_finite() || layout_height <= 0.0 {
        return None;
    }
    if keyboard.os_adjusts_resize() {
        return Some(layout_height);
    }
    Some((layout_height - keyboard.height - KEYBOARD_REVEAL_MARGIN_PX).max(0.0))
}
