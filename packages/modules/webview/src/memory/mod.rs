//! Deterministic in-memory WebView control-plane backend for unit tests, SSR, and headless hosts.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use nativeview_abi::{lock_unpoison, NvDirectEventSink, NvModStatus, SurfaceToken};

use crate::policy::{
    clamp_message_body, validate_data_partition, validate_message_body, validate_webview_url,
};
use crate::spec::{
    emit_web_view_error, emit_web_view_load_end, emit_web_view_load_start, emit_web_view_message,
    WebViewAsyncBackend, WebViewBackend, WebViewCapabilities, WebViewConfig,
    WebViewNavigationState,
};

mod session;

pub use self::session::{MemoryWebViewSessionSnapshot, WebViewHistoryIndex, WebViewSessionId};
use self::session::MemorySession;

/// Optional deterministic script evaluator hook for [`MemoryWebView`].
pub type MemoryScriptEvaluator =
    Arc<dyn Fn(u32, &str) -> Result<String, NvModStatus> + Send + Sync>;

struct MemoryWebViewState {
    capabilities: WebViewCapabilities,
    sessions: BTreeMap<u32, MemorySession>,
    event_sink: Option<NvDirectEventSink>,
    next_session_id: u32,
    script_evaluator: Option<MemoryScriptEvaluator>,
}

/// Deterministic in-memory implementation of [`WebViewBackend`] and [`WebViewAsyncBackend`].
pub struct MemoryWebView {
    state: Mutex<MemoryWebViewState>,
}

impl Default for MemoryWebView {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryWebView {
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Mutex::new(MemoryWebViewState {
                capabilities: WebViewCapabilities {
                    supported: true,
                    supports_evaluate_script: true,
                    supports_post_message: true,
                    supports_history_query: true,
                    supports_load_html: true,
                    reserved0: 0,
                    reserved1: 0,
                    reserved2: 0,
                },
                sessions: BTreeMap::new(),
                event_sink: None,
                next_session_id: 1,
                script_evaluator: None,
            }),
        }
    }

    /// Attaches or clears the Direct-FFI push-event sink for `load_start`, `load_end`, `error`,
    /// and `message` events.
    pub fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
        lock_unpoison(&self.state).event_sink = sink;
    }

    /// Installs a deterministic custom script evaluator for `evaluate_script` calls.
    pub fn set_script_evaluator(&self, evaluator: Option<MemoryScriptEvaluator>) {
        lock_unpoison(&self.state).script_evaluator = evaluator;
    }

    /// Marks whether `session_id` is currently attached to a live presentation node.
    pub fn set_attached(&self, session_id: u32, attached: bool) -> Result<(), NvModStatus> {
        let mut st = lock_unpoison(&self.state);
        let sess = st.sessions.get_mut(&session_id).ok_or(NvModStatus::NotFound)?;
        sess.attached = attached;
        Ok(())
    }

    #[must_use]
    pub fn session_count(&self) -> usize {
        lock_unpoison(&self.state).sessions.len()
    }

    #[must_use]
    pub fn session_snapshot(&self, session_id: u32) -> Option<MemoryWebViewSessionSnapshot> {
        lock_unpoison(&self.state)
            .sessions
            .get(&session_id)
            .map(|s| s.snapshot(session_id))
    }

    /// Simulates an inbound page `window.webkit.messageHandlers.nv.postMessage(...)` event,
    /// bounding the payload to [`crate::MAX_MESSAGE_BYTES`] and emitting to `session.owner_surface`.
    pub fn emit_page_message(&self, session_id: u32, body: &str) -> Result<(), NvModStatus> {
        let (owner, sink) = {
            let st = lock_unpoison(&self.state);
            let sess = st.sessions.get(&session_id).ok_or(NvModStatus::NotFound)?;
            (sess.owner_surface, st.event_sink)
        };
        if !owner.is_null() && let Some(sink) = sink {
            let _ = emit_web_view_message(sink, owner, session_id, clamp_message_body(body));
        }
        Ok(())
    }

    /// Simulates an asynchronous navigation or load error emitted to `session.owner_surface`.
    pub fn emit_navigation_error(
        &self,
        session_id: u32,
        code: i32,
        message: &str,
    ) -> Result<(), NvModStatus> {
        let (owner, sink) = {
            let mut st = lock_unpoison(&self.state);
            let sess = st.sessions.get_mut(&session_id).ok_or(NvModStatus::NotFound)?;
            sess.is_loading = false;
            (sess.owner_surface, st.event_sink)
        };
        if !owner.is_null() && let Some(sink) = sink {
            let _ = emit_web_view_error(sink, owner, session_id, code, message);
        }
        Ok(())
    }

    fn alloc_session_id(st: &mut MemoryWebViewState) -> u32 {
        loop {
            let id = st.next_session_id;
            st.next_session_id = if id == u32::MAX { 1 } else { id + 1 };
            if id != 0 && !st.sessions.contains_key(&id) {
                return id;
            }
        }
    }

    fn emit_load_cycle(
        sink: Option<NvDirectEventSink>,
        owner: SurfaceToken,
        session_id: u32,
        url: &str,
        can_go_back: bool,
        can_go_forward: bool,
    ) {
        if !owner.is_null() && let Some(sink) = sink {
            let _ = emit_web_view_load_start(sink, owner, session_id, url);
            let _ = emit_web_view_load_end(
                sink,
                owner,
                session_id,
                url,
                can_go_back,
                can_go_forward,
            );
        }
    }

    #[inline]
    fn with_session<R>(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        f: impl FnOnce(&MemorySession) -> R,
    ) -> Result<R, NvModStatus> {
        let st = lock_unpoison(&self.state);
        let sess = st
            .sessions
            .get(&session_id)
            .filter(|s| s.matches_caller(surface))
            .ok_or(NvModStatus::NotFound)?;
        Ok(f(sess))
    }

    #[inline]
    fn with_session_mut<R>(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        f: impl FnOnce(&mut MemorySession) -> Result<R, NvModStatus>,
    ) -> Result<R, NvModStatus> {
        let mut st = lock_unpoison(&self.state);
        let sess = st
            .sessions
            .get_mut(&session_id)
            .filter(|s| s.matches_caller(surface))
            .ok_or(NvModStatus::NotFound)?;
        f(sess)
    }

    fn step_history(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        forward: bool,
    ) -> Result<(), NvModStatus> {
        let emit = {
            let mut st = lock_unpoison(&self.state);
            let event_sink = st.event_sink;
            let sess = st
                .sessions
                .get_mut(&session_id)
                .filter(|s| s.matches_caller(surface))
                .ok_or(NvModStatus::NotFound)?;
            if !sess.allows_back_forward {
                return Err(NvModStatus::PermissionDenied);
            }
            let moved = if forward {
                if sess.history_index + 1 < sess.history.len() {
                    sess.history_index += 1;
                    true
                } else {
                    false
                }
            } else if sess.history_index > 0 {
                sess.history_index -= 1;
                true
            } else {
                false
            };
            moved.then(|| {
                (
                    sess.owner_surface,
                    sess.current_url().to_owned(),
                    sess.can_go_back(),
                    sess.can_go_forward(),
                    event_sink,
                )
            })
        };
        if let Some((owner, url, can_back, can_fwd, sink)) = emit {
            Self::emit_load_cycle(sink, owner, session_id, &url, can_back, can_fwd);
        }
        Ok(())
    }
}

impl WebViewBackend for MemoryWebView {
    fn capabilities(&self, _surface: SurfaceToken) -> Result<WebViewCapabilities, NvModStatus> {
        Ok(lock_unpoison(&self.state).capabilities)
    }

    fn create_session(
        &self,
        surface: SurfaceToken,
        config: WebViewConfig,
    ) -> Result<u32, NvModStatus> {
        let initial_url = if config.initial_url.is_empty() {
            None
        } else {
            let valid = validate_webview_url(&config.initial_url).ok_or(NvModStatus::InvalidArg)?;
            Some(valid.to_owned())
        };
        let data_partition = match config.data_partition {
            Some(ref p) => Some(validate_data_partition(p).ok_or(NvModStatus::InvalidArg)?.to_owned()),
            None => None,
        };
        let owner_surface = surface.canonicalize();
        let (id, emit_url, sink) = {
            let mut st = lock_unpoison(&self.state);
            let id = Self::alloc_session_id(&mut st);
            let mut history = Vec::new();
            let progress_bps = if let Some(ref u) = initial_url {
                history.push(u.clone());
                10_000
            } else {
                0
            };
            st.sessions.insert(
                id,
                MemorySession {
                    owner_surface,
                    history,
                    history_index: 0,
                    html: None,
                    base_url: None,
                    allows_back_forward: config.allows_back_forward,
                    javascript_enabled: config.javascript_enabled,
                    user_agent: config.user_agent,
                    data_partition,
                    ephemeral: config.ephemeral,
                    progress_bps,
                    is_loading: false,
                    attached: false,
                    posted_messages: Vec::new(),
                    evaluated_scripts: Vec::new(),
                },
            );
            (id, initial_url, st.event_sink)
        };
        if let Some(url) = emit_url {
            Self::emit_load_cycle(sink, owner_surface, id, &url, false, false);
        }
        Ok(id)
    }

    fn close_session(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        let mut st = lock_unpoison(&self.state);
        let matches = st
            .sessions
            .get(&session_id)
            .is_some_and(|s| s.matches_caller(surface));
        if !matches {
            return Err(NvModStatus::NotFound);
        }
        let _ = st.sessions.remove(&session_id);
        Ok(())
    }

    fn navigate(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        url: &str,
    ) -> Result<(), NvModStatus> {
        let valid = validate_webview_url(url).ok_or(NvModStatus::InvalidArg)?;
        let (owner, can_back, can_fwd, sink) = {
            let mut st = lock_unpoison(&self.state);
            let sess = st
                .sessions
                .get_mut(&session_id)
                .filter(|s| s.matches_caller(surface))
                .ok_or(NvModStatus::NotFound)?;
            if !sess.history.is_empty() {
                sess.history.truncate(sess.history_index + 1);
            }
            sess.history.push(valid.to_owned());
            sess.history_index = sess.history.len() - 1;
            sess.html = None;
            sess.base_url = None;
            sess.progress_bps = 10_000;
            sess.is_loading = false;
            (
                sess.owner_surface,
                sess.can_go_back(),
                sess.can_go_forward(),
                st.event_sink,
            )
        };
        Self::emit_load_cycle(sink, owner, session_id, valid, can_back, can_fwd);
        Ok(())
    }

    fn load_html(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        html: &str,
        base_url: Option<String>,
    ) -> Result<(), NvModStatus> {
        let normalized_base = match base_url {
            Some(ref b) if !b.is_empty() => {
                Some(validate_webview_url(b).ok_or(NvModStatus::InvalidArg)?.to_owned())
            }
            _ => None,
        };
        let effective_url = normalized_base
            .clone()
            .unwrap_or_else(|| "about:blank".to_owned());
        let (owner, can_back, can_fwd, sink) = {
            let mut st = lock_unpoison(&self.state);
            let sess = st
                .sessions
                .get_mut(&session_id)
                .filter(|s| s.matches_caller(surface))
                .ok_or(NvModStatus::NotFound)?;
            if !sess.history.is_empty() {
                sess.history.truncate(sess.history_index + 1);
            }
            sess.history.push(effective_url.clone());
            sess.history_index = sess.history.len() - 1;
            sess.html = Some(html.to_owned());
            sess.base_url = normalized_base;
            sess.progress_bps = 10_000;
            sess.is_loading = false;
            (
                sess.owner_surface,
                sess.can_go_back(),
                sess.can_go_forward(),
                st.event_sink,
            )
        };
        Self::emit_load_cycle(sink, owner, session_id, &effective_url, can_back, can_fwd);
        Ok(())
    }

    fn reload(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        let (owner, url, can_back, can_fwd, sink) = {
            let mut st = lock_unpoison(&self.state);
            let sess = st
                .sessions
                .get_mut(&session_id)
                .filter(|s| s.matches_caller(surface))
                .ok_or(NvModStatus::NotFound)?;
            sess.progress_bps = 10_000;
            sess.is_loading = false;
            (
                sess.owner_surface,
                sess.current_url().to_owned(),
                sess.can_go_back(),
                sess.can_go_forward(),
                st.event_sink,
            )
        };
        if !url.is_empty() {
            Self::emit_load_cycle(sink, owner, session_id, &url, can_back, can_fwd);
        }
        Ok(())
    }

    fn stop_loading(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        self.with_session_mut(surface, session_id, |sess| {
            sess.is_loading = false;
            Ok(())
        })
    }

    fn go_back(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        self.step_history(surface, session_id, false)
    }

    fn go_forward(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        self.step_history(surface, session_id, true)
    }

    fn set_allows_back_forward(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        enabled: bool,
    ) -> Result<(), NvModStatus> {
        self.with_session_mut(surface, session_id, |sess| {
            sess.allows_back_forward = enabled;
            Ok(())
        })
    }

    fn navigation_state(
        &self,
        surface: SurfaceToken,
        session_id: u32,
    ) -> Result<WebViewNavigationState, NvModStatus> {
        self.with_session(surface, session_id, MemorySession::nav_state)
    }

    fn current_url(&self, surface: SurfaceToken, session_id: u32) -> Result<String, NvModStatus> {
        self.with_session(surface, session_id, |sess| sess.current_url().to_owned())
    }

    fn post_message(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        message: &str,
    ) -> Result<(), NvModStatus> {
        let msg = validate_message_body(message)?;
        self.with_session_mut(surface, session_id, |sess| {
            if !sess.javascript_enabled {
                return Err(NvModStatus::PermissionDenied);
            }
            sess.posted_messages.push(msg.to_owned());
            Ok(())
        })
    }

    fn on_surface_teardown(&self, surface: SurfaceToken) {
        let canonical = surface.canonicalize();
        if !canonical.is_null() {
            lock_unpoison(&self.state)
                .sessions
                .retain(|_, sess| sess.owner_surface != canonical);
        }
    }
}

impl WebViewAsyncBackend for MemoryWebView {
    fn evaluate_script(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        script: &str,
        on_done: Box<dyn FnOnce(Result<String, NvModStatus>) + Send>,
    ) -> Option<u64> {
        let evaluator = {
            let mut st = lock_unpoison(&self.state);
            let Some(sess) = st
                .sessions
                .get_mut(&session_id)
                .filter(|s| s.matches_caller(surface))
            else {
                drop(st);
                on_done(Err(NvModStatus::NotFound));
                return None;
            };
            if !sess.javascript_enabled {
                drop(st);
                on_done(Err(NvModStatus::PermissionDenied));
                return None;
            }
            sess.evaluated_scripts.push(script.to_owned());
            st.script_evaluator.clone()
        };
        let result = match evaluator {
            Some(eval) => eval(session_id, script),
            None => Ok("undefined".to_owned()),
        };
        on_done(result);
        None
    }
}
