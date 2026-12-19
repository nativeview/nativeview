//! Custom HTML and Web Component tag interop (`WebElement`, `WebElementAttrs`) for Native View Engine.
//!
//! Register `WebElementWebSystem` from `nativeview-web-element-web` on `WebTableRegistry` to
//! render HTML tags, CSS classes and sanitized attributes in the browser and during SSR.
//! Use `.classes("status-card is-idle")` to match an existing stylesheet. Omit `.tag(...)`
//! to keep the node's usual tag. Use `.classes("")` to clear the app's classes.
//!
//! **Rust-only crate:** `nativeview-web-element` is a Web and SSR-only `NodeStore` escape hatch
//! ignored by native hosts and ships no Swift, Kotlin, Dart, C++, or TypeScript client bindings.
//! For embedded web content on native platforms across all SDK languages, use
//! [`nativeview-webview`](https://nativeview.org/docs/modules/webview); for TypeScript browser
//! host embedding, see [TypeScript SDK](https://nativeview.org/docs/sdks/typescript).
//!
//! # Quickstart
//!
//! ```rust
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//! use nativeview_web_element::{WebElement, WebElementAttrs};
//!
//! fn main() {
//!     let mut store = NodeStore::new();
//!     let mut tx = store.tx();
//!     let node = tx.create();
//!     tx.set_children(NodeId::ROOT, &[node]);
//!
//!     let attrs = WebElementAttrs::from_pairs(vec![
//!         ("tone".into(), "info".into()),
//!         ("count".into(), "1".into()),
//!     ]);
//!     tx.edit::<WebElement>(node)
//!         .tag("nv-status-card")
//!         .classes("status-card is-idle")
//!         .attrs(Some(&attrs));
//!
//!     let mut changes = ChangeSet::default();
//!     tx.commit_into(&mut changes);
//!
//!     let row = store.try_row::<WebElement>(node).expect("WebElement row");
//!     assert_eq!(row.tag(), "nv-status-card");
//!     assert_eq!(row.classes(), "status-card is-idle");
//!     let view = store.resource::<WebElementAttrs>(row.attrs()).expect("attrs");
//!     assert_eq!(view.iter().collect::<Vec<_>>(), vec![("count", "1"), ("tone", "info")]);
//! }
//! ```
//!
//! # Platforms
//!
//! - **Web (WASM DOM) & Web SSR:** rendered by `nativeview-web-element-web` (`WebElementWebSystem`).
//! - **Native / Skia / Flutter:** table rows compile and store cleanly in `NodeStore` and are
//!   ignored by non-Web backends.
//!
//! See `packages/modules/web-element/docs/index.mdx` for full guides, ADR-019 ownership rules,
//! sanitization details, and the runnable showcase in `packages/modules/web-element/example/`.

use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_store::{
    sort_dedup_str_pairs, validate_str_pairs_words, write_str_pairs_words, FlatResource, NvTable,
    Res, Str, StrPairsIter, ValidatedWords,
};

const MAX_ATTRS: usize = 512;
const MAX_STR_BYTES: usize = 64 * 1024;

/// Sorted attribute pairs attached to a [`WebElement`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebElementAttrs(pub Arc<[(String, String)]>);

impl WebElementAttrs {
    pub fn from_pairs(pairs: Vec<(String, String)>) -> Self {
        Self(sort_dedup_str_pairs(pairs))
    }
}

/// Zero-copy borrowed view over flat [`WebElementAttrs`] words (`[count, (key_str, val_str)*]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebElementAttrsView<'a>(&'a [u32]);

impl<'a> WebElementAttrsView<'a> {
    #[inline(always)]
    pub const fn len(self) -> usize {
        if self.0.is_empty() { 0 } else { self.0[0] as usize }
    }

    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn iter(self) -> WebElementAttrsIter<'a> {
        // SAFETY: `WebElementAttrsView` is only constructible from `ValidatedWords<WebElementAttrs>`.
        unsafe { StrPairsIter::new_unchecked(self.0, self.len()) }
    }
}

pub type WebElementAttrsIter<'a> = StrPairsIter<'a>;

impl FlatResource for WebElementAttrs {
    const KIND: Key64 = Key64::of("nv.res.web_element_attrs");
    type View<'a> = WebElementAttrsView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        write_str_pairs_words(out, &self.0, MAX_ATTRS, MAX_STR_BYTES)
    }

    fn validate(words: &[u32]) -> bool {
        validate_str_pairs_words(words, MAX_ATTRS, MAX_STR_BYTES)
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> WebElementAttrsView<'_> {
        WebElementAttrsView(words.as_slice())
    }
}

/// Arbitrary custom Web Element table (`nv.web_element`).
#[derive(NvTable)]
#[nv_table(name = "nv.web_element", storage = "sparse", flags = "publish", priority = 118)]
pub struct WebElement {
    #[effect(realize)]
    pub tag: Str,
    /// Whitespace-separated class tokens from the app's stylesheet. An empty string clears them.
    #[effect(paint)]
    pub classes: Str,
    #[effect(semantics, paint)]
    pub attrs: Res<WebElementAttrs>,
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn web_element_table_and_attrs_roundtrip() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<WebElement>(n)
            .tag("my-chart")
            .classes("chart selected")
            .attrs(Some(&WebElementAttrs::from_pairs(vec![(
                "theme".into(),
                "dark".into(),
            )])));
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let row = store.try_row::<WebElement>(n).unwrap();
        assert_eq!(row.tag(), "my-chart");
        assert_eq!(row.classes(), "chart selected");
        let attrs = store.resource::<WebElementAttrs>(row.attrs()).unwrap();
        let got: Vec<(&str, &str)> = attrs.iter().collect();
        assert_eq!(got, vec![("theme", "dark")]);

        let orig = WebElementAttrs::from_pairs(vec![
            ("theme".into(), "dark".into()),
            ("aria-label".into(), "Chart".into()),
        ]);
        let mut words = Vec::new();
        assert!(orig.write_words(&mut words));
        let vw = nativeview_store::ValidatedWords::<WebElementAttrs>::try_new(&words).unwrap();
        let rebuilt = WebElementAttrs::from_pairs(
            WebElementAttrs::view(vw)
                .iter()
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
        );
        assert_eq!(rebuilt, orig);
        assert!(!WebElementAttrs::validate(&[]));
        assert!(!WebElementAttrs::validate(&[0x7FFF_FFFF]));
    }
}
