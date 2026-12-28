//! Web DOM and Streaming SSR [`WebTableSystem`] plugins for
//! [`nativeview-web-html`](https://docs.rs/nativeview-web-html) in
//! [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-web-html-web` registers uniform live-DOM (`commit_node`) and SSR (`write_ssr_*`)
//! adapters onto [`WebTableRegistry`] for every `nativeview-web-html` table—including `<dialog>` /
//! `[popover]` top-layer management, `<form>` submission delegation, `<th>`/`<td>` attributes,
//! `data-*` attributes, trusted raw HTML fragments, and Declarative Shadow DOM streaming slots—with
//! zero special-casing inside `nativeview-backend-web`.
//!
//! ![Native View Engine Fullstack Flow](https://nativeview.org/assets/docs/fullstack-flow.svg)
//!
//! ## Quick Start
//!
//! Install every HTML5 and streaming SSR plugin onto a [`WebTableRegistry`] with one call to
//! [`register_web_html_systems`]:
//!
//! ```rust
//! use nativeview_backend_web::WebStoreRenderer;
//! use nativeview_engine::StoreBackend;
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//! use nativeview_web_html::{HtmlSemantics, SemanticElement};
//! use nativeview_web_html_web::register_web_html_systems;
//!
//! let mut store = NodeStore::new();
//! let mut changes = ChangeSet::default();
//! let mut tx = store.tx();
//! let nav = tx.create();
//! tx.set_children(NodeId::ROOT, &[nav]);
//! tx.edit::<HtmlSemantics>(nav).element(Some(SemanticElement::Nav));
//! tx.commit_into(&mut changes);
//!
//! let mut renderer = WebStoreRenderer::new();
//! register_web_html_systems(renderer.registry_mut());
//! renderer.commit(&store, &changes).expect("commit");
//! assert_eq!(renderer.realized(nav).unwrap().tag, "nav");
//! ```
//!
//! ## Key Types & Functions
//!
//! - [`register_web_html_systems`] — installs all 9 HTML5, overlay & streaming plugins onto a [`WebTableRegistry`].
//! - [`WebHtmlWebSystem`] — renders trusted [`WebHtml`] fragments and wrapper tags.
//! - [`HtmlSemanticsWebSystem`] — maps semantic tags, `<dialog>`/`<details>` `open`, `[popover]`
//!   top-layer state, and emulated outside-press light dismiss.
//! - [`PlainOverlayWebSystem`] — routes close requests (`Escape`, Android back) to `Overlay` rows
//!   on plain elements and to every overlay the browser does not watch (`CloseWatcher`).
//! - [`HtmlFormWebSystem`] & [`HtmlFormControlWebSystem`] — `<form>` and submit-control attributes
//!   plus lazy `submit` delegation.
//! - [`HtmlInvokerWebSystem`], [`HtmlTableCellWebSystem`], [`HtmlDataAttrsWebSystem`], and
//!   [`StreamBoundaryWebSystem`] — invoker commands, table cells, `data-*` pairs, and SSR slots.
//! - [`ClientRect`] — viewport border-box geometry helper for overlay hit-testing.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
mod close_watch;
mod form;
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
mod history_guard;
mod overlay;
mod plain_overlay;
mod semantics;
mod stream_boundary;
mod table_cell;
#[cfg(target_arch = "wasm32")]
mod toast_portal;
#[cfg(target_arch = "wasm32")]
mod top_layer;

pub use form::HtmlFormWebSystem;
pub use overlay::ClientRect;
#[cfg(target_arch = "wasm32")]
pub use overlay::emulated_light_dismiss_count;
use nativeview_backend_web::html::write_attr as push_attr;
use nativeview_backend_web::{
    is_safe_custom_tag, is_safe_web_attr, is_safe_web_url, WebSystemCommitCtx, WebTableCaps,
    WebTableRegistry, WebTableSystem,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_web_html::{
    DataAttrList, HtmlDataAttrs, HtmlFormControl, HtmlInvoker, WebHtml,
};
pub use plain_overlay::PlainOverlayWebSystem;
pub use semantics::HtmlSemanticsWebSystem;
pub use stream_boundary::StreamBoundaryWebSystem;
pub use table_cell::HtmlTableCellWebSystem;

/// Registers every `nativeview-web-html` live + SSR plugin onto `registry`.
///
/// # Examples
///
/// ```rust
/// use nativeview_backend_web::WebTableRegistry;
/// use nativeview_web_html_web::register_web_html_systems;
///
/// let mut registry = WebTableRegistry::new();
/// register_web_html_systems(&mut registry);
/// ```
pub fn register_web_html_systems(registry: &mut WebTableRegistry) {
    registry
        .register(WebHtmlWebSystem)
        .register(HtmlSemanticsWebSystem)
        .register(PlainOverlayWebSystem)
        .register(HtmlInvokerWebSystem)
        .register(HtmlFormWebSystem)
        .register(HtmlFormControlWebSystem)
        .register(HtmlTableCellWebSystem)
        .register(StreamBoundaryWebSystem)
        .register(HtmlDataAttrsWebSystem);
}

/// `WebTableSystem` plugin for [`WebHtml`] (`nv.web_html`).
///
/// # Security Contract
///
/// [`WebHtml::html`] is an explicit trusted-HTML escape hatch (analogous to `dangerouslySetInnerHTML`).
/// Its bytes are emitted verbatim into SSR output and `Element::set_inner_html`. Callers MUST only
/// pass static/author-controlled markup or HTML sanitized by an allow-list sanitizer before writing
/// into `WebHtml::html`.
#[derive(Debug, Default, Clone, Copy)]
pub struct WebHtmlWebSystem;

impl WebTableSystem for WebHtmlWebSystem {
    fn slot(&self) -> TableSlot {
        WebHtml::slot()
    }

    fn priority(&self) -> u8 {
        105
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG | WebTableCaps::SSR_INNER
    }

    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        let row = store.try_row::<WebHtml>(node)?;
        let tag = row.tag();
        if !tag.is_empty() && is_safe_custom_tag(tag) {
            Some(tag)
        } else {
            Some("div")
        }
    }

    fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) -> bool {
        let Some(row) = store.try_row::<WebHtml>(node) else {
            return false;
        };
        out.push_str(row.html());
        true
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        if let Some(row) = store.try_row::<WebHtml>(node) {
            ctx.set_inner_html(node, row.html().to_owned());
        }
    }
}

/// `WebTableSystem` plugin for [`HtmlInvoker`] (`nv.html.invoker`).
#[derive(Debug, Default, Clone, Copy)]
pub struct HtmlInvokerWebSystem;

impl WebTableSystem for HtmlInvokerWebSystem {
    fn slot(&self) -> TableSlot {
        HtmlInvoker::slot()
    }

    fn priority(&self) -> u8 {
        40
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::SSR_ATTRS
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        let Some(row) = store.try_row::<HtmlInvoker>(node) else {
            return;
        };
        let pt = row.popover_target();
        if !pt.is_empty() {
            push_attr("popovertarget", pt, out);
        }
        let cf = row.command_for();
        if !cf.is_empty() {
            push_attr("commandfor", cf, out);
        }
        let cmd = row.command();
        if !cmd.is_empty() {
            push_attr("command", cmd, out);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<HtmlInvoker>(node) else {
            return;
        };
        for (name, val) in [
            ("popovertarget", row.popover_target()),
            ("commandfor", row.command_for()),
            ("command", row.command()),
        ] {
            if !val.is_empty() {
                ctx.set_attr(node, name, val);
            } else {
                ctx.remove_attr(node, name);
            }
        }
    }
}

/// `WebTableSystem` plugin for [`HtmlFormControl`] (`nv.html.form_control`).
#[derive(Debug, Default, Clone, Copy)]
pub struct HtmlFormControlWebSystem;

impl WebTableSystem for HtmlFormControlWebSystem {
    fn slot(&self) -> TableSlot {
        HtmlFormControl::slot()
    }

    fn priority(&self) -> u8 {
        40
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::SSR_ATTRS
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        let Some(row) = store.try_row::<HtmlFormControl>(node) else {
            return;
        };
        let name = row.name();
        if !name.is_empty() {
            push_attr("name", name, out);
        }
        let form = row.form();
        if !form.is_empty() {
            push_attr("form", form, out);
        }
        let val = row.value();
        if !val.is_empty() {
            push_attr("value", val, out);
        }
        let fa = row.form_action();
        if !fa.is_empty() && is_safe_web_url(fa) {
            push_attr("formaction", fa, out);
        }
        if let Some(bt) = row.button_type() {
            push_attr("type", bt.as_html_attr(), out);
        }
        if let Some(fm) = row.form_method() {
            push_attr("formmethod", fm.as_html_attr(), out);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<HtmlFormControl>(node) else {
            return;
        };
        for (attr, val) in [
            ("name", row.name()),
            ("form", row.form()),
            ("value", row.value()),
        ] {
            if !val.is_empty() {
                ctx.set_attr(node, attr, val);
            } else {
                ctx.remove_attr(node, attr);
            }
        }
        let fa = row.form_action();
        if !fa.is_empty() && is_safe_web_url(fa) {
            ctx.set_attr(node, "formaction", fa);
        } else {
            ctx.remove_attr(node, "formaction");
        }
        if let Some(bt) = row.button_type() {
            ctx.set_attr(node, "type", bt.as_html_attr());
        } else {
            ctx.remove_attr(node, "type");
        }
        if let Some(fm) = row.form_method() {
            ctx.set_attr(node, "formmethod", fm.as_html_attr());
        } else {
            ctx.remove_attr(node, "formmethod");
        }
    }
}

/// `WebTableSystem` plugin for [`HtmlDataAttrs`] (`nv.html.data_attrs`).
#[derive(Debug, Default, Clone, Copy)]
pub struct HtmlDataAttrsWebSystem;

impl WebTableSystem for HtmlDataAttrsWebSystem {
    fn slot(&self) -> TableSlot {
        HtmlDataAttrs::slot()
    }

    fn priority(&self) -> u8 {
        30
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::SSR_ATTRS
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        let Some(row) = store.try_row::<HtmlDataAttrs>(node) else {
            return;
        };
        let Some(list) = store.resource::<DataAttrList>(row.entries()) else {
            return;
        };
        for (k, v) in list.iter() {
            let full: std::borrow::Cow<'_, str> = if k.starts_with("data-") {
                std::borrow::Cow::Borrowed(k)
            } else {
                std::borrow::Cow::Owned(format!("data-{k}"))
            };
            if is_safe_web_attr(&full, v) {
                push_attr(&full, v, out);
            }
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<HtmlDataAttrs>(node) else {
            return;
        };
        let list = store.resource::<DataAttrList>(row.entries());
        if let Some(list) = list {
            for (k, v) in list.iter() {
                let full: std::borrow::Cow<'_, str> = if k.starts_with("data-") {
                    std::borrow::Cow::Borrowed(k)
                } else {
                    std::borrow::Cow::Owned(format!("data-{k}"))
                };
                if is_safe_web_attr(&full, v) {
                    ctx.set_attr(node, &full, v);
                }
            }
        }
        ctx.retain_slot_attrs(node, |existing| {
            list.is_some_and(|l| {
                l.iter().any(|(k, v)| {
                    let matches_name = if k.starts_with("data-") {
                        k == existing
                    } else {
                        existing
                            .strip_prefix("data-")
                            .is_some_and(|rest| rest == k)
                    };
                    matches_name && is_safe_web_attr(existing, v)
                })
            })
        });
    }
}

#[cfg(test)]
mod tests;
