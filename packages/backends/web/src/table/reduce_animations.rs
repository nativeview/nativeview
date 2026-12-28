//! The reader's `prefers-reduced-motion` setting, for every plugin that animates in the browser.

/// Whether the reader asked the system for reduced motion right now.
#[must_use]
pub fn prefers_reduce_animations() -> bool {
    web_sys::window()
        .and_then(|w| w.match_media("(prefers-reduced-motion: reduce)").ok().flatten())
        .is_some_and(|m| m.matches())
}
