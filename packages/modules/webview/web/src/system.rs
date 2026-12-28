//! Zero-state SSR-bootstrap & zero-reload hydration `WebTableSystem` for [`WebView`] (`nv.web_view`).
//!
//! - `write_ssr_attrs` emits `sandbox="allow-scripts allow-forms"`, `referrerpolicy="no-referrer"`,
//!   and validated `src` strictly from `initial_url` when `session_id == 0`.
//! - `commit_node` NEVER writes `src` (zero-reload hydration); it writes `data-nv-webview-session`
//!   (or validated `data-nv-webview-initial-url` when `session_id == 0`) and queues Step-6
//!   `sync_connected`.
//! - `sync_connected` / `sync_retagged_element` dispatches bubbling [`WEBVIEW_BIND_EVENT`] so
//!   `js/host.js` binds the live `HTMLIFrameElement` and adopts matching SSR `src` without reload.

use nativeview_abi::format_u32_ascii;
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{
    WebBackend, WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_webview::{validate_webview_url, WebView};

/// Default iframe sandbox policy — intentionally omits `allow-same-origin` so sandboxed content
/// cannot escape the sandbox on same-origin URLs.
pub const WEBVIEW_SANDBOX_ATTR: &str = "allow-scripts allow-forms";
/// Bubbling DOM event dispatched on `<iframe>` elements to ask the JS host to (re)bind them.
pub const WEBVIEW_BIND_EVENT: &str = "nvwebview";
/// DOM attribute naming an `<iframe>` element's session id.
pub const WEBVIEW_SESSION_ATTR: &str = "data-nv-webview-session";
/// DOM attribute carrying a validated initial URL for a session-less `<iframe>`.
pub const WEBVIEW_INITIAL_URL_ATTR: &str = "data-nv-webview-initial-url";

const BIND_SYNC_WORDS: u32 =
    (1u32 << WebView::SESSION_ID.word()) | (1u32 << WebView::INITIAL_URL.word());

/// Zero-state `WebTableSystem` plugin for [`WebView`] (`nv.web_view`).
#[derive(Debug, Default, Clone, Copy)]
pub struct WebViewWebSystem;

/// Registers [`WebViewWebSystem`] into a [`WebTableRegistry`].
#[inline]
pub fn register_webview_web_tables(registry: &mut WebTableRegistry) {
    registry.register(WebViewWebSystem);
}

/// Installs [`WebViewWebSystem`] on a [`WebBackend`].
#[inline]
pub fn install_webview_web(backend: &mut WebBackend) {
    backend.register_table_system(WebViewWebSystem);
}

impl WebViewWebSystem {
    #[must_use]
    #[inline]
    pub const fn new() -> Self {
        Self
    }

    #[cfg(target_arch = "wasm32")]
    fn request_bind(el: &web_sys::Element) {
        let init = web_sys::EventInit::new();
        init.set_bubbles(true);
        if let Ok(event) = web_sys::Event::new_with_event_init_dict(WEBVIEW_BIND_EVENT, &init) {
            let _ = el.dispatch_event(&event);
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
        WebTableCaps::TAG | WebTableCaps::SSR_ATTRS
    }

    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("iframe")
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        write_attr("sandbox", WEBVIEW_SANDBOX_ATTR, out);
        write_attr("referrerpolicy", "no-referrer", out);
        if let Some(row) = store.try_row::<WebView>(node) {
            let sid = row.session_id().0;
            if sid == 0 {
                if let Some(valid) = validate_webview_url(row.initial_url()) {
                    write_attr("src", valid, out);
                }
            } else {
                let mut buf = [0u8; 10];
                write_attr(WEBVIEW_SESSION_ATTR, format_u32_ascii(sid, &mut buf), out);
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
        dirty_words: u32,
    ) {
        let sync_all = dirty_words == 0 || dirty_words == u32::MAX;
        if sync_all {
            // Apply safe default sandbox/referrerpolicy only on initial mount/full sync so
            // incremental commits (e.g. `scrollable` updates) never overwrite per-session
            // `sandbox` / `credentialless` attributes managed by `js/host.js`.
            ctx.set_attr(node, "sandbox", WEBVIEW_SANDBOX_ATTR);
            ctx.set_attr(node, "referrerpolicy", "no-referrer");
        }
        if let Some(row) = store.try_row::<WebView>(node) {
            let sid = row.session_id().0;
            if sid == 0 {
                ctx.remove_attr(node, WEBVIEW_SESSION_ATTR);
                if let Some(valid) = validate_webview_url(row.initial_url()) {
                    ctx.set_attr(node, WEBVIEW_INITIAL_URL_ATTR, valid);
                } else {
                    ctx.remove_attr(node, WEBVIEW_INITIAL_URL_ATTR);
                }
            } else {
                let mut buf = [0u8; 10];
                ctx.set_attr(node, WEBVIEW_SESSION_ATTR, format_u32_ascii(sid, &mut buf));
                ctx.remove_attr(node, WEBVIEW_INITIAL_URL_ATTR);
            }
            if row.scrollable() {
                ctx.remove_attr(node, "scrolling");
            } else {
                ctx.set_attr(node, "scrolling", "no");
            }
            // Note: `commit_node` NEVER calls `ctx.set_attr(node, "src", ...)` so SSR-hydrated
            // iframes are never reloaded; Step 6 `sync_connected` dispatches `WEBVIEW_BIND_EVENT`
            // only on initial commit or when `session_id` / `initial_url` changed.
            if sync_all || (dirty_words & BIND_SYNC_WORDS) != 0 {
                ctx.request_connected_sync(node);
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, _store: &NodeStore, _node: NodeId, _tag: &str, el: &web_sys::Element) {
        Self::request_bind(el);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, _store: &NodeStore, _node: NodeId, el: &web_sys::Element) {
        Self::request_bind(el);
    }
}
