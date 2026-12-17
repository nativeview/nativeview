//! Soft-keyboard source of the window environment: which browser signal reports the keyboard
//! ([`KeyboardTier`]), how the document is configured for it ([`KeyboardDocumentPolicy`]), and the
//! per-sample tracker turning viewport geometry into a [`KeyboardReading`].
//!
//! Adding a tier means: a [`KeyboardTier`] variant, its [`KeyboardTier::detect`] condition over
//! [`WebCaps`] and [`KeyboardMode`], the event sources it listens to
//! ([`KeyboardTier::event_sources`]), its document policy, and its branch in
//! [`KeyboardTracker::read`]. The window-environment guard installs listeners and delivers the
//! result for every tier the same way.

use nativeview_backend_web::{WebCap, WebCaps};
use nativeview_tables::document_head::InteractiveWidget;
use nativeview_tables::keyboard::{
    keyboard_insets_from_layout_resize, keyboard_insets_from_virtual_keyboard,
    keyboard_insets_from_visual_viewport, keyboard_pan_to_undo, KeyboardInsets, KeyboardMode,
    KeyboardRect,
};

/// Browser object a keyboard tier listens to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvEventSource {
    /// `window`.
    Window,
    /// `document` (focus moves between fields).
    Document,
    /// `window.visualViewport`.
    VisualViewport,
    /// `navigator.virtualKeyboard`.
    VirtualKeyboard,
}

/// How the running browser reports the soft keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardTier {
    /// Chromium's VirtualKeyboard API with `overlaysContent = true`: the keyboard overlays the page
    /// and `geometrychange` reports its exact rectangle.
    VirtualKeyboard,
    /// `window.visualViewport` geometry, covering three browser behaviours sample by sample:
    /// a layout viewport that shrinks above the keyboard (`interactive-widget=resizes-content`,
    /// Firefox, Safari 27.3+, Chromium in resize mode), a visual viewport that shrinks over an
    /// unchanged page (`resizes-visual`), and older iOS Safari, which ignores `interactive-widget`
    /// and pans the visual viewport; that pan is undone ([`KeyboardReading::undo_pan`]).
    VisualViewport,
}

/// Document settings a tier needs, applied when the tier is chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyboardDocumentPolicy {
    /// `navigator.virtualKeyboard.overlaysContent` (`None`: the API is missing).
    pub overlays_content: Option<bool>,
    /// The viewport meta's `interactive-widget` (`None`: leave the static meta alone; the
    /// VirtualKeyboard API overrides it).
    pub interactive_widget: Option<InteractiveWidget>,
}

impl KeyboardTier {
    /// Every tier.
    pub const ALL: [Self; 2] = [Self::VirtualKeyboard, Self::VisualViewport];

    /// The kebab-case name (`virtual-keyboard`, `visual-viewport`).
    pub const fn name(self) -> &'static str {
        match self {
            Self::VirtualKeyboard => "virtual-keyboard",
            Self::VisualViewport => "visual-viewport",
        }
    }

    /// The tier for a browser with `caps` and an app asking for `mode`: the VirtualKeyboard API
    /// unless the app wants the page resized, otherwise `visualViewport`.
    pub const fn detect(caps: WebCaps, mode: KeyboardMode) -> Self {
        if caps.has(WebCap::VirtualKeyboard) && !matches!(mode, KeyboardMode::Resize) {
            Self::VirtualKeyboard
        } else {
            Self::VisualViewport
        }
    }

    /// Events (target, name) after which the tier re-samples. `focusin` re-reveals a newly
    /// focused field while the keyboard stays open.
    pub const fn event_sources(self) -> &'static [(EnvEventSource, &'static str)] {
        match self {
            Self::VirtualKeyboard => &[
                (EnvEventSource::VirtualKeyboard, "geometrychange"),
                (EnvEventSource::VisualViewport, "resize"),
                (EnvEventSource::Window, "resize"),
                (EnvEventSource::Document, "focusin"),
            ],
            Self::VisualViewport => &[
                (EnvEventSource::VisualViewport, "resize"),
                (EnvEventSource::VisualViewport, "scroll"),
                (EnvEventSource::Window, "resize"),
                (EnvEventSource::Document, "focusin"),
            ],
        }
    }

    /// The document settings for this tier in a browser with `caps` under `mode`.
    pub const fn document_policy(self, caps: WebCaps, mode: KeyboardMode) -> KeyboardDocumentPolicy {
        let has_vk = caps.has(WebCap::VirtualKeyboard);
        match self {
            Self::VirtualKeyboard => {
                KeyboardDocumentPolicy { overlays_content: Some(true), interactive_widget: None }
            }
            Self::VisualViewport => KeyboardDocumentPolicy {
                overlays_content: if has_vk { Some(false) } else { None },
                interactive_widget: Some(match mode {
                    KeyboardMode::Overlay => InteractiveWidget::ResizesVisual,
                    KeyboardMode::Auto | KeyboardMode::Resize => InteractiveWidget::ResizesContent,
                }),
            },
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
    /// The document itself scrolls (the surface does not own the viewport).
    pub page_scrolls: bool,
    /// `navigator.virtualKeyboard.boundingRect` (zero without the API).
    pub keyboard_rect: KeyboardRect,
}

/// What one sample says about the keyboard.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyboardReading {
    /// Insets for the session.
    pub insets: KeyboardInsets,
    /// Scroll the window back to its origin: the browser panned the page for the keyboard
    /// (`insets` already describe the un-panned page).
    pub undo_pan: bool,
}

impl KeyboardReading {
    const fn insets(insets: KeyboardInsets) -> Self {
        Self { insets, undo_pan: false }
    }
}

/// Turns successive [`ViewportSample`]s into [`KeyboardReading`]s for one [`KeyboardTier`].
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

    /// The tier samples are read with.
    pub const fn tier(&self) -> KeyboardTier {
        self.tier
    }

    /// Switches to `tier` (the app changed its keyboard mode); the layout baseline is kept.
    pub fn set_tier(&mut self, tier: KeyboardTier) {
        self.tier = tier;
    }

    /// What `sample` shows.
    pub fn read(&mut self, sample: ViewportSample) -> KeyboardReading {
        let baseline = self.track_baseline(sample);
        match self.tier {
            KeyboardTier::VirtualKeyboard => KeyboardReading::insets(keyboard_insets_from_virtual_keyboard(
                sample.keyboard_rect,
                sample.layout_width,
                sample.layout_height,
                sample.visual_scale,
            )),
            KeyboardTier::VisualViewport => self.visual_viewport(sample, baseline),
        }
    }

    fn visual_viewport(&self, s: ViewportSample, baseline: Option<f32>) -> KeyboardReading {
        let undo_pan = keyboard_pan_to_undo(s.visual_offset_top, s.visual_scale, s.page_scrolls);
        let offset_top = if undo_pan { 0.0 } else { s.visual_offset_top };
        let overlay = keyboard_insets_from_visual_viewport(s.layout_height, s.visual_height, offset_top, s.visual_scale);
        let insets = if overlay.visible() || !self.touch || !s.editable_focus {
            overlay
        } else {
            baseline.map_or(KeyboardInsets::HIDDEN, |b| keyboard_insets_from_layout_resize(b, s.layout_height))
        };
        KeyboardReading { insets, undo_pan }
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
mod tests;
