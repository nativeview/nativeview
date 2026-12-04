//! Per-surface isolated session & mount-lock registry shared between [`crate::WebWebView`] and
//! [`crate::WebViewWebSystem`] (`[INV:web-multi-surface-isolation]`).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;

use nativeview_abi::{NvDirectEventSink, NvModStatus, SurfaceToken};
use nativeview_store::NodeId;
use nativeview_webview::{validate_webview_url, WebViewConfig, WebViewNavigationState};

static NEXT_REGISTRY_ID: AtomicU64 = AtomicU64::new(1);

/// Returns `true` iff an iframe element's `src` attribute should be updated to `desired_url`.
///
/// Adopts SSR-rendered `src` attributes without rewriting them so zero-reload hydration never
/// restarts an already-loading or already-loaded iframe.
#[must_use]
#[inline]
pub fn should_apply_iframe_src(existing_src: Option<&str>, desired_url: &str) -> bool {
    if desired_url.is_empty() {
        return false;
    }
    existing_src != Some(desired_url)
}

#[derive(Debug, Clone)]
pub(crate) struct WebSessionRecord {
    pub(crate) owner_surface: SurfaceToken,
    pub(crate) desired_url: String,
    pub(crate) desired_srcdoc: Option<String>,
    pub(crate) allows_back_forward: bool,
    pub(crate) is_loading: bool,
    pub(crate) progress_bps: u32,
    pub(crate) mounted_node: Option<NodeId>,
}

impl WebSessionRecord {
    #[inline]
    pub(crate) fn matches_caller(&self, caller: SurfaceToken) -> bool {
        let caller = caller.canonicalize();
        caller.is_null() || self.owner_surface.is_null() || self.owner_surface == caller
    }

    #[inline]
    pub(crate) fn nav_state(&self) -> WebViewNavigationState {
        WebViewNavigationState {
            progress_bps: self.progress_bps,
            can_go_back: false,
            can_go_forward: false,
            is_loading: self.is_loading,
            attached: self.mounted_node.is_some(),
        }
    }
}

/// Shared per-surface state coordinating [`crate::WebWebView`] and [`crate::WebViewWebSystem`].
#[derive(Debug)]
pub struct WebWebViewRegistry {
    registry_id: u64,
    next_session_id: AtomicU32,
    sessions: Mutex<BTreeMap<u32, WebSessionRecord>>,
    node_to_session: Mutex<BTreeMap<NodeId, u32>>,
    event_sink: Mutex<Option<NvDirectEventSink>>,
}

impl Default for WebWebViewRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl WebWebViewRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self {
            registry_id: NEXT_REGISTRY_ID.fetch_add(1, Ordering::Relaxed),
            next_session_id: AtomicU32::new(1),
            sessions: Mutex::new(BTreeMap::new()),
            node_to_session: Mutex::new(BTreeMap::new()),
            event_sink: Mutex::new(None),
        }
    }

    #[must_use]
    #[inline]
    pub fn registry_id(&self) -> u64 {
        self.registry_id
    }

    pub fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
        *self.event_sink.lock().unwrap_or_else(|e| e.into_inner()) = sink;
    }

    #[must_use]
    pub fn event_sink(&self) -> Option<NvDirectEventSink> {
        *self.event_sink.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[must_use]
    pub fn session_count(&self) -> usize {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    pub(crate) fn create_session(
        &self,
        surface: SurfaceToken,
        config: WebViewConfig,
    ) -> Result<(u32, WebSessionRecord), NvModStatus> {
        let desired_url = if config.initial_url.is_empty() {
            String::new()
        } else {
            validate_webview_url(&config.initial_url)
                .ok_or(NvModStatus::InvalidArg)?
                .to_owned()
        };
        let owner_surface = surface.canonicalize();
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let id = loop {
            let candidate = self.next_session_id.fetch_add(1, Ordering::Relaxed);
            if candidate != 0 && !sessions.contains_key(&candidate) {
                break candidate;
            }
        };
        let record = WebSessionRecord {
            owner_surface,
            desired_url,
            desired_srcdoc: None,
            allows_back_forward: config.allows_back_forward,
            is_loading: false,
            progress_bps: 0,
            mounted_node: None,
        };
        sessions.insert(id, record.clone());
        Ok((id, record))
    }

    pub(crate) fn close_session(
        &self,
        surface: SurfaceToken,
        session_id: u32,
    ) -> Result<Option<NodeId>, NvModStatus> {
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let ok = sessions
            .get(&session_id)
            .is_some_and(|s| s.matches_caller(surface));
        if !ok {
            return Err(NvModStatus::NotFound);
        }
        let removed = sessions.remove(&session_id);
        drop(sessions);
        let mounted = removed.and_then(|r| r.mounted_node);
        if let Some(node) = mounted {
            let mut map = self
                .node_to_session
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if map.get(&node).copied() == Some(session_id) {
                map.remove(&node);
            }
        }
        Ok(mounted)
    }

    pub(crate) fn close_sessions_for_surface(&self, surface: SurfaceToken) -> Vec<u32> {
        let surface = surface.canonicalize();
        if surface.is_null() {
            return Vec::new();
        }
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let ids: Vec<u32> = sessions
            .iter()
            .filter_map(|(&sid, s)| (s.owner_surface == surface).then_some(sid))
            .collect();
        let mut nodes = Vec::new();
        for &sid in &ids {
            if let Some(removed) = sessions.remove(&sid)
                && let Some(n) = removed.mounted_node
            {
                nodes.push((n, sid));
            }
        }
        drop(sessions);
        if !nodes.is_empty() {
            let mut map = self
                .node_to_session
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            for (n, sid) in nodes {
                if map.get(&n).copied() == Some(sid) {
                    map.remove(&n);
                }
            }
        }
        ids
    }

    pub(crate) fn close_all_sessions(&self) -> Vec<u32> {
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let ids: Vec<u32> = sessions.keys().copied().collect();
        sessions.clear();
        drop(sessions);
        self.node_to_session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        ids
    }

    pub(crate) fn with_session_mut<R>(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        f: impl FnOnce(&mut WebSessionRecord) -> Result<R, NvModStatus>,
    ) -> Result<R, NvModStatus> {
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let sess = sessions
            .get_mut(&session_id)
            .filter(|s| s.matches_caller(surface))
            .ok_or(NvModStatus::NotFound)?;
        f(sess)
    }

    pub(crate) fn with_session<R>(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        f: impl FnOnce(&WebSessionRecord) -> Result<R, NvModStatus>,
    ) -> Result<R, NvModStatus> {
        let sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let sess = sessions
            .get(&session_id)
            .filter(|s| s.matches_caller(surface))
            .ok_or(NvModStatus::NotFound)?;
        f(sess)
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn session_owner(&self, session_id: u32) -> Option<SurfaceToken> {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&session_id)
            .map(|s| s.owner_surface)
    }

    /// Binds `node` to `session_id` enforcing a strict 1-to-1 mount lock (a second node cannot
    /// steal a session already mounted on another live node). Returns the session's current
    /// `(desired_url, desired_srcdoc)` when attached, or `None` if not found or locked elsewhere.
    pub fn attach_node(
        &self,
        node: NodeId,
        session_id: u32,
    ) -> Option<(String, Option<String>)> {
        let _ = self.detach_node_if_other(node, session_id);
        if session_id == 0 {
            return None;
        }
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let sess = sessions.get_mut(&session_id)?;
        if let Some(other) = sess.mounted_node
            && other != node
        {
            return None;
        }
        sess.mounted_node = Some(node);
        let result = (sess.desired_url.clone(), sess.desired_srcdoc.clone());
        drop(sessions);
        self.node_to_session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(node, session_id);
        Some(result)
    }

    /// Detaches `node` iff it is currently bound to a different session (`prev_sid != keep_sid`),
    /// returning that displaced `session_id` so the DOM layer can always tear down its listeners.
    pub fn detach_node_if_other(&self, node: NodeId, keep_sid: u32) -> Option<u32> {
        let prev = self
            .node_to_session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&node)
            .copied()?;
        if prev == keep_sid {
            return None;
        }
        self.detach_node(node)
    }

    /// Detaches `node` from whichever session it holds, returning that `session_id` if any.
    pub(crate) fn detach_node(&self, node: NodeId) -> Option<u32> {
        let sid = self
            .node_to_session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&node)?;
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sess) = sessions.get_mut(&sid)
            && sess.mounted_node == Some(node)
        {
            sess.mounted_node = None;
        }
        Some(sid)
    }

    /// Detaches all mounted nodes (e.g. on renderer reset) without closing Direct-FFI sessions.
    pub(crate) fn detach_all_nodes(&self) -> Vec<u32> {
        let mut map = self
            .node_to_session
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let sids: Vec<u32> = std::mem::take(&mut *map).into_values().collect();
        drop(map);
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        for sess in sessions.values_mut() {
            sess.mounted_node = None;
        }
        sids
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn mark_load_started(&self, session_id: u32) -> Option<(SurfaceToken, String)> {
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let sess = sessions.get_mut(&session_id)?;
        sess.is_loading = true;
        sess.progress_bps = 0;
        Some((sess.owner_surface, sess.desired_url.clone()))
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn mark_load_finished(&self, session_id: u32) -> Option<(SurfaceToken, String)> {
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let sess = sessions.get_mut(&session_id)?;
        sess.is_loading = false;
        sess.progress_bps = 10_000;
        Some((sess.owner_surface, sess.desired_url.clone()))
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn mark_load_failed(&self, session_id: u32) -> Option<SurfaceToken> {
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let sess = sessions.get_mut(&session_id)?;
        sess.is_loading = false;
        Some(sess.owner_surface)
    }
}
