//! Browser `wasm32` Direct-FFI provider ([`WebWebView`]) and zero-reload SSR/DOM adapter
//! ([`WebViewWebSystem`]) for `nativeview-webview` (`NV_MOD_WEB_VIEW_SERVICE_ID = 0x001B`).
//!
//! Lives as a thin leaf crate in `packages/modules/webview/web/` so `nativeview-backend-web` has ZERO
//! dependency on `nativeview-webview`. Each surface creates its own [`WebWebView`] and shares its
//! [`WebWebViewRegistry`] with [`WebViewWebSystem`] (`[INV:web-multi-surface-isolation]`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod registry;
mod system;
#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(target_arch = "wasm32")]
pub(crate) use wasm as wasm_impl;

pub use registry::{should_apply_iframe_src, WebWebViewRegistry};
pub use system::{WebViewWebSystem, WEBVIEW_SANDBOX_ATTR};

use std::sync::Arc;

use nativeview_abi::{NvDirectEventSink, NvModStatus, SurfaceToken};
use nativeview_webview::{
    emit_web_view_load_start, validate_message_body, validate_webview_url, WebViewAsyncBackend,
    WebViewBackend, WebViewCapabilities, WebViewConfig, WebViewNavigationState,
};

/// Browser Direct-FFI WebView provider (`Send + Sync`, zero `unsafe impl`), sharing a per-surface
/// [`WebWebViewRegistry`] with [`WebViewWebSystem`].
#[derive(Debug)]
pub struct WebWebView {
    registry: Arc<WebWebViewRegistry>,
}

impl Default for WebWebView {
    fn default() -> Self {
        Self::new()
    }
}

impl WebWebView {
    #[must_use]
    pub fn new() -> Self {
        Self {
            registry: Arc::new(WebWebViewRegistry::new()),
        }
    }

    #[must_use]
    pub fn with_registry(registry: Arc<WebWebViewRegistry>) -> Self {
        Self { registry }
    }

    #[must_use]
    pub fn registry(&self) -> &Arc<WebWebViewRegistry> {
        &self.registry
    }

    /// Creates a [`WebViewWebSystem`] sharing this surface's [`WebWebViewRegistry`].
    #[must_use]
    pub fn table_system(&self) -> WebViewWebSystem {
        WebViewWebSystem::new(Arc::clone(&self.registry))
    }

    /// Binds or clears the Direct-FFI push-event sink (`load_start`, `load_end`, `error`, `message`).
    pub fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
        self.registry.set_event_sink(sink);
    }

    #[must_use]
    pub fn session_count(&self) -> usize {
        self.registry.session_count()
    }

    /// Number of active lazy `window` `"message"` listeners across registries (`0` when idle).
    #[must_use]
    pub fn debug_active_message_listeners() -> usize {
        #[cfg(target_arch = "wasm32")]
        {
            wasm_impl::active_message_listener_count()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            0
        }
    }

    fn navigate_history(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        self.registry.with_session(surface, session_id, |sess| {
            if sess.mounted_node.is_none() {
                return Err(NvModStatus::NotFound);
            }
            // Sandboxed iframes without `allow-same-origin` prohibit parent history traversal.
            Err(NvModStatus::PermissionDenied)
        })
    }
}

impl Drop for WebWebView {
    fn drop(&mut self) {
        self.registry.set_event_sink(None);
        let _ = self.registry.close_all_sessions();
        #[cfg(target_arch = "wasm32")]
        wasm_impl::teardown_registry(self.registry.registry_id());
    }
}

impl WebViewBackend for WebWebView {
    fn capabilities(&self, _surface: SurfaceToken) -> Result<WebViewCapabilities, NvModStatus> {
        Ok(WebViewCapabilities {
            supported: true,
            // Default iframe sandbox (`allow-scripts allow-forms`, no `allow-same-origin`) blocks
            // parent script evaluation and history inspection while allowing cross-origin `postMessage`.
            supports_evaluate_script: false,
            supports_post_message: true,
            supports_history_query: false,
            supports_load_html: true,
            reserved0: 0,
            reserved1: 0,
            reserved2: 0,
        })
    }

    fn create_session(
        &self,
        surface: SurfaceToken,
        config: WebViewConfig,
    ) -> Result<u32, NvModStatus> {
        let (sid, _rec) = self.registry.create_session(surface, config)?;
        #[cfg(target_arch = "wasm32")]
        wasm_impl::on_sessions_changed(&self.registry);
        Ok(sid)
    }

    fn close_session(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        let _ = self.registry.close_session(surface, session_id)?;
        #[cfg(target_arch = "wasm32")]
        {
            wasm_impl::detach_session_iframe(self.registry.registry_id(), session_id);
            wasm_impl::on_sessions_changed(&self.registry);
        }
        Ok(())
    }

    fn navigate(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        url: &str,
    ) -> Result<(), NvModStatus> {
        let valid = validate_webview_url(url).ok_or(NvModStatus::InvalidArg)?;
        let (owner, mounted) = self.registry.with_session_mut(surface, session_id, |sess| {
            sess.desired_url.clear();
            sess.desired_url.push_str(valid);
            sess.desired_srcdoc = None;
            let mounted = sess.mounted_node.is_some();
            if mounted {
                sess.is_loading = true;
                sess.progress_bps = 0;
            }
            Ok((sess.owner_surface, mounted))
        })?;
        if mounted {
            #[cfg(target_arch = "wasm32")]
            wasm_impl::navigate_mounted(self.registry.registry_id(), session_id, valid);
            if !owner.is_null()
                && let Some(sink) = self.registry.event_sink()
            {
                let _ = emit_web_view_load_start(sink, owner, session_id, valid);
            }
        }
        Ok(())
    }

    fn load_html(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        html: &str,
        base_url: Option<String>,
    ) -> Result<(), NvModStatus> {
        let effective_url = match base_url {
            Some(ref b) if !b.is_empty() => {
                validate_webview_url(b)
                    .ok_or(NvModStatus::InvalidArg)?
                    .to_owned()
            }
            _ => "about:blank".to_owned(),
        };
        let (owner, mounted) = self.registry.with_session_mut(surface, session_id, |sess| {
            sess.desired_url = effective_url.clone();
            sess.desired_srcdoc = Some(html.to_owned());
            let mounted = sess.mounted_node.is_some();
            if mounted {
                sess.is_loading = true;
                sess.progress_bps = 0;
            }
            Ok((sess.owner_surface, mounted))
        })?;
        if mounted {
            #[cfg(target_arch = "wasm32")]
            wasm_impl::load_html_mounted(self.registry.registry_id(), session_id, html);
            if !owner.is_null()
                && let Some(sink) = self.registry.event_sink()
            {
                let _ = emit_web_view_load_start(sink, owner, session_id, &effective_url);
            }
        }
        Ok(())
    }

    fn reload(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        let (owner, should_reload, url, srcdoc) =
            self.registry.with_session_mut(surface, session_id, |sess| {
                let should_reload = sess.mounted_node.is_some()
                    && (sess.desired_srcdoc.is_some() || !sess.desired_url.is_empty());
                if should_reload {
                    sess.is_loading = true;
                    sess.progress_bps = 0;
                }
                Ok((
                    sess.owner_surface,
                    should_reload,
                    sess.desired_url.clone(),
                    sess.desired_srcdoc.clone(),
                ))
            })?;
        if should_reload {
            #[cfg(target_arch = "wasm32")]
            wasm_impl::reload_mounted(
                self.registry.registry_id(),
                session_id,
                &url,
                srcdoc.as_deref(),
            );
            #[cfg(not(target_arch = "wasm32"))]
            let _ = srcdoc;
            if !url.is_empty()
                && !owner.is_null()
                && let Some(sink) = self.registry.event_sink()
            {
                let _ = emit_web_view_load_start(sink, owner, session_id, &url);
            }
        }
        Ok(())
    }

    fn stop_loading(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        self.registry.with_session_mut(surface, session_id, |sess| {
            sess.is_loading = false;
            Ok(())
        })
    }

    fn go_back(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        self.navigate_history(surface, session_id)
    }

    fn go_forward(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        self.navigate_history(surface, session_id)
    }

    fn set_allows_back_forward(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        enabled: bool,
    ) -> Result<(), NvModStatus> {
        self.registry.with_session_mut(surface, session_id, |sess| {
            sess.allows_back_forward = enabled;
            Ok(())
        })
    }

    fn navigation_state(
        &self,
        surface: SurfaceToken,
        session_id: u32,
    ) -> Result<WebViewNavigationState, NvModStatus> {
        self.registry
            .with_session(surface, session_id, |sess| Ok(sess.nav_state()))
    }

    fn current_url(
        &self,
        surface: SurfaceToken,
        session_id: u32,
    ) -> Result<String, NvModStatus> {
        self.registry
            .with_session(surface, session_id, |sess| Ok(sess.desired_url.clone()))
    }

    fn post_message(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        message: &str,
    ) -> Result<(), NvModStatus> {
        let msg = validate_message_body(message)?;
        let attached = self
            .registry
            .with_session(surface, session_id, |sess| Ok(sess.mounted_node.is_some()))?;
        if !attached {
            return Err(NvModStatus::NotFound);
        }
        #[cfg(target_arch = "wasm32")]
        {
            wasm_impl::post_message_mounted(self.registry.registry_id(), session_id, msg)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = msg;
            Ok(())
        }
    }

    fn on_surface_teardown(&self, surface: SurfaceToken) {
        let closed = self.registry.close_sessions_for_surface(surface);
        #[cfg(target_arch = "wasm32")]
        {
            for sid in closed {
                wasm_impl::detach_session_iframe(self.registry.registry_id(), sid);
            }
            wasm_impl::on_sessions_changed(&self.registry);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = closed;
    }
}

impl WebViewAsyncBackend for WebWebView {
    fn evaluate_script(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        _script: &str,
        on_done: Box<dyn FnOnce(Result<String, NvModStatus>) + Send>,
    ) -> Option<u64> {
        let status = match self.registry.with_session(surface, session_id, |sess| {
            if sess.mounted_node.is_none() {
                Err(NvModStatus::NotFound)
            } else {
                // Sandboxed iframes (`allow-scripts allow-forms`, no `allow-same-origin`) block
                // cross-origin parent JavaScript evaluation.
                Err(NvModStatus::PermissionDenied)
            }
        }) {
            Ok(()) => Err(NvModStatus::PermissionDenied),
            Err(st) => Err(st),
        };
        on_done(status);
        None
    }
}
