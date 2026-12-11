//! Plain-text copy/cut/paste exchange seam for editable controls across retained hosts
//! (Skia desktop, TUI, and custom embedders).
//!
//! Runnable shells inject an OS-backed implementation (e.g. `nativeview-clipboard` or OSC 52),
//! while headless tests and module-free embedders default to [`InMemoryTextExchange`].

/// Platform-agnostic plain-text exchange interface for editable-control clipboard shortcuts.
pub trait TextExchange: Send {
    /// Reads plain UTF-8 text from the clipboard, if available.
    fn get_text(&mut self) -> Option<String>;
    /// Writes plain UTF-8 `text` to the clipboard, returning `true` on success.
    fn set_text(&mut self, text: &str) -> bool;
}

impl TextExchange for Box<dyn TextExchange> {
    #[inline]
    fn get_text(&mut self) -> Option<String> {
        (**self).get_text()
    }

    #[inline]
    fn set_text(&mut self, text: &str) -> bool {
        (**self).set_text(text)
    }
}

/// Deterministic in-memory plain-text buffer used as the module-free default and in unit tests.
#[derive(Debug, Default)]
pub struct InMemoryTextExchange {
    value: Option<String>,
}

impl InMemoryTextExchange {
    /// Creates an empty [`InMemoryTextExchange`] buffer.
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

/// Constructs the default module-free [`InMemoryTextExchange`] boxed as `dyn TextExchange`.
pub fn default_text_exchange() -> Box<dyn TextExchange> {
    Box::new(InMemoryTextExchange::new())
}
