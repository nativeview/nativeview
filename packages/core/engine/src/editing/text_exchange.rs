//! Plain-text and rich clipboard paste exchange seam for editable controls and node `on_paste`
//! across retained hosts (Skia desktop, TUI, and custom embedders).
//!
//! Runnable shells inject an OS-backed implementation (e.g. `nativeview-clipboard` or OSC 52),
//! while headless tests and module-free embedders default to [`InMemoryTextExchange`].

/// One owned file or image entry captured in a single [`PasteClipboardSnapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasteClipboardFile {
    /// File name (may be empty for unnamed clipboard images).
    pub name: String,
    /// MIME type (e.g. `"image/png"`).
    pub mime: String,
    /// Raw file bytes.
    pub bytes: Vec<u8>,
}

/// Single-capture clipboard snapshot shared between `InteractionEvent::Paste` and any
/// non-prevented default editable-control insertion so a paste shortcut never diverges by
/// re-reading the live clipboard during default editing.
///
/// Note: on OS clipboard APIs that do not offer a cross-format atomic transaction across rich
/// text, file lists, and images, multi-format capture is best-effort coherent (implementations
/// may detect mid-read changes and retry once).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PasteClipboardSnapshot {
    /// Optional plain-text clipboard content (`text/plain`).
    pub text: Option<String>,
    /// Optional rich HTML clipboard content (`text/html`).
    pub html: Option<String>,
    /// Optional pasted files or image entries.
    pub files: Vec<PasteClipboardFile>,
    /// `true` when any clipboard file/image or payload exceeded capture caps and was omitted.
    pub truncated: bool,
}

impl PasteClipboardSnapshot {
    /// Returns `true` when this snapshot contains no text, no HTML, and zero files.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.text.is_none() && self.html.is_none() && self.files.is_empty()
    }
}

/// Platform-agnostic clipboard exchange interface for editable controls and node `on_paste`.
pub trait TextExchange: Send {
    /// Reads plain UTF-8 text from the clipboard, if available.
    fn get_text(&mut self) -> Option<String>;
    /// Borrows plain UTF-8 text from the clipboard without mandatory allocation when supported.
    fn with_text(&mut self, f: &mut dyn FnMut(Option<&str>)) {
        let owned = self.get_text();
        f(owned.as_deref());
    }
    /// Writes plain UTF-8 `text` to the clipboard, returning `true` on success.
    fn set_text(&mut self, text: &str) -> bool;
    /// Captures a single clipboard snapshot (`text/plain`, optional `text/html`, and optional
    /// files/images) shared between `InteractionEvent::Paste` and non-prevented default editing.
    /// Defaults to wrapping [`Self::get_text`].
    fn get_paste_snapshot(&mut self) -> PasteClipboardSnapshot {
        PasteClipboardSnapshot {
            text: self.get_text(),
            html: None,
            files: Vec::new(),
            truncated: false,
        }
    }
    /// Populates `out` with a single-capture clipboard snapshot (reusing buffer capacity where
    /// possible) shared between `InteractionEvent::Paste` and non-prevented default editing.
    /// Like [`Self::get_paste_snapshot`], multi-format capture on OS clipboards without a
    /// cross-format atomic transaction is best-effort coherent.
    fn read_paste_snapshot_into(&mut self, out: &mut PasteClipboardSnapshot) {
        *out = self.get_paste_snapshot();
    }
}

impl TextExchange for Box<dyn TextExchange> {
    #[inline]
    fn get_text(&mut self) -> Option<String> {
        (**self).get_text()
    }

    #[inline]
    fn with_text(&mut self, f: &mut dyn FnMut(Option<&str>)) {
        (**self).with_text(f);
    }

    #[inline]
    fn set_text(&mut self, text: &str) -> bool {
        (**self).set_text(text)
    }

    #[inline]
    fn get_paste_snapshot(&mut self) -> PasteClipboardSnapshot {
        (**self).get_paste_snapshot()
    }

    #[inline]
    fn read_paste_snapshot_into(&mut self, out: &mut PasteClipboardSnapshot) {
        (**self).read_paste_snapshot_into(out);
    }
}

/// Deterministic in-memory clipboard buffer used as the module-free default and in unit tests.
#[derive(Debug, Default)]
pub struct InMemoryTextExchange {
    snapshot: PasteClipboardSnapshot,
}

impl InMemoryTextExchange {
    /// Creates an empty [`InMemoryTextExchange`] buffer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Stores a full rich clipboard snapshot (plain text, HTML, and/or files) for tests/embedders.
    pub fn set_paste_snapshot(&mut self, snapshot: PasteClipboardSnapshot) {
        self.snapshot = snapshot;
    }
}

fn copy_opt_str_into(dst: &mut Option<String>, src: Option<&str>) {
    match src {
        Some(s) => {
            let buf = dst.get_or_insert_with(String::new);
            buf.clear();
            buf.push_str(s);
        }
        None => *dst = None,
    }
}

impl TextExchange for InMemoryTextExchange {
    fn get_text(&mut self) -> Option<String> {
        self.snapshot.text.clone()
    }

    fn with_text(&mut self, f: &mut dyn FnMut(Option<&str>)) {
        f(self.snapshot.text.as_deref());
    }

    fn set_text(&mut self, text: &str) -> bool {
        copy_opt_str_into(&mut self.snapshot.text, Some(text));
        self.snapshot.html = None;
        self.snapshot.files.clear();
        self.snapshot.truncated = false;
        true
    }

    fn get_paste_snapshot(&mut self) -> PasteClipboardSnapshot {
        self.snapshot.clone()
    }

    fn read_paste_snapshot_into(&mut self, out: &mut PasteClipboardSnapshot) {
        copy_opt_str_into(&mut out.text, self.snapshot.text.as_deref());
        copy_opt_str_into(&mut out.html, self.snapshot.html.as_deref());
        out.files.clear();
        out.files.extend(self.snapshot.files.iter().cloned());
        out.truncated = self.snapshot.truncated;
    }
}

/// Constructs the default module-free [`InMemoryTextExchange`] boxed as `dyn TextExchange`.
pub fn default_text_exchange() -> Box<dyn TextExchange> {
    Box::new(InMemoryTextExchange::new())
}
