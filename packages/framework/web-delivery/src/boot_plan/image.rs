//! Responsive image `<link rel="preload" as="image" imagesrcset="..." imagesizes="...">` specs
//! carried on [`super::WebBootPlan`] and emitted by [`super::WebBootPlan::head_link_entries`].

use crate::manifest::{contains_header_control_chars, escape_attr};

/// Responsive LCP image preload hint attached to a [`super::WebBootPlan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImagePreloadSpec {
    /// Pre-validated HTML `imagesrcset` attribute value (e.g. `"/assets/hero-600.avif 600w, ..."`).
    pub imagesrcset: String,
    /// Optional HTML `imagesizes` attribute value (e.g. `"(max-width: 768px) 100vw, 50vw"`).
    pub imagesizes: Option<String>,
    /// Optional MIME type hint (`"image/avif"`, `"image/webp"`, etc.).
    pub mime_type: Option<String>,
}

impl ImagePreloadSpec {
    /// Creates a new responsive image preload spec.
    #[must_use]
    pub fn new(
        imagesrcset: impl Into<String>,
        imagesizes: Option<String>,
        mime_type: Option<String>,
    ) -> Self {
        Self {
            imagesrcset: imagesrcset.into(),
            imagesizes,
            mime_type,
        }
    }

    /// Renders `<link rel="preload" as="image" ...>` when `imagesrcset` is non-empty and free of
    /// ASCII control characters.
    #[must_use]
    pub fn head_link_tag(&self) -> Option<String> {
        let srcset = self.imagesrcset.trim();
        if srcset.is_empty() || contains_header_control_chars(srcset) {
            return None;
        }
        let mut tag = String::from("<link rel=\"preload\" as=\"image\"");
        if let Some(ref mime) = self.mime_type {
            let m = mime.trim();
            if !m.is_empty() && !contains_header_control_chars(m) {
                tag.push_str(" type=\"");
                tag.push_str(&escape_attr(m));
                tag.push('"');
            }
        }
        tag.push_str(" imagesrcset=\"");
        tag.push_str(&escape_attr(srcset));
        tag.push('"');
        if let Some(ref sizes) = self.imagesizes {
            let s = sizes.trim();
            if !s.is_empty() && !contains_header_control_chars(s) {
                tag.push_str(" imagesizes=\"");
                tag.push_str(&escape_attr(s));
                tag.push('"');
            }
        }
        tag.push('>');
        Some(tag)
    }
}

impl super::WebBootPlan {
    /// Registers a responsive LCP image preload hint (deduplicated).
    pub fn add_image_preload(&mut self, spec: ImagePreloadSpec) -> &mut Self {
        if !self.image_preloads.contains(&spec) {
            self.image_preloads.push(spec);
        }
        self
    }

    /// Builder: attaches a responsive LCP image preload hint.
    #[must_use]
    pub fn with_image_preload(mut self, spec: ImagePreloadSpec) -> Self {
        self.add_image_preload(spec);
        self
    }

    pub(super) fn append_image_preload_entries(&self, entries: &mut Vec<(String, String, String)>) {
        for spec in &self.image_preloads {
            if let Some(tag) = spec.head_link_tag()
                && !entries.iter().any(|(_, _, existing)| existing == &tag)
            {
                let trimmed = spec.imagesrcset.trim();
                entries.push((trimmed.to_owned(), escape_attr(trimmed), tag));
            }
        }
    }
}
