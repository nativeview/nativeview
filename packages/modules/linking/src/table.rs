//! Cross-platform `nv.link` word table ([`Link`], [`LinkTarget`], [`LinkRel`], [`LinkValue`])
//! and drag-payload contributor ([`LinkDragContributor`]).

use std::sync::Arc;

use nativeview_abi::DragPayload;
use nativeview_engine::drag::{
    build_internal_drag_payload, DragPayloadContributor, DragPayloadRegistry,
};
use nativeview_store::{word_flags, NodeId, NodeStore, NvTable, Str, WordEnum};

/// Navigation target context for a [`Link`] (`nv.link`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum LinkTarget {
    /// Platform default target (current browsing context on web, system handler on native).
    #[default]
    Default = 0,
    /// Open in a new tab or window (`_blank`).
    Blank = 1,
    /// Open in the same browsing context (`_self`).
    Self_ = 2,
    /// Open in the parent browsing context (`_parent`).
    Parent = 3,
}

impl LinkTarget {
    /// Parses an HTML `target` attribute string into [`LinkTarget`].
    #[inline]
    pub fn parse(raw: &str) -> Self {
        match raw.trim() {
            "_blank" => Self::Blank,
            "_self" => Self::Self_,
            "_parent" => Self::Parent,
            _ => Self::Default,
        }
    }
}

word_flags! {
    /// Hyperlink `rel` relationship flags packed into 3 bits.
    pub struct LinkRel(u8) {
        /// Prevents the opened browsing context from accessing `window.opener`.
        const NOOPENER = 1 << 0;
        /// Omits the HTTP `Referer` header when navigating.
        const NOREFERRER = 1 << 1;
        /// Signals search crawlers not to endorse the linked destination.
        const NOFOLLOW = 1 << 2;
    }
}

impl LinkRel {
    /// Parses a whitespace-separated HTML `rel` attribute string into [`LinkRel`].
    #[inline]
    pub fn parse(raw: &str) -> Self {
        let mut rel = Self::EMPTY;
        for tok in raw.split_ascii_whitespace() {
            match tok {
                "noopener" => rel |= Self::NOOPENER,
                "noreferrer" => rel |= Self::NOREFERRER,
                "nofollow" => rel |= Self::NOFOLLOW,
                _ => {}
            }
        }
        rel
    }
}

/// Cross-platform hyperlink target (`<a>` on web, URL opener / link semantics on native).
#[derive(NvTable)]
#[nv_table(name = "nv.link", storage = "sparse", flags = "publish")]
pub struct Link {
    /// Destination URL or deep link (e.g. `"https://nativeview.org"`).
    #[effect(realize, semantics)]
    pub href: Str,
    /// Browsing context target (`Default`, `Blank`, `Self_`, `Parent`).
    #[effect(semantics)]
    pub target: LinkTarget,
    /// Hyperlink relationship flags (`noopener`, `noreferrer`, `nofollow`).
    #[effect(semantics)]
    pub rel: LinkRel,
}

impl LinkValue {
    /// Convenience constructor for a link with default target and empty `rel`.
    #[inline]
    pub fn new(href: impl Into<String>) -> Self {
        Self {
            href: href.into(),
            target: LinkTarget::Default,
            rel: LinkRel::EMPTY,
        }
    }
}

/// [`DragPayloadContributor`] supplying a `text/uri-list` payload when a dragged node carries a
/// non-empty [`Link::href`].
#[derive(Debug, Default, Clone, Copy)]
pub struct LinkDragContributor;

impl DragPayloadContributor for LinkDragContributor {
    #[inline]
    fn contribute(&self, store: &NodeStore, node: NodeId) -> Option<DragPayload> {
        let href = store.try_row::<Link>(node)?.href();
        (!href.is_empty()).then(|| build_internal_drag_payload("text/uri-list", href))
    }
}

/// Registers [`LinkDragContributor`] on [`Link::slot()`] in `registry`.
pub fn register_link_drag_contributor(registry: &mut DragPayloadRegistry) -> bool {
    registry.register(Link::slot(), Arc::new(LinkDragContributor))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::Key64;
    use nativeview_store::ChangeSet;

    #[test]
    fn link_table_wire_layout_and_roundtrip() {
        assert_eq!(Link::DESC.name, "nv.link");
        assert_eq!(Link::DESC.key, Key64::of("nv.link"));

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let n = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            let row = LinkValue {
                href: "https://nv.dev/docs".into(),
                target: LinkTarget::Blank,
                rel: LinkRel::NOOPENER | LinkRel::NOFOLLOW,
            };
            row.write(&mut tx, n);
            tx.commit_into(&mut changes);
            n
        };
        let r = store.try_row::<Link>(n).expect("link row");
        assert_eq!(r.href(), "https://nv.dev/docs");
        assert_eq!(r.target(), LinkTarget::Blank);
        assert_eq!(r.rel(), LinkRel::NOOPENER | LinkRel::NOFOLLOW);

        assert_eq!(LinkTarget::parse("_blank"), LinkTarget::Blank);
        assert_eq!(LinkTarget::parse("_self"), LinkTarget::Self_);
        assert_eq!(LinkTarget::parse("_parent"), LinkTarget::Parent);
        assert_eq!(LinkTarget::parse(""), LinkTarget::Default);
        assert_eq!(
            LinkRel::parse("noopener noreferrer nofollow unknown"),
            LinkRel::NOOPENER | LinkRel::NOREFERRER | LinkRel::NOFOLLOW
        );
    }

    #[test]
    fn link_drag_contributor_emits_uri_list_for_non_empty_href_and_skips_empty() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (filled, empty, plain) = {
            let mut tx = store.tx();
            let filled = tx.create();
            let empty = tx.create();
            let plain = tx.create();
            tx.edit::<Link>(filled).href("https://example.test/docs");
            tx.edit::<Link>(empty).href("");
            tx.set_children(NodeId::ROOT, &[filled, empty, plain]);
            tx.commit_into(&mut changes);
            (filled, empty, plain)
        };

        let mut reg = DragPayloadRegistry::new();
        assert!(!register_link_drag_contributor(&mut reg));

        let payload = reg
            .resolve_internal_payload(&store, filled, "", "")
            ;
        assert_eq!(payload.mime, "text/uri-list");
        assert_eq!(payload.uris, vec!["https://example.test/docs"]);
        assert_eq!(payload.text.as_deref(), Some("https://example.test/docs"));

        assert_eq!(reg.contribute(&store, empty), None);
        assert_eq!(reg.contribute(&store, plain), None);
    }
}
