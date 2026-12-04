//! Plain-text copy/cut/paste exchange seam for desktop text-input shortcuts.
//!
//! Runnable shells inject an OS-backed implementation (for example `nativeview-clipboard`), while
//! headless tests and module-free embedders default to [`InMemoryTextExchange`].

/// Platform-agnostic plain-text exchange interface for desktop text-input shortcuts.
pub trait TextExchange: Send {
    fn get_text(&mut self) -> Option<String>;
    fn set_text(&mut self, text: &str) -> bool;
}

/// Deterministic in-memory plain-text buffer used as the module-free default and in unit tests.
#[derive(Debug, Default)]
pub struct InMemoryTextExchange {
    value: Option<String>,
}

impl InMemoryTextExchange {
    pub fn new() -> Self {
        Self { value: None }
    }
}

impl TextExchange for InMemoryTextExchange {
    fn get_text(&mut self) -> Option<String> {
        self.value.clone()
    }

    fn set_text(&mut self, text: &str) -> bool {
        self.value = Some(text.to_owned());
        true
    }
}

impl nativeview_backend_skia::EditTextExchange for Box<dyn TextExchange> {
    #[inline]
    fn get_text(&mut self) -> Option<String> {
        (**self).get_text()
    }

    #[inline]
    fn set_text(&mut self, text: &str) -> bool {
        (**self).set_text(text)
    }
}

pub fn default_text_exchange() -> Box<dyn TextExchange> {
    Box::new(InMemoryTextExchange::new())
}
