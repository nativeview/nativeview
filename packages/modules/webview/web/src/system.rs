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
use nativeview_webview::{
    validate_webview_url, IframeReferrerPolicy, IframeSandboxFlags, WebView,
};

/// Default iframe sandbox policy — intentionally omits `allow-same-origin` so sandboxed content
/// cannot escape the sandbox on same-origin URLs.
pub const WEBVIEW_SANDBOX_ATTR: &str = "allow-scripts allow-forms";
/// Default iframe `referrerpolicy` attribute value.
pub const WEBVIEW_REFERRER_POLICY_DEFAULT: &str = "no-referrer";
/// HTML `allow` attribute carrying opt-in Permissions-Policy features.
pub const WEBVIEW_ALLOW_ATTR: &str = "allow";
/// DOM attribute mirroring a non-default configured `sandbox` token list for `js/host.js`.
pub const WEBVIEW_SANDBOX_POLICY_ATTR: &str = "data-nv-webview-sandbox";
/// DOM attribute mirroring a non-default configured `referrerpolicy` value for `js/host.js`.
pub const WEBVIEW_REFERRER_POLICY_ATTR: &str = "data-nv-webview-referrerpolicy";
/// DOM attribute opting an `<iframe>` into safe content-height measurement (`"1"`).
pub const WEBVIEW_MEASURE_HEIGHT_ATTR: &str = "data-nv-webview-measure-height";
/// DOM attribute populated by `js/host.js` with the validated measured height in CSS pixels.
pub const WEBVIEW_CONTENT_HEIGHT_ATTR: &str = "data-nv-webview-content-height";
/// Bubbling DOM event dispatched on `<iframe>` elements when measured content height changes.
pub const WEBVIEW_CONTENT_HEIGHT_EVENT: &str = "nvwebviewheight";
/// Bubbling DOM event dispatched on `<iframe>` elements to ask the JS host to (re)bind them.
pub const WEBVIEW_BIND_EVENT: &str = "nvwebview";
/// DOM attribute naming an `<iframe>` element's session id.
pub const WEBVIEW_SESSION_ATTR: &str = "data-nv-webview-session";
/// DOM attribute carrying a validated initial URL for a session-less `<iframe>`.
pub const WEBVIEW_INITIAL_URL_ATTR: &str = "data-nv-webview-initial-url";

const SANDBOX_WORD_BIT: u32 = 1u32 << WebView::SANDBOX.word();
const ALLOW_WORD_BIT: u32 = 1u32 << WebView::ALLOW.word();
const REFERRER_WORD_BIT: u32 = 1u32 << WebView::REFERRER_POLICY.word();
const MEASURE_HEIGHT_WORD_BIT: u32 = 1u32 << WebView::MEASURE_CONTENT_HEIGHT.word();

const BIND_SYNC_WORDS: u32 = (1u32 << WebView::SESSION_ID.word())
    | (1u32 << WebView::INITIAL_URL.word())
    | SANDBOX_WORD_BIT
    | REFERRER_WORD_BIT
    | MEASURE_HEIGHT_WORD_BIT;

const _: () = {
    // Ensure toggling `scrollable` never shares a dirty word with embed-policy or bind words.
    assert!(WebView::SCROLLABLE.word() != WebView::SANDBOX.word());
    assert!(WebView::SCROLLABLE.word() != WebView::ALLOW.word());
    assert!(WebView::SCROLLABLE.word() != WebView::REFERRER_POLICY.word());
    assert!(WebView::SCROLLABLE.word() != WebView::MEASURE_CONTENT_HEIGHT.word());
};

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
        if let Some(row) = store.try_row::<WebView>(node) {
            let sid = row.session_id().0;
            let sandbox_flags = row.sandbox().canonical();
            // Fail closed on session-bound iframes (`sid != 0`): never emit `allow-same-origin`
            // in raw `sandbox` before `host.js` validates the session's `ephemeral` policy.
            let initial_sandbox = if sid != 0 {
                sandbox_flags.without_same_origin()
            } else {
                sandbox_flags
            };
            write_attr("sandbox", &initial_sandbox.to_sandbox_attr(), out);
            if sandbox_flags != IframeSandboxFlags::DEFAULT {
                write_attr(WEBVIEW_SANDBOX_POLICY_ATTR, &sandbox_flags.to_sandbox_attr(), out);
            }

            let referrer = row.referrer_policy();
            write_attr("referrerpolicy", referrer.as_attr(), out);
            if referrer != IframeReferrerPolicy::NoReferrer {
                write_attr(WEBVIEW_REFERRER_POLICY_ATTR, referrer.as_attr(), out);
            }

            let allow_flags = row.allow().canonical();
            if !allow_flags.is_empty() {
                let allow_str = allow_flags.to_allow_attr();
                write_attr(WEBVIEW_ALLOW_ATTR, &allow_str, out);
            }

            if row.measure_content_height() {
                write_attr(WEBVIEW_MEASURE_HEIGHT_ATTR, "1", out);
            }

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
        } else {
            write_attr("sandbox", WEBVIEW_SANDBOX_ATTR, out);
            write_attr("referrerpolicy", WEBVIEW_REFERRER_POLICY_DEFAULT, out);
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
        if let Some(row) = store.try_row::<WebView>(node) {
            let sid = row.session_id().0;
            if sync_all || (dirty_words & SANDBOX_WORD_BIT) != 0 {
                // Apply sandbox policy only on initial mount/full sync or explicit `sandbox`
                // updates so incremental commits (e.g. `scrollable` updates) never overwrite
                // per-session `sandbox` / `credentialless` attributes managed by `js/host.js`.
                // On live sessions (`sid != 0`), fail closed without `allow-same-origin` until
                // `host.js` applies the session overlay on `sync_connected`.
                let sandbox_flags = row.sandbox().canonical();
                let effective = if sid != 0 {
                    sandbox_flags.without_same_origin()
                } else {
                    sandbox_flags
                };
                ctx.set_attr(node, "sandbox", &effective.to_sandbox_attr());
                if sandbox_flags == IframeSandboxFlags::DEFAULT {
                    ctx.remove_attr(node, WEBVIEW_SANDBOX_POLICY_ATTR);
                } else {
                    ctx.set_attr(node, WEBVIEW_SANDBOX_POLICY_ATTR, &sandbox_flags.to_sandbox_attr());
                }
            }
            if sync_all || (dirty_words & REFERRER_WORD_BIT) != 0 {
                let referrer = row.referrer_policy();
                ctx.set_attr(node, "referrerpolicy", referrer.as_attr());
                if referrer == IframeReferrerPolicy::NoReferrer {
                    ctx.remove_attr(node, WEBVIEW_REFERRER_POLICY_ATTR);
                } else {
                    ctx.set_attr(node, WEBVIEW_REFERRER_POLICY_ATTR, referrer.as_attr());
                }
            }
            if sync_all || (dirty_words & ALLOW_WORD_BIT) != 0 {
                let allow_flags = row.allow().canonical();
                if allow_flags.is_empty() {
                    ctx.remove_attr(node, WEBVIEW_ALLOW_ATTR);
                } else {
                    ctx.set_attr(node, WEBVIEW_ALLOW_ATTR, &allow_flags.to_allow_attr());
                }
            }
            if sync_all || (dirty_words & MEASURE_HEIGHT_WORD_BIT) != 0 {
                if row.measure_content_height() {
                    ctx.set_attr(node, WEBVIEW_MEASURE_HEIGHT_ATTR, "1");
                } else {
                    ctx.remove_attr(node, WEBVIEW_MEASURE_HEIGHT_ATTR);
                    ctx.remove_attr(node, WEBVIEW_CONTENT_HEIGHT_ATTR);
                }
            }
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
            // only on initial commit or when bind/embed-policy fields changed.
            if sync_all || (dirty_words & BIND_SYNC_WORDS) != 0 {
                ctx.request_connected_sync(node);
            }
        } else if sync_all {
            ctx.set_attr(node, "sandbox", WEBVIEW_SANDBOX_ATTR);
            ctx.set_attr(node, "referrerpolicy", WEBVIEW_REFERRER_POLICY_DEFAULT);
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
