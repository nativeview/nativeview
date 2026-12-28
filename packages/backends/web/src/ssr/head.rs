//! Shared typed metadata for buffered and streaming documents.
use crate::html::{push_attr_escaped, write_attr};

/// Add this exact source expression to CSP script-src when using hash-based theme hydration.
pub const THEME_SCRIPT_CSP: &str = "'sha256-di8qCrBGyFSNqUzV6lokCfqr8RvdBbu9tl83IIcC9dM='";

#[derive(Debug, Clone, PartialEq, Eq)]
enum Item {
    Link(&'static str, String),
    Meta(&'static str, String, String, Option<String>),
}

/// Escaped metadata and root attributes common to both document writers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentHead {
    items: Vec<Item>,
    class: Option<String>,
    data: std::collections::BTreeMap<String, String>,
    theme: Option<Option<String>>,
}

impl DocumentHead {
    fn link(mut self, rel: &'static str, url: impl Into<String>) -> Self {
        let url = url.into();
        let raw = url.trim();
        if !raw.is_empty()
            && !raw.chars().any(char::is_control)
            && !raw.contains('\\')
            && (!raw
                .split(['/', '?', '#'])
                .next()
                .unwrap_or("")
                .contains(':')
                || ["https://", "http://"].iter().any(|prefix| {
                    raw.get(..prefix.len())
                        .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
                }))
        {
            self.items.push(Item::Link(rel, raw.into()));
        }
        self
    }
    fn meta(
        mut self,
        attr: &'static str,
        key: String,
        value: impl Into<String>,
        media: Option<&str>,
    ) -> Self {
        self.items.push(Item::Meta(
            attr,
            key,
            value.into(),
            media.map(str::to_owned),
        ));
        self
    }
    /// Declare the canonical document URL.
    pub fn canonical(self, url: impl Into<String>) -> Self {
        self.link("canonical", url)
    }
    /// Append an OpenGraph property, e.g. `image:alt`. Repeated images retain their order.
    pub fn open_graph(self, key: &str, value: impl Into<String>) -> Self {
        self.meta("property", format!("og:{key}"), value, None)
    }
    /// Set a Twitter card field, e.g. `card` or `image`.
    pub fn twitter(self, key: &str, value: impl Into<String>) -> Self {
        self.meta("name", format!("twitter:{key}"), value, None)
    }
    /// Add crawler directives for this document.
    pub fn robots(self, value: impl Into<String>) -> Self {
        self.meta("name", "robots".into(), value, None)
    }
    /// Add a home-screen icon.
    pub fn apple_touch_icon(self, url: impl Into<String>) -> Self {
        self.link("apple-touch-icon", url)
    }
    /// Add an Apple mobile web app field, e.g. `title`, `capable` or `status-bar-style`.
    pub fn apple_mobile(self, key: &str, value: impl Into<String>) -> Self {
        self.meta("name", format!("apple-mobile-web-app-{key}"), value, None)
    }
    /// Append a browser theme color, optionally scoped by a media query.
    pub fn theme_color(self, value: impl Into<String>, media: Option<&str>) -> Self {
        self.meta("name", "theme-color".into(), value, media)
    }
    /// Link a web app manifest.
    pub fn manifest(self, url: impl Into<String>) -> Self {
        self.link("manifest", url)
    }
    /// Set the root class list.
    pub fn html_class(mut self, value: impl Into<String>) -> Self {
        self.class = Some(value.into());
        self
    }
    /// Set a root data attribute by suffix, e.g. `skin`. Reject markup in attribute names.
    pub fn html_data(mut self, key: &str, value: impl Into<String>) -> Result<Self, &'static str> {
        if key.is_empty()
            || !key.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.')
            })
        {
            return Err("invalid HTML data attribute");
        }
        self.data.insert(format!("data-{key}"), value.into());
        Ok(self)
    }
    /// Restore nv-theme-mode, nv-skin and nv-brand before CSS. Use a fresh 128-bit
    /// base64 nonce, or None with [`THEME_SCRIPT_CSP`] in script-src.
    pub fn hydrate_theme(mut self, nonce: Option<&str>) -> Result<Self, &'static str> {
        if let Some(value) = nonce {
            let raw = value.trim_end_matches('=');
            if raw.len() < 22
                || raw.len() % 4 == 1
                || value.len() - raw.len() > 2
                || (raw.len() != value.len() && value.len() % 4 != 0)
                || !raw
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'-' | b'_'))
            {
                return Err("invalid CSP nonce");
            }
        }
        self.theme = Some(nonce.map(str::to_owned));
        Ok(self)
    }

    pub(super) fn write_attributes(&self, out: &mut String) {
        if let Some(class) = &self.class {
            write_attr("class", class, out);
        }
        for (name, value) in &self.data {
            write_attr(name, value, out);
        }
    }

    pub(super) fn write(&self, out: &mut String) {
        if let Some(nonce) = &self.theme {
            out.push_str("<script data-nv-theme");
            if let Some(nonce) = nonce {
                write_attr("nonce", nonce, out);
            }
            out.push('>');
            out.push_str(include_str!("theme.js"));
            out.push_str("</script>");
        }
        for item in &self.items {
            match item {
                Item::Link(rel, url) => {
                    out.push_str("<link");
                    write_attr("rel", rel, out);
                    write_attr("href", url, out);
                }
                Item::Meta(attr, key, value, media) => {
                    out.push_str("<meta");
                    write_attr(attr, key, out);
                    write_attr("content", value, out);
                    if let Some(m) = media {
                        write_attr("media", m, out);
                    }
                }
            }
            out.push('>');
        }
    }
}

pub(crate) fn sanitize_favicon_href(href: impl Into<String>) -> Option<String> {
    let raw = href.into();
    let trimmed = raw.trim();
    (!trimmed.is_empty() && !trimmed.bytes().any(|b| b.is_ascii_control()))
        .then(|| trimmed.to_owned())
}

pub(crate) fn push_favicon_link_tag(favicon: Option<&str>, out: &mut String) -> bool {
    let Some(href) = favicon
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.bytes().any(|b| b.is_ascii_control()))
    else {
        return false;
    };
    out.push_str("<link rel=\"icon\"");
    if let Some(mime) =
        nativeview_codec::media_type::for_url(&href).filter(|m| m.starts_with("image/"))
    {
        out.push_str(" type=\"");
        out.push_str(mime);
        out.push('"');
    }
    out.push_str(" href=\"");
    push_attr_escaped(href, out);
    out.push_str("\">");
    true
}
