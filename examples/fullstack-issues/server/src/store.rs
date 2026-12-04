//! Thread-safe in-memory store backing `examples/fullstack-issues/server`, wrapping shared
//! [`nativeview_example_issues_api::CoreIssueStore`] with Tokio-based streaming E2E delay/gate hooks.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use nativeview_example_issues_api::{
    AddCommentInput, ApiError, CloseIssueInput, Comment, CoreIssueStore, CreateIssueInput, Issue,
    IssueFilter, IssueId, RenameIssueInput, WorkspaceStats,
};
use tokio::sync::watch;

struct StreamControl {
    stats_delay_ms: AtomicU64,
    comments_delay_ms: AtomicU64,
    comments_gate_tx: watch::Sender<bool>,
    /// Retained receiver so the `watch` channel never closes when zero requests are waiting.
    _comments_gate_rx: watch::Receiver<bool>,
    comments_waiting: AtomicUsize,
}

impl StreamControl {
    fn new() -> Self {
        let (comments_gate_tx, _comments_gate_rx) = watch::channel(true);
        Self {
            stats_delay_ms: AtomicU64::new(0),
            comments_delay_ms: AtomicU64::new(0),
            comments_gate_tx,
            _comments_gate_rx,
            comments_waiting: AtomicUsize::new(0),
        }
    }
}

struct WaitingCounterGuard<'a>(&'a AtomicUsize);

impl Drop for WaitingCounterGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Clone)]
pub struct IssueStore {
    core: CoreIssueStore,
    stream_control: Arc<StreamControl>,
}

impl Default for IssueStore {
    fn default() -> Self {
        Self::seeded()
    }
}

impl IssueStore {
    pub fn seeded() -> Self {
        Self {
            core: CoreIssueStore::seeded(),
            stream_control: Arc::new(StreamControl::new()),
        }
    }

    /// Configures an optional artificial delay on [`nativeview_example_issues_api::GetWorkspaceStats`] for streaming SSR tests.
    pub fn set_stats_delay_ms(&self, delay_ms: u64) {
        self.stream_control
            .stats_delay_ms
            .store(delay_ms, Ordering::Release);
    }

    /// Configures an optional artificial delay on [`nativeview_example_issues_api::ListComments`] for streaming SSR tests.
    pub fn set_comments_delay_ms(&self, delay_ms: u64) {
        self.stream_control
            .comments_delay_ms
            .store(delay_ms, Ordering::Release);
    }

    /// Opens (`true`) or closes (`false`) the deterministic async barrier before [`nativeview_example_issues_api::ListComments`].
    pub fn set_comments_gate_open(&self, open: bool) {
        let _ = self.stream_control.comments_gate_tx.send_replace(open);
    }

    /// Returns the number of [`nativeview_example_issues_api::ListComments`] RPC calls currently parked on the closed barrier.
    #[must_use]
    pub fn comments_waiting(&self) -> usize {
        self.stream_control.comments_waiting.load(Ordering::Acquire)
    }

    /// Awaits any configured delay before resolving [`nativeview_example_issues_api::GetWorkspaceStats`].
    pub async fn wait_stats_hook(&self) {
        let delay_ms = self.stream_control.stats_delay_ms.load(Ordering::Acquire);
        if delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        }
    }

    /// Awaits the deterministic barrier (when closed) and optional delay before [`nativeview_example_issues_api::ListComments`].
    pub async fn wait_comments_hook(&self) {
        if !*self.stream_control.comments_gate_tx.borrow() {
            let mut rx = self.stream_control.comments_gate_tx.subscribe();
            self.stream_control
                .comments_waiting
                .fetch_add(1, Ordering::AcqRel);
            let _guard = WaitingCounterGuard(&self.stream_control.comments_waiting);
            let _ = rx.wait_for(|&open| open).await;
        }
        let delay_ms = self
            .stream_control
            .comments_delay_ms
            .load(Ordering::Acquire);
        if delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        }
    }

    #[must_use]
    pub fn stats(&self) -> WorkspaceStats {
        self.core.stats()
    }

    pub fn list(&self, filter: &IssueFilter) -> Vec<Issue> {
        self.core.list(filter)
    }

    pub fn get(&self, id: IssueId) -> Result<Issue, ApiError> {
        self.core.get(id)
    }

    pub fn list_comments(&self, id: IssueId) -> Result<Vec<Comment>, ApiError> {
        self.core.list_comments(id)
    }

    pub fn create(&self, input: &CreateIssueInput) -> Result<Issue, ApiError> {
        self.core.create(input)
    }

    pub fn close(&self, input: &CloseIssueInput) -> Result<Issue, ApiError> {
        self.core.close(input)
    }

    pub fn rename(&self, input: &RenameIssueInput) -> Result<Issue, ApiError> {
        self.core.rename(input)
    }

    pub fn add_comment(&self, author: &str, input: &AddCommentInput) -> Result<Comment, ApiError> {
        self.core.add_comment(author, input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_reflects_seeded_and_mutated_counts() {
        let store = IssueStore::seeded();
        assert_eq!(
            store.stats(),
            WorkspaceStats {
                total: 3,
                open: 1,
                in_progress: 1,
                closed: 1,
                total_comments: 1,
            }
        );
        let created = store
            .create(&CreateIssueInput {
                title: "Stats test".into(),
                priority: Some(2),
            })
            .unwrap();
        store
            .add_comment(
                "bob",
                &AddCommentInput {
                    issue_id: created.id,
                    body: "hello".into(),
                },
            )
            .unwrap();
        assert_eq!(
            store.stats(),
            WorkspaceStats {
                total: 4,
                open: 2,
                in_progress: 1,
                closed: 1,
                total_comments: 2,
            }
        );
    }

    #[tokio::test]
    async fn comments_gate_blocks_releases_and_decrements_on_cancel() {
        let store = IssueStore::seeded();
        store.set_comments_gate_open(false);

        let store_cancel = store.clone();
        let h_cancel = tokio::spawn(async move {
            store_cancel.wait_comments_hook().await;
        });
        let store_release = store.clone();
        let h_release = tokio::spawn(async move {
            store_release.wait_comments_hook().await;
        });

        while store.comments_waiting() < 2 {
            tokio::task::yield_now().await;
        }
        h_cancel.abort();
        let _ = h_cancel.await;
        assert_eq!(store.comments_waiting(), 1);

        store.set_comments_gate_open(true);
        h_release.await.unwrap();
        assert_eq!(store.comments_waiting(), 0);
    }
}
