//! Soft-keyboard source of the window environment: which browser signal reports the keyboard
//! ([`KeyboardTier`]) and the per-sample tracker turning viewport geometry into [`KeyboardInsets`].
//!
//! Adding a tier means: a [`KeyboardTier`] variant, its [`KeyboardTier::detect`] condition over
//! [`WebCaps`], the event sources it listens to ([`KeyboardTier::event_sources`]), and its branch in
//! [`KeyboardTracker::insets`]. The window-environment guard installs listeners and delivers the
//! result for every tier the same way.

use nativeview_backend_web::WebCaps;
use nativeview_tables::keyboard::{
    keyboard_insets_from_layout_resize, keyboard_insets_from_visual_viewport, KeyboardInsets,
};

/// Browser object a keyboard tier listens to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvEventSource {
    /// `window`.
    Window,
    /// `window.visualViewport`.
    VisualViewport,
}

/// How the running browser reports the soft keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardTier {
    /// `window.visualViewport` geometry: an overlaying keyboard shrinks the visual viewport; a
    /// layout-resizing keyboard (`interactive-widget=resizes-content`) shrinks `innerHeight` on a
    /// touch device while an editable element has focus.
    VisualViewport,
}

impl KeyboardTier {
    /// The tier for a browser with `caps` (`visualViewport` is the only tier so far).
    pub const fn detect(_caps: WebCaps) -> Self {
        Self::VisualViewport
    }

    /// Events (target, name) after which the tier re-samples.
    pub const fn event_sources(self) -> &'static [(EnvEventSource, &'static str)] {
        match self {
            Self::VisualViewport => &[
                (EnvEventSource::VisualViewport, "resize"),
                (EnvEventSource::VisualViewport, "scroll"),
                (EnvEventSource::Window, "resize"),
            ],
        }
    }
}

/// Viewport geometry read for one keyboard sample (CSS px).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ViewportSample {
    /// `window.innerWidth`.
    pub layout_width: f32,
    /// Layout viewport height surfaces are sized by (`100dvh`; `innerHeight` when unavailable).
    pub layout_height: f32,
    /// `visualViewport.height`.
    pub visual_height: f32,
    /// `visualViewport.offsetTop`.
    pub visual_offset_top: f32,
    /// `visualViewport.scale`.
    pub visual_scale: f32,
    /// The focused element accepts text input (`<input>`, `<textarea>`, `contenteditable`).
    pub editable_focus: bool,
}

/// Turns successive [`ViewportSample`]s into [`KeyboardInsets`] for one [`KeyboardTier`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyboardTracker {
    tier: KeyboardTier,
    touch: bool,
    /// `(layout_width, tallest layout_height seen at that width)`.
    baseline: Option<(f32, f32)>,
}

impl KeyboardTracker {
    /// A tracker for `tier`; `touch` enables layout-resize detection (desktop windows resize freely).
    pub const fn new(tier: KeyboardTier, touch: bool) -> Self {
        Self { tier, touch, baseline: None }
    }

    /// The keyboard insets `sample` shows.
    pub fn insets(&mut self, sample: ViewportSample) -> KeyboardInsets {
        match self.tier {
            KeyboardTier::VisualViewport => self.visual_viewport_insets(sample),
        }
    }

    fn visual_viewport_insets(&mut self, s: ViewportSample) -> KeyboardInsets {
        let overlay = keyboard_insets_from_visual_viewport(
            s.layout_height,
            s.visual_height,
            s.visual_offset_top,
            s.visual_scale,
        );
        let baseline = self.track_baseline(s);
        if overlay.visible() || !self.touch || !s.editable_focus {
            return overlay;
        }
        baseline.map_or(KeyboardInsets::HIDDEN, |b| keyboard_insets_from_layout_resize(b, s.layout_height))
    }

    /// Updates and returns the tallest layout height at the current width; a width change
    /// (rotation, split view) restarts it. Unusable geometry leaves it alone and yields `None`.
    fn track_baseline(&mut self, s: ViewportSample) -> Option<f32> {
        if !(s.layout_width.is_finite() && s.layout_height.is_finite() && s.layout_height > 0.0) {
            return None;
        }
        let next = match self.baseline {
            Some((w, h)) if w == s.layout_width => h.max(s.layout_height),
            _ => s.layout_height,
        };
        self.baseline = Some((s.layout_width, next));
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use nativeview_backend_web::WebCap;
    use nativeview_tables::keyboard::KeyboardInsetFlags;

    use super::*;

    fn sample(w: f32, h: f32, vh: f32, focus: bool) -> ViewportSample {
        ViewportSample {
            layout_width: w,
            layout_height: h,
            visual_height: vh,
            visual_offset_top: 0.0,
            visual_scale: 1.0,
            editable_focus: focus,
        }
    }

    #[test]
    fn visual_viewport_tier_is_detected_and_listens_to_viewport_and_window() {
        for caps in [WebCaps::NONE, WebCaps::NONE.with(WebCap::VirtualKeyboard)] {
            assert_eq!(KeyboardTier::detect(caps), KeyboardTier::VisualViewport);
        }
        let sources = KeyboardTier::VisualViewport.event_sources();
        assert!(sources.contains(&(EnvEventSource::VisualViewport, "resize")));
        assert!(sources.contains(&(EnvEventSource::VisualViewport, "scroll")));
        assert!(sources.contains(&(EnvEventSource::Window, "resize")));
    }

    #[test]
    fn overlay_keyboard_reports_visual_viewport_occlusion() {
        let mut t = KeyboardTracker::new(KeyboardTier::VisualViewport, true);
        assert_eq!(t.insets(sample(393.0, 852.0, 852.0, false)), KeyboardInsets::HIDDEN);
        // iOS Safari overlay: layout stays 852, visual shrinks to 516.
        let kb = t.insets(sample(393.0, 852.0, 516.0, true));
        assert_eq!(kb, KeyboardInsets::new(336.0, 0, KeyboardInsetFlags::VISIBLE));
        // Overlay is reported even without a focused editable (e.g. focus moved into an iframe).
        assert!(t.insets(sample(393.0, 852.0, 516.0, false)).visible());
        assert_eq!(t.insets(sample(393.0, 852.0, 852.0, false)), KeyboardInsets::HIDDEN);
    }

    #[test]
    fn layout_resize_keyboard_needs_touch_focus_and_a_same_width_baseline() {
        let mut t = KeyboardTracker::new(KeyboardTier::VisualViewport, true);
        // No baseline yet: the first sample becomes it, nothing is reported.
        assert_eq!(t.insets(sample(393.0, 516.0, 516.0, true)), KeyboardInsets::HIDDEN);
        // Taller sample raises the baseline; the keyboard then shows as a resize.
        assert_eq!(t.insets(sample(393.0, 852.0, 852.0, false)), KeyboardInsets::HIDDEN);
        let kb = t.insets(sample(393.0, 516.0, 516.0, true));
        assert_eq!(
            kb,
            KeyboardInsets::new(336.0, 0, KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::OS_ADJUSTS_RESIZE)
        );
        // Same shrink without an editable focus is a toolbar or split screen, not a keyboard.
        assert_eq!(t.insets(sample(393.0, 516.0, 516.0, false)), KeyboardInsets::HIDDEN);
        // A toolbar-sized shrink with focus stays hidden.
        assert_eq!(t.insets(sample(393.0, 800.0, 800.0, true)), KeyboardInsets::HIDDEN);
        // Rotation restarts the baseline at the new width: the landscape keyboard measures from
        // the landscape height, not the portrait one.
        assert_eq!(t.insets(sample(852.0, 393.0, 393.0, false)), KeyboardInsets::HIDDEN);
        let landscape = t.insets(sample(852.0, 200.0, 200.0, true));
        assert!(landscape.os_adjusts_resize());
        assert_eq!(landscape.height, 193.0);
        // Back in portrait the old baseline is gone too.
        assert_eq!(t.insets(sample(393.0, 516.0, 516.0, true)), KeyboardInsets::HIDDEN);
    }

    #[test]
    fn desktop_window_resizes_never_report_a_keyboard() {
        let mut t = KeyboardTracker::new(KeyboardTier::VisualViewport, false);
        assert_eq!(t.insets(sample(1280.0, 900.0, 900.0, true)), KeyboardInsets::HIDDEN);
        assert_eq!(t.insets(sample(1280.0, 400.0, 400.0, true)), KeyboardInsets::HIDDEN);
    }

    #[test]
    fn non_finite_and_zero_geometry_keep_the_baseline_and_report_hidden() {
        let mut t = KeyboardTracker::new(KeyboardTier::VisualViewport, true);
        t.insets(sample(393.0, 852.0, 852.0, false));
        for bad in [sample(f32::NAN, 500.0, 500.0, true), sample(393.0, 0.0, 0.0, true), sample(393.0, f32::INFINITY, 1.0, true)] {
            assert_eq!(t.insets(bad), KeyboardInsets::HIDDEN);
        }
        assert!(t.insets(sample(393.0, 516.0, 516.0, true)).os_adjusts_resize());
        // Pinch zoom with focus is neither overlay nor resize.
        let zoomed = ViewportSample { visual_scale: 2.0, ..sample(393.0, 852.0, 426.0, true) };
        assert_eq!(t.insets(zoomed), KeyboardInsets::HIDDEN);
    }
}
