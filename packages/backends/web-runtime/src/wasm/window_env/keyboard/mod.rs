//! Soft-keyboard source of the window environment: binds the pure browser keyboard tracker
//! ([`tracker`]) and browser geometry derivation ([`browser`]) to this browser's [`WebCaps`] and
//! DOM events.
//!
//! Adding a tier means: a [`BrowserKeyboardTier`] variant with its detection, document policy and
//! [`KeyboardTracker`] branch in [`tracker`], and its event sources here ([`event_sources`]). The
//! window-environment guard installs listeners and delivers the result for every tier the same way.

pub mod browser;
#[cfg(test)]
mod tests;
pub mod tracker;

pub use browser::{
    keyboard_insets_from_layout_resize, keyboard_insets_from_virtual_keyboard,
    keyboard_insets_from_visual_viewport, keyboard_pan_to_undo, keyboard_reveal_limit,
    KEYBOARD_DOCK_MIN_WIDTH_RATIO, KEYBOARD_REVEAL_MARGIN_PX, PINCH_ZOOM_SCALE,
    VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX,
};
pub use tracker::{
    BrowserKeyboardTier, KeyboardDocumentPolicy, KeyboardReading, KeyboardTracker, ViewportSample,
};

use nativeview_abi::keyboard::KeyboardMode;
use nativeview_backend_web::{WebCap, WebCaps};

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

/// The keyboard tier for a browser with `caps` and an app asking for `mode`.
pub const fn keyboard_tier(caps: WebCaps, mode: KeyboardMode) -> BrowserKeyboardTier {
    BrowserKeyboardTier::detect(caps.has(WebCap::VirtualKeyboard), mode)
}

/// The document settings `tier` needs in a browser with `caps` under `mode`.
pub const fn document_policy(caps: WebCaps, tier: BrowserKeyboardTier, mode: KeyboardMode) -> KeyboardDocumentPolicy {
    tier.document_policy(caps.has(WebCap::VirtualKeyboard), caps.has(WebCap::TouchCallout), mode)
}

/// Events (target, name) after which `tier` re-samples. `focusin` re-reveals a newly focused
/// field while the keyboard stays open.
pub const fn event_sources(tier: BrowserKeyboardTier) -> &'static [(EnvEventSource, &'static str)] {
    match tier {
        BrowserKeyboardTier::VirtualKeyboard => &[
            (EnvEventSource::VirtualKeyboard, "geometrychange"),
            (EnvEventSource::VisualViewport, "resize"),
            (EnvEventSource::Window, "resize"),
            (EnvEventSource::Document, "focusin"),
        ],
        BrowserKeyboardTier::VisualViewport => &[
            (EnvEventSource::VisualViewport, "resize"),
            (EnvEventSource::VisualViewport, "scroll"),
            (EnvEventSource::Window, "resize"),
            (EnvEventSource::Document, "focusin"),
        ],
    }
}
