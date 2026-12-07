//! Pure preset payloads, format-probe summaries, and snapshot models for the Clipboard showcase.

use nativeview_clipboard::{ClipboardFormat, RichClipboardPayload};

/// One selectable UTF-8 plain-text snippet preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipboardTextPreset {
    pub test_id: &'static str,
    pub label: &'static str,
    pub text: &'static str,
}

/// Three plain-text presets covering emoji, multiline UTF-8, and international diacritics/CJK.
pub const CLIPBOARD_TEXT_PRESETS: [ClipboardTextPreset; 3] = [
    ClipboardTextPreset {
        test_id: "preset-hello",
        label: "Hello UTF-8",
        text: "Hello, Native View! 🚀",
    },
    ClipboardTextPreset {
        test_id: "preset-multiline",
        label: "Multiline Note",
        text: "Line 1: Direct-FFI\nLine 2: Zero-Copy Clipboard",
    },
    ClipboardTextPreset {
        test_id: "preset-unicode",
        label: "Unicode / CJK",
        text: "Café naïve résumé — 日本語",
    },
];

/// One selectable rich multi-format clipboard preset (plain text + HTML + optional RTF).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipboardRichPreset {
    pub test_id: &'static str,
    pub label: &'static str,
    pub plain_text: &'static str,
    pub html: &'static str,
    pub rtf: Option<&'static str>,
}

impl ClipboardRichPreset {
    /// Materializes this preset as a [`RichClipboardPayload`].
    #[must_use]
    pub fn to_payload(self) -> RichClipboardPayload {
        RichClipboardPayload {
            plain_text: Some(self.plain_text.to_owned()),
            html: Some(self.html.to_owned()),
            rtf: self.rtf.map(str::to_owned),
        }
    }
}

/// Rich multi-format clipboard presets exercising HTML+Plain and HTML+RTF+Plain writes.
pub const CLIPBOARD_RICH_PRESETS: [ClipboardRichPreset; 2] = [
    ClipboardRichPreset {
        test_id: "preset-rich-html",
        label: "Rich HTML + Plain",
        plain_text: "NativeView Rich Summary",
        html: "<strong>NativeView</strong> <em>Rich Summary</em>",
        rtf: None,
    },
    ClipboardRichPreset {
        test_id: "preset-rich-full",
        label: "Rich HTML + RTF",
        plain_text: "Release Notes v0.1",
        html: "<h2>Release Notes v0.1</h2><p>Direct-FFI Clipboard</p>",
        rtf: Some(r"{\rtf1\ansi Release Notes v0.1}"),
    },
];

/// All five [`ClipboardFormat`] variants probed by the showcase inspector.
pub const PROBED_CLIPBOARD_FORMATS: [(ClipboardFormat, &str, &str); 5] = [
    (ClipboardFormat::PlainText, "fmt-plain", "Plain"),
    (ClipboardFormat::Html, "fmt-html", "HTML"),
    (ClipboardFormat::Rtf, "fmt-rtf", "RTF"),
    (ClipboardFormat::ImagePng, "fmt-png", "PNG"),
    (ClipboardFormat::FileList, "fmt-files", "Files"),
];

/// Snapshot of probed format presence flags from `ClipboardBackend::has_format`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClipboardFormatProbe {
    pub plain_text: bool,
    pub html: bool,
    pub rtf: bool,
    pub image_png: bool,
    pub file_list: bool,
}

impl ClipboardFormatProbe {
    /// Returns whether `format` was reported present.
    #[must_use]
    pub fn contains(&self, format: ClipboardFormat) -> bool {
        match format {
            ClipboardFormat::PlainText => self.plain_text,
            ClipboardFormat::Html => self.html,
            ClipboardFormat::Rtf => self.rtf,
            ClipboardFormat::ImagePng => self.image_png,
            ClipboardFormat::FileList => self.file_list,
        }
    }

    /// Sets the presence flag for `format`.
    pub fn set(&mut self, format: ClipboardFormat, present: bool) {
        match format {
            ClipboardFormat::PlainText => self.plain_text = present,
            ClipboardFormat::Html => self.html = present,
            ClipboardFormat::Rtf => self.rtf = present,
            ClipboardFormat::ImagePng => self.image_png = present,
            ClipboardFormat::FileList => self.file_list = present,
        }
    }

    /// Compact comma-separated label listing all active formats (or `"None"`).
    #[must_use]
    pub fn summary(&self) -> String {
        let mut names: Vec<&'static str> = Vec::with_capacity(5);
        for &(fmt, _, label) in &PROBED_CLIPBOARD_FORMATS {
            if self.contains(fmt) {
                names.push(label);
            }
        }
        if names.is_empty() {
            "Formats: None".to_owned()
        } else {
            format!("Formats: {}", names.join(", "))
        }
    }
}

/// Live UI readout model shared across sync and async clipboard operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardSnapshot {
    pub has_text: bool,
    pub plain_text: Option<String>,
    pub html: Option<String>,
    pub rtf: Option<String>,
    pub formats: ClipboardFormatProbe,
    pub last_op: String,
    pub last_error: Option<String>,
}

impl Default for ClipboardSnapshot {
    fn default() -> Self {
        Self {
            has_text: false,
            plain_text: None,
            html: None,
            rtf: None,
            formats: ClipboardFormatProbe::default(),
            last_op: "Ready".to_owned(),
            last_error: None,
        }
    }
}

/// Formats the incrementing counter snippet written by the counter action button.
#[must_use]
pub fn format_counter_payload(step: u32) -> String {
    format!("NativeView Clipboard Counter #{step}")
}
