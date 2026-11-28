//! Thin `nve-skia-shell` text-editing clipboard adapter delegating directly to
//! `nve_clipboard::NativeClipboard` (zero duplicate macOS/Windows platform FFI).

use nve_clipboard::{ClipboardBackend, NativeClipboard};

/// Platform-agnostic plain-text clipboard interface for shell text-input shortcuts.
pub trait ClipboardProvider: Send {
    fn get_text(&mut self) -> Option<String>;
    fn set_text(&mut self, text: &str) -> bool;
}

/// Deterministic in-memory clipboard used in unit tests.
#[cfg(test)]
#[derive(Debug, Default)]
pub struct InMemoryClipboard {
    inner: nve_clipboard::MemoryClipboard,
}

#[cfg(test)]
impl InMemoryClipboard {
    pub fn new() -> Self {
        Self {
            inner: nve_clipboard::MemoryClipboard::new(),
        }
    }
}

#[cfg(test)]
impl ClipboardProvider for InMemoryClipboard {
    fn get_text(&mut self) -> Option<String> {
        self.inner.read_text().ok().flatten()
    }

    fn set_text(&mut self, text: &str) -> bool {
        self.inner.write_text(text).is_ok()
    }
}

struct NativeShellClipboard(NativeClipboard);

impl ClipboardProvider for NativeShellClipboard {
    fn get_text(&mut self) -> Option<String> {
        self.0.read_text().ok().flatten()
    }

    fn set_text(&mut self, text: &str) -> bool {
        self.0.write_text(text).is_ok()
    }
}

/// Returns the platform clipboard backed by `nve_clipboard::NativeClipboard`.
pub fn default_clipboard() -> Box<dyn ClipboardProvider> {
    Box::new(NativeShellClipboard(NativeClipboard::new()))
}
