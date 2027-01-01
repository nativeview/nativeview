//! Whose click a click on a link is: the browser's, which goes somewhere, or the app's, which hears a press.

use nativeview_tables::tables::KeyModifiers;

/// Returns `true` when an `<a href="...">` explicitly opts out of client-side SPA interception
/// via `data-nv-hard-nav="true"`.
#[inline]
pub fn is_hard_nav_anchor(hard_nav_attr: Option<&str>) -> bool {
    hard_nav_attr.is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
}

/// Returns `true` when `href` is a same-page fragment anchor (`#section`, not bare `#` or a path
/// with a fragment such as `/docs#section`).
#[inline]
pub fn is_same_page_hash_href(href: Option<&str>) -> bool {
    href.is_some_and(|v| v.trim().strip_prefix('#').is_some_and(|frag| !frag.is_empty()))
}

/// Returns `true` when `href` resolves to a same-origin HTTP(S) destination (relative path/query/
/// hash, or an absolute/protocol-relative URL matching `page_origin`). Returns `false` for
/// cross-origin URLs and non-HTTP(S) schemes (`mailto:`, `tel:`, `javascript:`, etc.) so SPA
/// `Press` click handlers never silently swallow external or protocol navigation.
pub fn is_same_origin_http_href(href: Option<&str>, page_origin: Option<&str>) -> bool {
    let raw = match href.map(str::trim) {
        Some(v) if !v.is_empty() => v,
        _ => return false,
    };
    if let Some(rest) = raw.strip_prefix("//") {
        let Some(origin) = page_origin.map(str::trim).filter(|o| !o.is_empty()) else {
            return false;
        };
        let Some(origin_auth) = origin
            .strip_prefix("https://")
            .or_else(|| origin.strip_prefix("http://"))
            .or_else(|| origin.split_once("://").map(|(_, a)| a))
            .map(|a| a.trim_end_matches('/'))
        else {
            return false;
        };
        let href_auth = rest.split(['/', '?', '#']).next().unwrap_or("");
        return !href_auth.is_empty() && href_auth.eq_ignore_ascii_case(origin_auth);
    }
    if raw.starts_with('/') || raw.starts_with('#') || raw.starts_with('?') {
        return true;
    }
    // Detect RFC 3986 URI scheme before any `/`, `?`, or `#`.
    let head = raw.split(['/', '?', '#']).next().unwrap_or("");
    if let Some((scheme, after_colon)) = head.split_once(':')
        && !scheme.is_empty()
        && scheme.as_bytes()[0].is_ascii_alphabetic()
        && scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
            return false;
        }
        let Some(origin) = page_origin.map(str::trim).filter(|o| !o.is_empty()) else {
            return false;
        };
        let Some(rest) = raw[scheme.len() + 1..].strip_prefix("//") else {
            let _ = after_colon;
            return false;
        };
        let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
        if auth.is_empty() {
            return false;
        }
        let href_origin = format!("{scheme}://{auth}");
        return href_origin.eq_ignore_ascii_case(origin.trim_end_matches('/'));
    }
    true
}

/// How `attach_click` handles a click inside an owned `<a href>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorClickDisposition {
    /// Browser-only nav (Cmd/Ctrl/Shift/Alt, non-primary, `target != _self`, `download`, hard-nav).
    BrowserOnly,
    /// Same-origin SPA anchor click, or one with a modifier the link takes itself: call `preventDefault()` and emit `Press`.
    InterceptAndPress,
    /// Native browser nav (cross-origin / non-HTTP / non-Press `#hash`) without `preventDefault()`.
    BrowserAndPress,
}

/// A click inside an owned `<a href="...">`, and what the link and the app say about it.
#[derive(Debug, Clone, Copy, Default)]
pub struct AnchorClick<'a> {
    /// DOM `MouseEvent::button`.
    pub button: i16,
    /// The modifiers held during the click.
    pub held: KeyModifiers,
    /// The modifiers that are for the app (`Interaction::press_modifiers`).
    pub taken: KeyModifiers,
    /// The `data-nv-hard-nav` attribute.
    pub hard_nav: Option<&'a str>,
    /// The `target` attribute.
    pub target: Option<&'a str>,
    /// The link has a `download` attribute.
    pub download: bool,
    /// The `href` attribute.
    pub href: Option<&'a str>,
    /// Origin of the page.
    pub page_origin: Option<&'a str>,
    /// The node that hears the press is inside the link, or the link itself.
    pub contains_press: bool,
}

impl AnchorClick<'_> {
    fn opens_here(&self) -> bool {
        self.button == 0
            && self.held.is_empty()
            && !self.download
            && self.target.map(str::trim).is_none_or(|t| t.is_empty() || t.eq_ignore_ascii_case("_self"))
    }

    /// Whose click this is.
    pub fn disposition(&self) -> AnchorClickDisposition {
        // A click with a modifier that the link names is for the app, wherever the link goes.
        if self.button == 0 && !self.held.is_empty() && self.taken.contains(self.held) {
            return AnchorClickDisposition::InterceptAndPress;
        }
        if is_hard_nav_anchor(self.hard_nav) || !self.opens_here() {
            return AnchorClickDisposition::BrowserOnly;
        }
        if is_same_origin_http_href(self.href, self.page_origin)
            && (!is_same_page_hash_href(self.href) || self.contains_press)
        {
            AnchorClickDisposition::InterceptAndPress
        } else {
            AnchorClickDisposition::BrowserAndPress
        }
    }
}
