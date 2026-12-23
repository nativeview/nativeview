//! Registered CSS `@property --name { syntax; inherits; initial-value; }` descriptors stored in
//! [`super::TokenTable`].
//!
//! Populated from `CssThemePack::register_properties` or directly via
//! `TxCore::register_css_property`, and emitted by Web backends into `PaletteSheet` and SSR
//! stylesheets so typed custom properties (`<color>`, `<length>`, `<angle>`, etc.) interpolate
//! natively in the browser.

use nativeview_abi::CssPropertySyntax;

use super::TokenTable;
use crate::tx::TxCore;

/// Maximum byte length of a sanitized CSS custom property name (`--...`).
pub const MAX_CSS_PROPERTY_NAME_LEN: usize = 66;

/// Maximum byte length of a sanitized CSS `@property` `initial-value`.
pub const MAX_CSS_PROPERTY_INITIAL_LEN: usize = 256;

/// Registered CSS `@property` descriptor stored in [`TokenTable`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CssPropertyRecord {
    /// Custom property name including leading `--` (sanitized ASCII `[A-Za-z0-9_-]`).
    pub name: String,
    /// Validated CSS syntax descriptor (`<color>`, `<length>`, `*`, etc.).
    pub syntax: CssPropertySyntax,
    /// Whether the property inherits down the tree (`inherits: true|false`).
    pub inherits: bool,
    /// Optional sanitized raw CSS `initial-value` string.
    pub initial_raw: Option<String>,
}

/// Validates and sanitizes a CSS custom property name (`--<ascii>`), rejecting malformed names or
/// CSS syntax injection.
pub fn sanitize_css_property_name(raw: &str) -> Option<String> {
    let rest = raw.trim().strip_prefix("--")?;
    if rest.is_empty() || rest.len() + 2 > MAX_CSS_PROPERTY_NAME_LEN {
        return None;
    }
    if !rest
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    Some(format!("--{rest}"))
}

/// Sanitizes an optional CSS `@property` `initial-value` string, rejecting control characters,
/// braces, semicolons, quotes, backslashes, CSS comments, and HTML `</style>` breakout sequences.
pub fn sanitize_css_property_initial(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_CSS_PROPERTY_INITIAL_LEN {
        return None;
    }
    if trimmed.contains("</")
        || trimmed.contains("/*")
        || trimmed.contains("*/")
        || trimmed
            .chars()
            .any(|c| c.is_control() || matches!(c, '{' | '}' | ';' | '\\' | '"' | '\''))
    {
        return None;
    }
    Some(trimmed.to_owned())
}

impl TokenTable {
    /// Returns all registered CSS `@property` descriptors in registration order.
    #[inline]
    pub fn css_properties(&self) -> &[CssPropertyRecord] {
        &self.css_properties
    }

    /// Returns `true` when at least one CSS `@property` descriptor is registered.
    #[inline]
    pub fn has_css_properties(&self) -> bool {
        !self.css_properties.is_empty()
    }

    /// Upserts a validated [`CssPropertyRecord`] by `name`. Returns `true` when inserted or
    /// updated (bumping `epoch` and marking `dirty`).
    pub(crate) fn register_css_property(&mut self, record: CssPropertyRecord) -> bool {
        crate::TOKEN_PALETTE_WITNESS.mark();
        if let Some(existing) = self
            .css_properties
            .iter_mut()
            .find(|p| p.name == record.name)
        {
            if *existing == record {
                return false;
            }
            *existing = record;
        } else {
            self.css_properties.push(record);
        }
        self.epoch = self.epoch.wrapping_add(1).max(1);
        self.dirty = true;
        true
    }
}

impl TxCore<'_> {
    /// Registers or updates a CSS `@property` descriptor in [`TokenTable`] for Web emission.
    ///
    /// Returns `false` if `name` is invalid (must match `--[A-Za-z0-9_-]+`), if a non-universal
    /// syntax lacks a valid `initial_raw`, or if an identical descriptor is already registered.
    pub fn register_css_property(
        &mut self,
        name: &str,
        syntax: CssPropertySyntax,
        inherits: bool,
        initial_raw: Option<&str>,
    ) -> bool {
        let Some(name) = sanitize_css_property_name(name) else {
            return false;
        };
        let initial_raw = match initial_raw {
            Some(raw) => match sanitize_css_property_initial(raw) {
                Some(clean) => Some(clean),
                None => return false,
            },
            None => None,
        };
        // CSS Properties & Values Level 1 requires `initial-value` for any non-`*` syntax.
        if syntax != CssPropertySyntax::Universal && initial_raw.is_none() {
            return false;
        }
        self.store.tokens.register_css_property(CssPropertyRecord {
            name,
            syntax,
            inherits,
            initial_raw,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChangeSet, NodeStore};

    #[test]
    fn suppress_transitions_is_single_frame_merges_and_clears_automatically() {
        let mut store = NodeStore::new();
        let mut c1 = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.suppress_transitions();
            tx.commit_into(&mut c1);
        }
        assert!(c1.suppress_transitions, "flag must be set on the committed frame");

        let mut merged = ChangeSet::default();
        merged.merge_from(&c1);
        assert!(merged.suppress_transitions, "merge_from must preserve suppress_transitions");

        let mut c2 = ChangeSet::default();
        {
            let tx = store.tx();
            tx.commit_into(&mut c2);
        }
        assert!(!c2.suppress_transitions, "flag must auto-clear on the next commit_into");
    }

    #[test]
    fn register_css_property_validates_sanitizes_dedups_and_bumps_epoch() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();

        {
            let mut tx = store.tx();
            assert!(!tx.register_css_property("no-prefix", CssPropertySyntax::Color, true, Some("#000")));
            assert!(!tx.register_css_property("--bad;name", CssPropertySyntax::Color, true, Some("#000")));
            assert!(!tx.register_css_property("--needs-init", CssPropertySyntax::Color, true, None));
            assert!(!tx.register_css_property("--xss", CssPropertySyntax::Color, true, Some("red}</style>")));
            assert!(!tx.register_css_property("--cmt1", CssPropertySyntax::Color, true, Some("red /* hi")));
            assert!(!tx.register_css_property("--cmt2", CssPropertySyntax::Color, true, Some("red */")));
            assert!(!tx.register_css_property("--esc", CssPropertySyntax::Color, true, Some(r"\7d red")));
            assert!(!tx.register_css_property("--dq", CssPropertySyntax::Color, true, Some("\"red\"")));
            assert!(!tx.register_css_property("--sq", CssPropertySyntax::Color, true, Some("'red'")));
            assert!(tx.register_css_property("--brand", CssPropertySyntax::Color, true, Some("#2563eb")));
            assert!(tx.register_css_property("--any-tok", CssPropertySyntax::Universal, false, None));
            tx.commit_into(&mut changes);
        }
        assert!(changes.tokens_changed);
        assert_eq!(store.tokens().css_properties().len(), 2);
        let ep1 = store.tokens().epoch();

        // Identical re-registration is a no-op.
        {
            let mut tx = store.tx();
            assert!(!tx.register_css_property("--brand", CssPropertySyntax::Color, true, Some("#2563eb")));
            tx.commit_into(&mut changes);
        }
        assert!(!changes.tokens_changed);
        assert_eq!(store.tokens().epoch(), ep1);

        // Updating initial value replaces in-place and bumps epoch.
        {
            let mut tx = store.tx();
            assert!(tx.register_css_property("--brand", CssPropertySyntax::Color, true, Some("#1d4ed8")));
            tx.commit_into(&mut changes);
        }
        assert!(changes.tokens_changed);
        assert_eq!(store.tokens().css_properties().len(), 2);
        assert_eq!(store.tokens().css_properties()[0].initial_raw.as_deref(), Some("#1d4ed8"));
    }
}
