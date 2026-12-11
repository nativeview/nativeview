//! Deterministic in-memory WebView control-plane backend for unit tests, SSR, and headless hosts.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use nativeview_abi::{NvDirectEventSink, NvModStatus, SurfaceToken};

use crate::spec::{
    emit_web_view_error, emit_web_view_load_end, emit_web_view_load_start, emit_web_view_message,
    WebViewAsyncBackend, WebViewBackend, WebViewCapabilities, WebViewConfig,
    WebViewNavigationState,
};
use crate::policy::{
    clamp_message_body, validate_data_partition, validate_message_body, validate_webview_url,
};

/// Optional deterministic script evaluator hook for [`MemoryWebView`].
pub type MemoryScriptEvaluator =
    Arc<dyn Fn(u32, &str) -> Result<String, NvModStatus> + Send + Sync>;

#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct WebViewSessionId(pub u32);

#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct WebViewHistoryIndex(pub usize);

/// Public read-only snapshot of one [`MemoryWebView`] session for test assertions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryWebViewSessionSnapshot {
    pub session_id: WebViewSessionId,
    pub owner_surface: SurfaceToken,
    pub current_url: String,
    pub history: Vec<String>,
    pub history_index: WebViewHistoryIndex,
    pub html: Option<String>,
    pub base_url: Option<String>,
    pub allows_back_forward: bool,
    pub javascript_enabled: bool,
    pub user_agent: Option<String>,
    pub data_partition: Option<String>,
    pub ephemeral: bool,
    pub progress_bps: u32,
    pub is_loading: bool,
    pub attached: bool,
    pub posted_messages: Vec<String>,
    pub evaluated_scripts: Vec<String>,
}

struct MemorySession {
    owner_surface: SurfaceToken,
    history: Vec<String>,
    history_index: usize,
    html: Option<String>,
    base_url: Option<String>,
    allows_back_forward: bool,
    javascript_enabled: bool,
    user_agent: Option<String>,
    data_partition: Option<String>,
    ephemeral: bool,
    progress_bps: u32,
    is_loading: bool,
    attached: bool,
    posted_messages: Vec<String>,
    evaluated_scripts: Vec<String>,
}

impl MemorySession {
    fn current_url(&self) -> &str {
        self.history
            .get(self.history_index)
            .map(String::as_str)
            .unwrap_or("")
    }

    fn can_go_back(&self) -> bool {
        self.allows_back_forward && self.history_index > 0
    }

    fn can_go_forward(&self) -> bool {
        self.allows_back_forward && self.history_index + 1 < self.history.len()
    }

    fn nav_state(&self) -> WebViewNavigationState {
        WebViewNavigationState {
            progress_bps: self.progress_bps,
            can_go_back: self.can_go_back(),
            can_go_forward: self.can_go_forward(),
            is_loading: self.is_loading,
            attached: self.attached,
        }
    }

    fn snapshot(&self, session_id: u32) -> MemoryWebViewSessionSnapshot {
        MemoryWebViewSessionSnapshot {
            session_id: WebViewSessionId(session_id),
            owner_surface: self.owner_surface,
            current_url: self.current_url().to_owned(),
            history: self.history.clone(),
            history_index: WebViewHistoryIndex(self.history_index),
            html: self.html.clone(),
            base_url: self.base_url.clone(),
            allows_back_forward: self.allows_back_forward,
            javascript_enabled: self.javascript_enabled,
            user_agent: self.user_agent.clone(),
            data_partition: self.data_partition.clone(),
            ephemeral: self.ephemeral,
            progress_bps: self.progress_bps,
            is_loading: self.is_loading,
            attached: self.attached,
            posted_messages: self.posted_messages.clone(),
            evaluated_scripts: self.evaluated_scripts.clone(),
        }
    }

    fn matches_caller(&self, caller: SurfaceToken) -> bool {
        self.owner_surface.matches_caller(caller)
    }
}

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
        self.state.lock().unwrap_or_else(|e| e.into_inner()).event_sink = sink;
    }

    /// Installs a deterministic custom script evaluator for `evaluate_script` calls.
    pub fn set_script_evaluator(&self, evaluator: Option<MemoryScriptEvaluator>) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .script_evaluator = evaluator;
    }

    /// Marks whether `session_id` is currently attached to a live presentation node.
    pub fn set_attached(&self, session_id: u32, attached: bool) -> Result<(), NvModStatus> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get_mut(&session_id).ok_or(NvModStatus::NotFound)?;
        sess.attached = attached;
        Ok(())
    }

    #[must_use]
    pub fn session_count(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .len()
    }

    #[must_use]
    pub fn session_snapshot(&self, session_id: u32) -> Option<MemoryWebViewSessionSnapshot> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .get(&session_id)
            .map(|s| s.snapshot(session_id))
    }

    /// Simulates an inbound page `window.webkit.messageHandlers.nv.postMessage(...)` event,
    /// bounding the payload to [`crate::MAX_MESSAGE_BYTES`] and emitting to `session.owner_surface`.
    pub fn emit_page_message(&self, session_id: u32, body: &str) -> Result<(), NvModStatus> {
        let (owner, sink) = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let sess = st.sessions.get(&session_id).ok_or(NvModStatus::NotFound)?;
            (sess.owner_surface, st.event_sink)
        };
        if !owner.is_null()
            && let Some(sink) = sink
        {
            let bounded = clamp_message_body(body);
            let _ = emit_web_view_message(sink, owner, session_id, bounded);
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
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let sess = st.sessions.get_mut(&session_id).ok_or(NvModStatus::NotFound)?;
            sess.is_loading = false;
            (sess.owner_surface, st.event_sink)
        };
        if !owner.is_null()
            && let Some(sink) = sink
        {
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
        if !owner.is_null()
            && let Some(sink) = sink
        {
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
}

impl WebViewBackend for MemoryWebView {
    fn capabilities(&self, _surface: SurfaceToken) -> Result<WebViewCapabilities, NvModStatus> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .capabilities)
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
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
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
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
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
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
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
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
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
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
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
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st
            .sessions
            .get_mut(&session_id)
            .filter(|s| s.matches_caller(surface))
            .ok_or(NvModStatus::NotFound)?;
        sess.is_loading = false;
        Ok(())
    }

    fn go_back(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        let emit = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let sess = st
                .sessions
                .get_mut(&session_id)
                .filter(|s| s.matches_caller(surface))
                .ok_or(NvModStatus::NotFound)?;
            if !sess.allows_back_forward {
                return Err(NvModStatus::PermissionDenied);
            }
            if sess.history_index > 0 {
                sess.history_index -= 1;
                Some((
                    sess.owner_surface,
                    sess.current_url().to_owned(),
                    sess.can_go_back(),
                    sess.can_go_forward(),
                    st.event_sink,
                ))
            } else {
                None
            }
        };
        if let Some((owner, url, can_back, can_fwd, sink)) = emit {
            Self::emit_load_cycle(sink, owner, session_id, &url, can_back, can_fwd);
        }
        Ok(())
    }

    fn go_forward(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        let emit = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let sess = st
                .sessions
                .get_mut(&session_id)
                .filter(|s| s.matches_caller(surface))
                .ok_or(NvModStatus::NotFound)?;
            if !sess.allows_back_forward {
                return Err(NvModStatus::PermissionDenied);
            }
            if sess.history_index + 1 < sess.history.len() {
                sess.history_index += 1;
                Some((
                    sess.owner_surface,
                    sess.current_url().to_owned(),
                    sess.can_go_back(),
                    sess.can_go_forward(),
                    st.event_sink,
                ))
            } else {
                None
            }
        };
        if let Some((owner, url, can_back, can_fwd, sink)) = emit {
            Self::emit_load_cycle(sink, owner, session_id, &url, can_back, can_fwd);
        }
        Ok(())
    }

    fn set_allows_back_forward(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        enabled: bool,
    ) -> Result<(), NvModStatus> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st
            .sessions
            .get_mut(&session_id)
            .filter(|s| s.matches_caller(surface))
            .ok_or(NvModStatus::NotFound)?;
        sess.allows_back_forward = enabled;
        Ok(())
    }

    fn navigation_state(
        &self,
        surface: SurfaceToken,
        session_id: u32,
    ) -> Result<WebViewNavigationState, NvModStatus> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st
            .sessions
            .get(&session_id)
            .filter(|s| s.matches_caller(surface))
            .ok_or(NvModStatus::NotFound)?;
        Ok(sess.nav_state())
    }

    fn current_url(
        &self,
        surface: SurfaceToken,
        session_id: u32,
    ) -> Result<String, NvModStatus> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st
            .sessions
            .get(&session_id)
            .filter(|s| s.matches_caller(surface))
            .ok_or(NvModStatus::NotFound)?;
        Ok(sess.current_url().to_owned())
    }

    fn post_message(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        message: &str,
    ) -> Result<(), NvModStatus> {
        let msg = validate_message_body(message)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st
            .sessions
            .get_mut(&session_id)
            .filter(|s| s.matches_caller(surface))
            .ok_or(NvModStatus::NotFound)?;
        if !sess.javascript_enabled {
            return Err(NvModStatus::PermissionDenied);
        }
        sess.posted_messages.push(msg.to_owned());
        Ok(())
    }

    fn on_surface_teardown(&self, surface: SurfaceToken) {
        let surface = surface.canonicalize();
        if surface.is_null() {
            return;
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.sessions.retain(|_, sess| sess.owner_surface != surface);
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
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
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
