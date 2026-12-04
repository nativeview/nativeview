//! SSR-bootstrap & zero-reload hydration `WebTableSystem` for [`WebView`] (`nv.web_view`).
//!
//! - `write_ssr_attrs` emits `sandbox="allow-scripts allow-forms"`, `referrerpolicy="no-referrer"`,
//!   and validated `src` strictly from `initial_url` when `session_id == 0`.
//! - `commit_node` NEVER writes `src` (zero-reload hydration); it queues Step-6 `sync_connected`.
//! - `sync_connected` binds the live `HTMLIFrameElement` to `session_id` and adopts any existing
//!   matching `src` without reloading.
//! - All control-plane actions live on Direct-FFI `0x001B`.

use std::sync::Arc;

use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_webview::{validate_webview_url, WebView};

use crate::registry::WebWebViewRegistry;

/// Default iframe sandbox policy — intentionally omits `allow-same-origin` so sandboxed content
/// cannot escape the sandbox on same-origin URLs.
pub const WEBVIEW_SANDBOX_ATTR: &str = "allow-scripts allow-forms";

/// Stack-formats a decimal `u32` without heap allocation.
#[inline]
fn format_u32_ascii(mut v: u32, buf: &mut [u8; 10]) -> &str {
    if v == 0 {
        buf[9] = b'0';
        return core::str::from_utf8(&buf[9..]).unwrap_or("0");
    }
    let mut pos = buf.len();
    while v > 0 {
        pos -= 1;
        buf[pos] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    core::str::from_utf8(&buf[pos..]).unwrap_or("0")
}

/// `WebTableSystem` plugin for [`WebView`] (`nv.web_view`), sharing a per-surface
/// [`WebWebViewRegistry`] with [`crate::WebWebView`].
#[derive(Debug, Clone)]
pub struct WebViewWebSystem {
    registry: Arc<WebWebViewRegistry>,
}

impl Default for WebViewWebSystem {
    fn default() -> Self {
        Self::new(Arc::new(WebWebViewRegistry::new()))
    }
}

impl WebViewWebSystem {
    #[must_use]
    pub fn new(registry: Arc<WebWebViewRegistry>) -> Self {
        Self { registry }
    }

    #[must_use]
    pub fn registry(&self) -> &Arc<WebWebViewRegistry> {
        &self.registry
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_dom_element(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        let Some(row) = store.try_row::<WebView>(node) else {
            return;
        };
        let sid = row.session_id();
        if let Some(prev_sid) = self.registry.detach_node_if_other(node, sid) {
            crate::wasm_impl::detach_session_iframe(self.registry.registry_id(), prev_sid);
        }
        if sid == 0 {
            if let Some(valid) = validate_webview_url(row.initial_url()) {
                let existing = el.get_attribute("src");
                if crate::registry::should_apply_iframe_src(existing.as_deref(), valid) {
                    let _ = el.set_attribute("src", valid);
                }
            }
            return;
        }
        if let Some((desired_url, desired_srcdoc)) = self.registry.attach_node(node, sid) {
            crate::wasm_impl::sync_iframe(
                &self.registry,
                sid,
                el,
                &desired_url,
                desired_srcdoc.as_deref(),
            );
        }
    }
}

impl WebTableSystem for WebViewWebSystem {
    fn slot(&self) -> TableSlot {
        WebView::slot()
    }

    fn priority(&self) -> u8 {
        110
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG | WebTableCaps::SSR_ATTRS | WebTableCaps::REMOVE_NODE
    }

    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("iframe")
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        write_attr("sandbox", WEBVIEW_SANDBOX_ATTR, out);
        write_attr("referrerpolicy", "no-referrer", out);
        if let Some(row) = store.try_row::<WebView>(node) {
            let sid = row.session_id();
            if sid == 0 {
                if let Some(valid) = validate_webview_url(row.initial_url()) {
                    write_attr("src", valid, out);
                }
            } else {
                let mut buf = [0u8; 10];
                write_attr("data-nv-webview-session", format_u32_ascii(sid, &mut buf), out);
            }
            if !row.scrollable() {
                write_attr("scrolling", "no", out);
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
        ctx.set_attr(node, "sandbox", WEBVIEW_SANDBOX_ATTR);
        ctx.set_attr(node, "referrerpolicy", "no-referrer");
        if let Some(row) = store.try_row::<WebView>(node) {
            let sid = row.session_id();
            if sid == 0 {
                ctx.remove_attr(node, "data-nv-webview-session");
            } else {
                let mut buf = [0u8; 10];
                ctx.set_attr(
                    node,
                    "data-nv-webview-session",
                    format_u32_ascii(sid, &mut buf),
                );
            }
            if row.scrollable() {
                ctx.remove_attr(node, "scrolling");
            } else {
                ctx.set_attr(node, "scrolling", "no");
            }
            // Note: `commit_node` NEVER calls `ctx.set_attr(node, "src", ...)` so SSR-hydrated
            // iframes are never reloaded; Step 6 `sync_connected` adopts or applies `src`.
            ctx.request_connected_sync(node);
        }
    }

    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        if let Some(sid) = self.registry.detach_node(node) {
            #[cfg(target_arch = "wasm32")]
            crate::wasm_impl::detach_session_iframe(self.registry.registry_id(), sid);
            #[cfg(not(target_arch = "wasm32"))]
            let _ = sid;
        }
    }

    fn reset(&self) {
        let sids = self.registry.detach_all_nodes();
        #[cfg(target_arch = "wasm32")]
        for sid in sids {
            crate::wasm_impl::detach_session_iframe(self.registry.registry_id(), sid);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = sids;
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        self.sync_dom_element(store, node, el);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        self.sync_dom_element(store, node, el);
    }
}
