//! Thin `nve-skia-shell` text-editing clipboard adapter delegating directly to
//! `nve_clipboard::NativeClipboard` + `FallbackClipboard`.

use nve_clipboard::{ClipboardBackend, FallbackClipboard, NativeClipboard};

/// Platform-agnostic plain-text clipboard interface for shell text-input shortcuts.
pub trait ClipboardProvider: Send {
    fn get_text(&mut self) -> Option<String>;
    fn set_text(&mut self, text: &str) -> bool;
}

/// Deterministic in-memory clipboard used in unit tests.
#[cfg(test)]
#[derive(Debug, Default)]
pub struct InMemoryClipboard(nve_clipboard::MemoryClipboard);

#[cfg(test)]
impl InMemoryClipboard {
    pub fn new() -> Self {
        Self(nve_clipboard::MemoryClipboard::new())
    }
}

#[cfg(test)]
impl ClipboardProvider for InMemoryClipboard {
    fn get_text(&mut self) -> Option<String> {
        self.0.read_text().ok().flatten()
    }
    fn set_text(&mut self, text: &str) -> bool {
        self.0.write_text(text).is_ok()
    }
}

impl<B: ClipboardBackend + Send> ClipboardProvider for FallbackClipboard<B> {
    fn get_text(&mut self) -> Option<String> { self.read_text().ok().flatten() }
    fn set_text(&mut self, text: &str) -> bool { self.write_text(text).is_ok() }
}

pub fn default_clipboard() -> Box<dyn ClipboardProvider> {
    Box::new(FallbackClipboard::new(NativeClipboard::new()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_host_services::ServiceError;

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
        let mut clip = FallbackClipboard::new(UnsupportedBackend);
        assert_eq!(clip.get_text(), None);
        assert!(clip.set_text("linux-window-copy"));
        assert_eq!(clip.get_text().as_deref(), Some("linux-window-copy"));
    }
}
