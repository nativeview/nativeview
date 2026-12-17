//! `<head>` metadata every NV web page declares, single-sourced for the SSR, SSG and streaming
//! shells, `nv new` templates and examples. Static pages carry the same tags verbatim, enforced by
//! `[INV:canonical-viewport-meta]`.

macro_rules! viewport_content {
    () => {
        "width=device-width, initial-scale=1, viewport-fit=cover, interactive-widget=resizes-content"
    };
}

macro_rules! color_scheme_content {
    () => {
        "light dark"
    };
}

/// `<meta name="viewport">` content.
///
/// - `viewport-fit=cover` lays the page under notches and home indicators so
///   `env(safe-area-inset-*)` reports real insets (they read `0` otherwise on iOS).
/// - `interactive-widget=resizes-content` shrinks the layout viewport above an open soft keyboard,
///   so `100dvh` surfaces and fixed bottom bars stay visible.
pub const VIEWPORT_META_CONTENT: &str = viewport_content!();

/// `<meta name="color-scheme">` content: the page renders both schemes itself, so browsers never
/// recolor it (Safari's automatic dark mode skips pages that declare a scheme).
pub const COLOR_SCHEME_META_CONTENT: &str = color_scheme_content!();

/// The `interactive-widget` viewport key: what an open soft keyboard resizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InteractiveWidget {
    /// The layout viewport shrinks above the keyboard (the static default of every page).
    ResizesContent,
    /// Only the visual viewport shrinks; the page keeps its size and the keyboard overlays it.
    ResizesVisual,
}

impl InteractiveWidget {
    /// The viewport key's value (`resizes-content`, `resizes-visual`).
    pub const fn value(self) -> &'static str {
        match self {
            Self::ResizesContent => "resizes-content",
            Self::ResizesVisual => "resizes-visual",
        }
    }
}

/// `content` (a `<meta name="viewport">` content list) with `key` set to `value`, or removed for
/// `None`. Other keys keep their order and values; a set key keeps its position, a new one is
/// appended. The web runtime edits the live meta this way, so a page's own keys survive.
pub fn viewport_content_with(content: &str, key: &str, value: Option<&str>) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut placed = false;
    for entry in content.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        let name = entry.split_once('=').map_or(entry, |(k, _)| k).trim();
        if !name.eq_ignore_ascii_case(key) {
            out.push(entry.to_owned());
        } else if let Some(v) = value.filter(|_| !placed) {
            out.push(format!("{key}={v}"));
            placed = true;
        }
    }
    if let Some(v) = value.filter(|_| !placed) {
        out.push(format!("{key}={v}"));
    }
    out.join(", ")
}

/// Both meta tags, in the order pages carry them.
pub const DOCUMENT_HEAD_META: &str = concat!(
    "<meta name=\"viewport\" content=\"",
    viewport_content!(),
    "\">\n<meta name=\"color-scheme\" content=\"",
    color_scheme_content!(),
    "\">"
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_meta_carries_both_contents_verbatim() {
        assert_eq!(
            DOCUMENT_HEAD_META,
            format!(
                "<meta name=\"viewport\" content=\"{VIEWPORT_META_CONTENT}\">\n<meta name=\"color-scheme\" content=\"{COLOR_SCHEME_META_CONTENT}\">"
            )
        );
        for part in ["width=device-width", "initial-scale=1", "viewport-fit=cover", "interactive-widget=resizes-content"] {
            assert!(VIEWPORT_META_CONTENT.split(", ").any(|p| p == part), "{part}");
        }
        assert!(!VIEWPORT_META_CONTENT.contains('"') && !COLOR_SCHEME_META_CONTENT.contains('"'));
        let widget = format!("interactive-widget={}", InteractiveWidget::ResizesContent.value());
        assert!(VIEWPORT_META_CONTENT.split(", ").any(|p| p == widget));
    }

    #[test]
    fn viewport_content_with_replaces_appends_and_removes_one_key() {
        let visual = viewport_content_with(VIEWPORT_META_CONTENT, "interactive-widget", Some("resizes-visual"));
        assert_eq!(visual, VIEWPORT_META_CONTENT.replace("resizes-content", "resizes-visual"));
        // Round trip back to the canonical content.
        assert_eq!(viewport_content_with(&visual, "interactive-widget", Some("resizes-content")), VIEWPORT_META_CONTENT);
        // Appended when missing, removed again.
        let capped = viewport_content_with(VIEWPORT_META_CONTENT, "maximum-scale", Some("1"));
        assert_eq!(capped, format!("{VIEWPORT_META_CONTENT}, maximum-scale=1"));
        assert_eq!(viewport_content_with(&capped, "maximum-scale", None), VIEWPORT_META_CONTENT);
        // Idempotent, case-insensitive keys, odd spacing, duplicates collapse to one entry.
        assert_eq!(viewport_content_with(&capped, "maximum-scale", Some("1")), capped);
        assert_eq!(
            viewport_content_with("width=device-width,Maximum-Scale = 5 ,, maximum-scale=2", "maximum-scale", Some("1")),
            "width=device-width, maximum-scale=1"
        );
        assert_eq!(viewport_content_with("", "maximum-scale", Some("1")), "maximum-scale=1");
        assert_eq!(viewport_content_with("width=device-width", "maximum-scale", None), "width=device-width");
        // A bare key (no `=`) is a key too.
        assert_eq!(viewport_content_with("width=device-width, shrink-to-fit", "shrink-to-fit", None), "width=device-width");
    }
}
