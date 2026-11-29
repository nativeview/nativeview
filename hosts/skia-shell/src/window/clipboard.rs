//! Thin `nve-skia-shell` text-editing clipboard adapter delegating directly to
//! `nve_clipboard::NativeClipboard` (zero duplicate macOS/Windows platform FFI).

use nve_clipboard::{ClipboardBackend, NativeClipboard};
use nve_host_services::ServiceError;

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

struct ShellClipboardAdapter<B> {
    backend: B,
    local_fallback: Option<String>,
}

impl<B: ClipboardBackend + Send> ClipboardProvider for ShellClipboardAdapter<B> {
    fn get_text(&mut self) -> Option<String> {
        match self.backend.read_text() {
            Ok(text) => text,
            Err(ServiceError::Unsupported) => self.local_fallback.clone(),
            Err(_) => None,
        }
    }

    fn set_text(&mut self, text: &str) -> bool {
        match self.backend.write_text(text) {
            Ok(()) => true,
            Err(ServiceError::Unsupported) => {
                self.local_fallback = Some(text.to_owned());
                true
            }
            Err(_) => false,
        }
    }
}

/// Returns the platform clipboard backed by `nve_clipboard::NativeClipboard`, preserving local
/// in-window text-input copy/paste when the OS backend returns [`ServiceError::Unsupported`].
pub fn default_clipboard() -> Box<dyn ClipboardProvider> {
    Box::new(ShellClipboardAdapter {
        backend: NativeClipboard::new(),
        local_fallback: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct UnsupportedBackend;
    impl ClipboardBackend for UnsupportedBackend {
        fn read_text(&self) -> Result<Option<String>, ServiceError> {
            Err(ServiceError::Unsupported)
        }
        fn write_text(&self, _text: &str) -> Result<(), ServiceError> {
            Err(ServiceError::Unsupported)
        }
        fn has_text(&self) -> Result<bool, ServiceError> {
            Err(ServiceError::Unsupported)
        }
        fn clear(&self) -> Result<(), ServiceError> {
            Err(ServiceError::Unsupported)
        }
    }

    #[test]
    fn unsupported_native_clipboard_preserves_local_in_window_fallback() {
        let mut clip = ShellClipboardAdapter {
            backend: UnsupportedBackend,
            local_fallback: None,
        };
        assert_eq!(clip.get_text(), None);
        assert!(clip.set_text("linux-window-copy"));
        assert_eq!(clip.get_text().as_deref(), Some("linux-window-copy"));
    }
}
