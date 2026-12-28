//! Web DOM & SSR [`WebTableSystem`] leaf adapter for `nv.link` ([`LinkWebSystem`]).
//!
//! Renders [`nativeview_linking::Link`] nodes as `<a>` elements with sanitized `href`, `target`
//! (`_blank` / `_parent`), and `rel` (`noopener` / `noreferrer` / `nofollow`, automatically
//! adding `noopener noreferrer` when `target == LinkTarget::Blank`).

use std::borrow::Cow;

use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{
    id_scope, is_safe_web_url, WebBackend, WebSystemCommitCtx, WebTableCaps, WebTableRegistry,
    WebTableSystem,
};
use nativeview_linking::{Link, LinkRel, LinkTarget};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

const HREF_WORD_MASK: u32 = 1u32 << Link::HREF.word();
const TARGET_REL_WORD_MASK: u32 = (1u32 << Link::TARGET.word()) | (1u32 << Link::REL.word());

#[inline]
const fn link_target_attr(target: LinkTarget) -> &'static str {
    match target {
        LinkTarget::Default | LinkTarget::Self_ => "",
        LinkTarget::Blank => "_blank",
        LinkTarget::Parent => "_parent",
    }
}

/// Formats effective `rel` tokens as a `&'static str` covering all 8 combinations of the 3-bit
/// [`LinkRel`] mask with zero heap allocation (automatically adding `noopener noreferrer` for
/// [`LinkTarget::Blank`]).
#[inline]
const fn link_rel_attr(target: LinkTarget, rel: LinkRel) -> &'static str {
    let flags = if matches!(target, LinkTarget::Blank) {
        rel.bits() | LinkRel::NOOPENER.bits() | LinkRel::NOREFERRER.bits()
    } else {
        rel.bits()
    };
    const NOOPENER: u8 = LinkRel::NOOPENER.bits();
    const NOREFERRER: u8 = LinkRel::NOREFERRER.bits();
    const NOFOLLOW: u8 = LinkRel::NOFOLLOW.bits();
    match flags & (NOOPENER | NOREFERRER | NOFOLLOW) {
        0 => "",
        b if b == NOOPENER => "noopener",
        b if b == NOREFERRER => "noreferrer",
        b if b == NOFOLLOW => "nofollow",
        b if b == (NOOPENER | NOREFERRER) => "noopener noreferrer",
        b if b == (NOOPENER | NOFOLLOW) => "noopener nofollow",
        b if b == (NOREFERRER | NOFOLLOW) => "noreferrer nofollow",
        _ => "noopener noreferrer nofollow",
    }
}

/// [`WebTableSystem`] plugin for [`Link`] (`nv.link`).
///
/// - `tag_name`: `"a"` when `Link` is attached.
/// - `write_ssr_attrs` & `commit_node`: emits sanitized `href`, `target`, and `rel`
///   (automatically adding `noopener noreferrer` for [`LinkTarget::Blank`]).
#[derive(Debug, Default, Clone, Copy)]
pub struct LinkWebSystem;

impl LinkWebSystem {
    #[must_use]
    #[inline]
    pub const fn new() -> Self {
        Self
    }
}

/// Registers [`LinkWebSystem`] into a [`WebTableRegistry`].
#[inline]
pub fn register_linking_web_tables(registry: &mut WebTableRegistry) {
    registry.register(LinkWebSystem);
}

/// Installs [`LinkWebSystem`] on a [`WebBackend`].
#[inline]
pub fn install_linking_web(backend: &mut WebBackend) {
    backend.register_table_system(LinkWebSystem);
}

/// Scopes same-document `#fragment` hrefs with `id_scope` so skip links and in-page anchors
/// inside scoped Web islands match the scoped target DOM `id` (`<scope>--<target>`).
/// Returns `Cow::Borrowed(href)` with zero heap allocation when unscoped or non-fragment.
#[inline]
fn resolve_scoped_href<'a>(href: &'a str, scope: Option<&str>) -> Cow<'a, str> {
    if let Some(frag) = href.strip_prefix('#')
        && !frag.is_empty()
        && let Cow::Owned(scoped_id) = id_scope::scope_dom_id(scope, frag)
    {
        let mut out = String::with_capacity(scoped_id.len() + 1);
        out.push('#');
        out.push_str(&scoped_id);
        return Cow::Owned(out);
    }
    Cow::Borrowed(href)
}

impl WebTableSystem for LinkWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Link::slot()
    }

    #[inline]
    fn priority(&self) -> u8 {
        100
    }

    #[inline]
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG | WebTableCaps::SSR_ATTRS
    }

    #[inline]
    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("a")
    }

    fn write_ssr_attrs(
        &self,
        store: &NodeStore,
        node: NodeId,
        id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(link) = store.try_row::<Link>(node) else {
            return;
        };
        let href = link.href();
        if is_safe_web_url(href) {
            let scoped = resolve_scoped_href(href, id_scope);
            write_attr("href", &scoped, out);
        }
        let target = link_target_attr(link.target());
        if !target.is_empty() {
            write_attr("target", target, out);
        }
        let rel = link_rel_attr(link.target(), link.rel());
        if !rel.is_empty() {
            write_attr("rel", rel, out);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let Some(link) = store.try_row::<Link>(node) else {
            ctx.remove_attr(node, "href");
            ctx.remove_attr(node, "target");
            ctx.remove_attr(node, "rel");
            return;
        };
        let sync_all = dirty_words == 0 || dirty_words == u32::MAX;
        if sync_all || (dirty_words & HREF_WORD_MASK) != 0 {
            let href = link.href();
            if is_safe_web_url(href) {
                let scoped = resolve_scoped_href(href, ctx.id_scope());
                ctx.set_attr(node, "href", &scoped);
            } else {
                ctx.remove_attr(node, "href");
            }
        }
        if sync_all || (dirty_words & TARGET_REL_WORD_MASK) != 0 {
            let target = link_target_attr(link.target());
            if !target.is_empty() {
                ctx.set_attr(node, "target", target);
            } else {
                ctx.remove_attr(node, "target");
            }
            let rel = link_rel_attr(link.target(), link.rel());
            if !rel.is_empty() {
                ctx.set_attr(node, "rel", rel);
            } else {
                ctx.remove_attr(node, "rel");
            }
        }
    }
}
