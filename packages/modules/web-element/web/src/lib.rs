//! Web DOM & SSR adapter for `nativeview-web-element` (`WebTableSystem`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{
    WebSystemCommitCtx, WebTableCaps, WebTableSystem, is_safe_custom_tag, is_safe_web_attr,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_web_element::{WebElement, WebElementAttrs};

#[cfg(test)]
mod tests;

/// `WebTableSystem` plugin for [`WebElement`] (`nv.web_element`).
#[derive(Debug, Default, Clone, Copy)]
pub struct WebElementWebSystem;

impl WebTableSystem for WebElementWebSystem {
    fn slot(&self) -> TableSlot {
        WebElement::slot()
    }

    fn priority(&self) -> u8 {
        105
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG | WebTableCaps::SSR_ATTRS | WebTableCaps::CLASS_TOKENS | WebTableCaps::STYLE_BY_ROW
    }

    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        let row = store.try_row::<WebElement>(node)?;
        let tag = row.tag();
        is_safe_custom_tag(tag).then_some(tag)
    }

    fn class_tokens<'a>(&self, store: &'a NodeStore, node: NodeId) -> &'a str {
        store.try_row::<WebElement>(node).map_or("", |row| row.classes())
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        let Some(row) = store.try_row::<WebElement>(node) else {
            return;
        };
        let Some(attrs) = store.resource::<WebElementAttrs>(row.attrs()) else {
            return;
        };
        for (k, v) in attrs.iter() {
            if is_safe_web_attr(k, v) {
                write_attr(k, v, out);
            }
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        // A zero mask can be a new definition of the same flat resource. A fresh
        // element must receive its attributes even when only the tag changed.
        if !ctx.is_retagged() && dirty_words != 0 && dirty_words & (1 << WebElement::ATTRS.word()) == 0 {
            return;
        }
        let Some(row) = store.try_row::<WebElement>(node) else {
            return;
        };
        let attrs = store.resource::<WebElementAttrs>(row.attrs());
        if let Some(attrs) = attrs {
            let custom = ctx.resolved_tag(store, node).contains('-');
            for (k, v) in attrs.iter() {
                if !is_safe_web_attr(k, v) {
                    continue;
                }
                if custom {
                    // setAttribute fires attributeChangedCallback even for equal strings.
                    ctx.set_attr_if_changed(node, k, v);
                } else {
                    ctx.set_attr(node, k, v);
                }
            }
        }
        ctx.retain_slot_attrs(node, |existing| {
            attrs.is_some_and(|a| {
                a.iter()
                    .any(|(k, v)| k == existing && is_safe_web_attr(k, v))
            })
        });
    }
}
