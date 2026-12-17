//! Soft-keyboard source of the window environment: binds the pure browser keyboard tracker
//! ([`nativeview_tables::keyboard::tracker`]) to this browser's [`WebCaps`] and DOM events.
//!
//! Adding a tier means: a [`BrowserKeyboardTier`] variant with its detection, document policy and
//! [`KeyboardTracker`](nativeview_tables::keyboard::KeyboardTracker) branch in the tracker, and its
//! event sources here ([`event_sources`]). The window-environment guard installs listeners and
//! delivers the result for every tier the same way.

use nativeview_backend_web::{WebCap, WebCaps};
use nativeview_tables::keyboard::{BrowserKeyboardTier, KeyboardDocumentPolicy, KeyboardMode};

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

#[cfg(test)]
mod tests {
    use nativeview_tables::document_head::InteractiveWidget;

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
}
