//! Session state and snapshot types for [`super::MemoryWebView`].

use nativeview_abi::SurfaceToken;

use crate::spec::WebViewNavigationState;

#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct WebViewSessionId(pub u32);

#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct WebViewHistoryIndex(pub usize);

/// Public read-only snapshot of one [`super::MemoryWebView`] session for test assertions.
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

pub(super) struct MemorySession {
    pub(super) owner_surface: SurfaceToken,
    pub(super) history: Vec<String>,
    pub(super) history_index: usize,
    pub(super) html: Option<String>,
    pub(super) base_url: Option<String>,
    pub(super) allows_back_forward: bool,
    pub(super) javascript_enabled: bool,
    pub(super) user_agent: Option<String>,
    pub(super) data_partition: Option<String>,
    pub(super) ephemeral: bool,
    pub(super) progress_bps: u32,
    pub(super) is_loading: bool,
    pub(super) attached: bool,
    pub(super) posted_messages: Vec<String>,
    pub(super) evaluated_scripts: Vec<String>,
}

impl MemorySession {
    pub(super) fn current_url(&self) -> &str {
        self.history
            .get(self.history_index)
            .map(String::as_str)
            .unwrap_or("")
    }

    pub(super) fn can_go_back(&self) -> bool {
        self.allows_back_forward && self.history_index > 0
    }

    pub(super) fn can_go_forward(&self) -> bool {
        self.allows_back_forward && self.history_index + 1 < self.history.len()
    }

    pub(super) fn nav_state(&self) -> WebViewNavigationState {
        WebViewNavigationState {
            progress_bps: self.progress_bps,
            can_go_back: self.can_go_back(),
            can_go_forward: self.can_go_forward(),
            is_loading: self.is_loading,
            attached: self.attached,
        }
    }

    pub(super) fn snapshot(&self, session_id: u32) -> MemoryWebViewSessionSnapshot {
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

    pub(super) fn matches_caller(&self, caller: SurfaceToken) -> bool {
        self.owner_surface.matches_caller(caller)
    }
}
