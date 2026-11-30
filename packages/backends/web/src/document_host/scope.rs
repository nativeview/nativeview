//! Per-surface DOM `id`, WAI-ARIA IDREF, and CSS `--nve-a-*` anchor-name scoping
//! ([INV:web-multi-surface-isolation]).
//!
//! A page root surface (`id="app"`, absent `data-nve-scope`) has `scope = None` and emits raw
//! author IDs unchanged. A scoped island surface (`data-nve-scope="<instance>"`) prefixes its DOM
//! `id`s, ARIA IDREF attributes (`aria-controls`, `aria-labelledby`, `aria-describedby`,
//! `aria-activedescendant`), and CSS anchor names (`--nve-a-<scope>--<id>`) so two surfaces
//! rendering identical component IDs never collide in the browser's document-wide ID / anchor
//! namespaces (including browsers without CSS `anchor-scope`).

use std::borrow::Cow;

/// Maximum sanitized scope prefix length in ASCII bytes.
const MAX_SCOPE_LEN: usize = 48;

/// Writes `raw` sanitized to ASCII `[A-Za-z0-9_-]` (other characters become `_`), up to `max_len`.
pub fn push_sanitized_ident(raw: &str, max_len: usize, out: &mut String) {
    for ch in raw.chars().take(max_len) {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
}

/// Normalizes an optional scope token (`None` when absent or empty).
#[inline]
pub fn normalize_scope(scope: Option<&str>) -> Option<&str> {
    scope.map(str::trim).filter(|s| !s.is_empty())
}

/// Scopes a single DOM `id` for a mount surface. Returns `Cow::Borrowed(raw_id)` with zero
/// allocation when `scope` is `None`/empty or `raw_id` is empty.
pub fn scope_dom_id<'a>(scope: Option<&str>, raw_id: &'a str) -> Cow<'a, str> {
    let Some(scope) = normalize_scope(scope) else {
        return Cow::Borrowed(raw_id);
    };
    if raw_id.is_empty() {
        return Cow::Borrowed(raw_id);
    }
    let mut out = String::with_capacity(scope.len().min(MAX_SCOPE_LEN) + 2 + raw_id.len());
    push_sanitized_ident(scope, MAX_SCOPE_LEN, &mut out);
    out.push_str("--");
    out.push_str(raw_id);
    Cow::Owned(out)
}

/// Scopes a whitespace-separated WAI-ARIA IDREF list (`aria-controls`, `aria-labelledby`,
/// `aria-describedby`, `aria-activedescendant`). Zero allocation when `scope` is `None`/empty.
pub fn scope_idref_list<'a>(scope: Option<&str>, raw: &'a str) -> Cow<'a, str> {
    let Some(scope) = normalize_scope(scope) else {
        return Cow::Borrowed(raw);
    };
    if raw.is_empty() {
        return Cow::Borrowed(raw);
    }
    let mut prefix = String::with_capacity(scope.len().min(MAX_SCOPE_LEN) + 2);
    push_sanitized_ident(scope, MAX_SCOPE_LEN, &mut prefix);
    prefix.push_str("--");

    let mut out = String::with_capacity(raw.len() + prefix.len() * 2);
    for (i, token) in raw.split_ascii_whitespace().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(&prefix);
        out.push_str(token);
    }
    Cow::Owned(out)
}

/// Writes a valid CSS `<dashed-ident>` (`--nve-a-<ident>` or `--nve-a-<scope>--<ident>`) for
/// CSS Anchor Positioning (`anchor-name` / `position-anchor`).
pub fn write_scoped_anchor_ident(scope: Option<&str>, raw_id: &str, out: &mut String) {
    out.push_str("--nve-a-");
    if let Some(scope) = normalize_scope(scope) {
        push_sanitized_ident(scope, MAX_SCOPE_LEN, out);
        out.push_str("--");
    }
    push_sanitized_ident(raw_id, 64, out);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unscoped_returns_borrowed_unchanged() {
        assert!(matches!(scope_dom_id(None, "menu-1"), Cow::Borrowed("menu-1")));
        assert!(matches!(scope_dom_id(Some("  "), "menu-1"), Cow::Borrowed("menu-1")));
        assert!(matches!(scope_idref_list(None, "a b"), Cow::Borrowed("a b")));
        let mut anchor = String::new();
        write_scoped_anchor_ident(None, "menu_trigger_1", &mut anchor);
        assert_eq!(anchor, "--nve-a-menu_trigger_1");
    }

    #[test]
    fn scoped_prefixes_ids_idrefs_and_anchors_uniquely() {
        assert_eq!(scope_dom_id(Some("island-studio"), "menu-1"), "island-studio--menu-1");
        assert_eq!(scope_dom_id(Some("island:a/b"), "x"), "island_a_b--x");
        assert_eq!(
            scope_idref_list(Some("island-ks"), "title-1  desc-2"),
            "island-ks--title-1 island-ks--desc-2"
        );
        let mut a1 = String::new();
        let mut a2 = String::new();
        write_scoped_anchor_ident(Some("island-studio"), "trigger", &mut a1);
        write_scoped_anchor_ident(Some("island-ks"), "trigger", &mut a2);
        assert_eq!(a1, "--nve-a-island-studio--trigger");
        assert_eq!(a2, "--nve-a-island-ks--trigger");
        assert_ne!(a1, a2);
    }
}
