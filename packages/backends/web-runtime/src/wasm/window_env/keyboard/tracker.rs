//! The browser keyboard tracker: which signal a browser reports the keyboard through
//! ([`BrowserKeyboardTier`]), how the document is configured for it ([`KeyboardDocumentPolicy`]),
//! and the per-sample state turning viewport geometry ([`ViewportSample`]) into a
//! [`KeyboardReading`]. Pure: the web runtime reads the DOM into samples and applies the results.

use nativeview_abi::document_head::InteractiveWidget;
use nativeview_abi::keyboard::{KeyboardInsets, KeyboardMode};
use nativeview_abi::NvLayoutRect;

use super::browser::{
    keyboard_insets_from_layout_resize, keyboard_insets_from_virtual_keyboard,
    keyboard_insets_from_visual_viewport, keyboard_pan_to_undo,
};

/// How a browser reports the soft keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BrowserKeyboardTier {
    /// Chromium's VirtualKeyboard API with `overlaysContent = true`: the keyboard overlays the page
    /// and `geometrychange` reports its exact rectangle.
    VirtualKeyboard,
    /// `window.visualViewport` geometry, covering three browser behaviours sample by sample: a
    /// layout viewport that shrinks above the keyboard (`interactive-widget=resizes-content`:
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
    /// The viewport meta's `interactive-widget` (`None`: leave it; the VirtualKeyboard API
    /// overrides it).
    pub interactive_widget: Option<InteractiveWidget>,
    /// Set the viewport meta's `maximum-scale=1`: the browser zooms the page to focused fields
    /// with small text (iOS WebKit), which would hide the keyboard behind a zoomed viewport. iOS
    /// keeps pinch zoom with it.
    pub suppress_focus_zoom: bool,
}

impl BrowserKeyboardTier {
    /// Every tier.
    pub const ALL: [Self; 2] = [Self::VirtualKeyboard, Self::VisualViewport];

    /// The kebab-case name (`virtual-keyboard`, `visual-viewport`).
    pub const fn name(self) -> &'static str {
        match self {
            Self::VirtualKeyboard => "virtual-keyboard",
            Self::VisualViewport => "visual-viewport",
        }
    }

    /// The tier for a browser with (`virtual_keyboard_api`) or without the VirtualKeyboard API and
    /// an app asking for `mode`: the API unless the app wants the page resized.
    pub const fn detect(virtual_keyboard_api: bool, mode: KeyboardMode) -> Self {
        if virtual_keyboard_api && !matches!(mode, KeyboardMode::Resize) {
            Self::VirtualKeyboard
        } else {
            Self::VisualViewport
        }
    }

    /// The document settings for this tier under `mode`; `focus_zoom` says the browser zooms to
    /// focused small-text fields.
    pub const fn document_policy(
        self,
        virtual_keyboard_api: bool,
        focus_zoom: bool,
        mode: KeyboardMode,
    ) -> KeyboardDocumentPolicy {
        match self {
            Self::VirtualKeyboard => KeyboardDocumentPolicy {
                overlays_content: Some(true),
                interactive_widget: None,
                suppress_focus_zoom: focus_zoom,
            },
            Self::VisualViewport => KeyboardDocumentPolicy {
                overlays_content: if virtual_keyboard_api { Some(false) } else { None },
                interactive_widget: Some(match mode {
                    KeyboardMode::Overlay => InteractiveWidget::ResizesVisual,
                    KeyboardMode::Auto | KeyboardMode::Resize => InteractiveWidget::ResizesContent,
                }),
                suppress_focus_zoom: focus_zoom,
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
    /// The screen's longer side (`max(screen.width, screen.height)`); `0` when unknown. No layout
    /// viewport is taller, so taller samples are transient and never become the baseline.
    pub screen_extent: f32,
    /// `navigator.virtualKeyboard.boundingRect` (empty without the API).
    pub keyboard_rect: NvLayoutRect,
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

/// Turns successive [`ViewportSample`]s into [`KeyboardReading`]s for one [`BrowserKeyboardTier`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyboardTracker {
    tier: BrowserKeyboardTier,
    touch: bool,
    /// `(layout_width, tallest layout_height seen at that width)`.
    baseline: Option<(f32, f32)>,
}

impl KeyboardTracker {
    /// A tracker for `tier`; `touch` enables layout-resize detection (desktop windows resize freely).
    pub const fn new(tier: BrowserKeyboardTier, touch: bool) -> Self {
        Self { tier, touch, baseline: None }
    }

    /// The tier samples are read with.
    pub const fn tier(&self) -> BrowserKeyboardTier {
        self.tier
    }

    /// Switches to `tier` (the app changed its keyboard mode); the layout baseline is kept.
    pub fn set_tier(&mut self, tier: BrowserKeyboardTier) {
        self.tier = tier;
    }

    /// What `sample` shows.
    pub fn read(&mut self, sample: ViewportSample) -> KeyboardReading {
        let baseline = self.track_baseline(sample);
        match self.tier {
            BrowserKeyboardTier::VirtualKeyboard => KeyboardReading {
                insets: keyboard_insets_from_virtual_keyboard(
                    sample.keyboard_rect,
                    sample.layout_width,
                    sample.layout_height,
                    sample.visual_scale,
                ),
                undo_pan: false,
            },
            BrowserKeyboardTier::VisualViewport => self.visual_viewport(sample, baseline),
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
    /// (rotation, split view) restarts it. Unusable geometry, and heights past the screen (Chrome
    /// for Android 124 briefly reports `100dvh` as layout + keyboard height when
    /// `overlaysContent` turns off), leave it alone and yield `None`.
    fn track_baseline(&mut self, s: ViewportSample) -> Option<f32> {
        if !(s.layout_width.is_finite() && s.layout_height.is_finite() && s.layout_height > 0.0) {
            return None;
        }
        if s.screen_extent.is_finite() && s.screen_extent > 0.0 && s.layout_height > s.screen_extent + 1.0 {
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
