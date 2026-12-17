//! `<head>` metadata every NV web page declares, single-sourced for the SSR, SSG and streaming
//! shells, `nv new` templates and examples. Static pages carry the same tags verbatim, enforced by
//! `[INV:canonical-viewport-meta]`.

macro_rules! viewport_content {
    ($widget:literal) => {
        concat!("width=device-width, initial-scale=1, viewport-fit=cover, interactive-widget=", $widget)
    };
    () => {
        viewport_content!("resizes-content")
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
    /// The full `<meta name="viewport">` content with this `interactive-widget` value; the web
    /// runtime writes it when the app's keyboard mode differs from the static default.
    pub const fn viewport_meta_content(self) -> &'static str {
        match self {
            Self::ResizesContent => viewport_content!("resizes-content"),
            Self::ResizesVisual => viewport_content!("resizes-visual"),
        }
    }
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
        assert_eq!(InteractiveWidget::ResizesContent.viewport_meta_content(), VIEWPORT_META_CONTENT);
    }

    #[test]
    fn interactive_widget_variants_differ_only_in_the_widget_key() {
        let visual = InteractiveWidget::ResizesVisual.viewport_meta_content();
        assert_eq!(visual, VIEWPORT_META_CONTENT.replace("resizes-content", "resizes-visual"));
        assert_eq!(visual.matches("interactive-widget=").count(), 1);
    }
}
