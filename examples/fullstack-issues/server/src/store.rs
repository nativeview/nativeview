//! Thread-safe store backing `examples/fullstack-issues/server`, wrapping shared
//! [`nativeview_example_issues_api::CoreIssueStore`] with optional crash-atomic binary persistence
//! (reusing `nativeview-engine`'s `NV_STATE` XXH64 envelope + `write_file_atomic` /
//! `create_file_atomic_if_absent` and `nativeview-rpc`'s bounded `CborCodec`) and Tokio-based
//! streaming E2E delay/gate hooks.

use std::fmt;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use nativeview_engine::{
    create_file_atomic_if_absent, write_file_atomic, PersistenceError, StateFile,
    MAX_STATE_FILE_BYTES, STATE_FILE_HEADER_SIZE,
};
use nativeview_example_issues_api::{
    AddCommentInput, ApiError, CloseIssueInput, Comment, CoreIssueStore, CreateIssueInput, Issue,
    IssueFilter, IssueId, IssueStoreSnapshot, PersistMutationError, RenameIssueInput,
    SnapshotError, WorkspaceStats,
};
use nativeview_rpc::{CborCodec, CborLimits, RpcCodec as _};
use tokio::sync::watch;

/// On-disk `StateFile` schema version for `examples/fullstack-issues` binary snapshots.
pub const ISSUES_STORE_SCHEMA_VERSION: u32 = 1;

const SNAPSHOT_CBOR_CODEC: CborCodec = CborCodec::new(CborLimits {
    max_bytes: MAX_STATE_FILE_BYTES,
    ..CborLimits::DEFAULT
});

/// Failure returned by [`IssueStore::open`] when opening, verifying, or decoding a persistent
/// backing file fails. Corrupt or incompatible files are never silently overwritten.
#[derive(Debug)]
pub enum StoreError {
    Persistence(PersistenceError),
    Encode(String),
    Decode(String),
    InvalidSnapshot(SnapshotError),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Persistence(e) => write!(f, "{e}"),
            Self::Encode(msg) => write!(f, "failed to encode issues snapshot: {msg}"),
            Self::Decode(msg) => write!(f, "failed to decode issues snapshot: {msg}"),
            Self::InvalidSnapshot(e) => write!(f, "invalid issues snapshot: {e}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<PersistenceError> for StoreError {
    fn from(e: PersistenceError) -> Self {
        Self::Persistence(e)
    }
}

impl From<SnapshotError> for StoreError {
    fn from(e: SnapshotError) -> Self {
        Self::InvalidSnapshot(e)
    }
}

fn encode_snapshot_envelope(snapshot: &IssueStoreSnapshot) -> Result<Vec<u8>, StoreError> {
    let mut payload = Vec::new();
    SNAPSHOT_CBOR_CODEC
        .encode_into(snapshot, &mut payload)
        .map_err(|e| StoreError::Encode(e.to_string()))?;
    Ok(StateFile::encode_envelope(
        ISSUES_STORE_SCHEMA_VERSION,
        &payload,
    )?)
}

fn persist_snapshot(path: &Path, snapshot: &IssueStoreSnapshot) -> Result<(), StoreError> {
    let envelope = encode_snapshot_envelope(snapshot)?;
    write_file_atomic(path, &envelope, true)?;
    Ok(())
}

fn read_and_decode_store(file: std::fs::File) -> Result<CoreIssueStore, StoreError> {
    let max_bytes = MAX_STATE_FILE_BYTES + STATE_FILE_HEADER_SIZE;
    let mut raw = Vec::new();
    file.take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut raw)
        .map_err(PersistenceError::Io)?;
    if raw.len() > max_bytes {
        return Err(StoreError::Persistence(PersistenceError::PayloadTooLarge(
            raw.len(),
        )));
    }
    let payload = StateFile::decode_envelope(&raw, ISSUES_STORE_SCHEMA_VERSION)?;
    let snapshot: IssueStoreSnapshot = SNAPSHOT_CBOR_CODEC
        .decode_bounded(payload)
        .map_err(|e| StoreError::Decode(e.to_string()))?;
    Ok(CoreIssueStore::from_snapshot(snapshot)?)
}

fn map_persist_error(err: PersistMutationError<StoreError>) -> ApiError {
    match err {
        PersistMutationError::Domain(api) => api,
        PersistMutationError::Persist(store_err) => ApiError::Storage(store_err.to_string()),
    }
}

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
    backing_path: Option<Arc<PathBuf>>,
    stream_control: Arc<StreamControl>,
}

impl Default for IssueStore {
    fn default() -> Self {
        Self::seeded()
    }
}

impl IssueStore {
    /// Constructs an empty ephemeral in-memory store for isolated unit tests.
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreIssueStore::new(),
            backing_path: None,
            stream_control: Arc::new(StreamControl::new()),
        }
    }

    /// Constructs a seeded ephemeral in-memory store with the 3 demo issues.
    #[must_use]
    pub fn seeded() -> Self {
        Self {
            core: CoreIssueStore::seeded(),
            backing_path: None,
            stream_control: Arc::new(StreamControl::new()),
        }
    }

    /// Opens a crash-atomic file-backed store at `path`.
    ///
    /// - When `path` does not exist yet, seeds the initial demo issues and publishes the initial
    ///   snapshot non-destructively via `create_file_atomic_if_absent` (so concurrent cold openers
    ///   never clobber an already-created file).
    /// - When `path` exists, verifies size bounds, magic, schema version, XXH64 checksum, bounded
    ///   CBOR framing via [`CborCodec::decode_bounded`], and snapshot structural/field invariants.
    ///   Fails closed without modifying or overwriting corrupt/incompatible files.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path = path.as_ref().to_path_buf();
        if path.file_name().is_none() {
            return Err(StoreError::Persistence(PersistenceError::Io(
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "issues data file path must include a file name",
                ),
            )));
        }

        let mut core = None;
        for _ in 0..4 {
            match std::fs::File::open(&path) {
                Ok(file) => {
                    core = Some(read_and_decode_store(file)?);
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    let seeded = CoreIssueStore::seeded();
                    let envelope = encode_snapshot_envelope(&seeded.snapshot())?;
                    if create_file_atomic_if_absent(&path, &envelope, true)? {
                        core = Some(seeded);
                        break;
                    }
                    // Another process/thread created `path` first; loop to open & validate it.
                }
                Err(e) => return Err(StoreError::Persistence(PersistenceError::Io(e))),
            }
        }
        let core = match core {
            Some(c) => c,
            None => {
                let file = std::fs::File::open(&path).map_err(PersistenceError::Io)?;
                read_and_decode_store(file)?
            }
        };

        Ok(Self {
            core,
            backing_path: Some(Arc::new(path)),
            stream_control: Arc::new(StreamControl::new()),
        })
    }

    /// Returns the backing file path when opened via [`Self::open`], or `None` for ephemeral stores.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.backing_path.as_deref().map(PathBuf::as_path)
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
        match self.backing_path.as_deref() {
            Some(path) => self
                .core
                .create_and_persist(input, |snap| persist_snapshot(path, snap))
                .map_err(map_persist_error),
            None => self.core.create(input),
        }
    }

    pub fn close(&self, input: &CloseIssueInput) -> Result<Issue, ApiError> {
        match self.backing_path.as_deref() {
            Some(path) => self
                .core
                .close_and_persist(input, |snap| persist_snapshot(path, snap))
                .map_err(map_persist_error),
            None => self.core.close(input),
        }
    }

    pub fn rename(&self, input: &RenameIssueInput) -> Result<Issue, ApiError> {
        match self.backing_path.as_deref() {
            Some(path) => self
                .core
                .rename_and_persist(input, |snap| persist_snapshot(path, snap))
                .map_err(map_persist_error),
            None => self.core.rename(input),
        }
    }

    pub fn add_comment(&self, author: &str, input: &AddCommentInput) -> Result<Comment, ApiError> {
        match self.backing_path.as_deref() {
            Some(path) => self
                .core
                .add_comment_and_persist(author, input, |snap| persist_snapshot(path, snap))
                .map_err(map_persist_error),
            None => self.core.add_comment(author, input),
        }
    }

    /// Offloads blocking disk I/O + write-lock persistence onto Tokio's blocking pool when
    /// file-backed, executing inline with zero overhead for ephemeral in-memory stores.
    async fn run_mutation<T, F>(&self, op: F) -> Result<T, ApiError>
    where
        T: Send + 'static,
        F: FnOnce(&Self) -> Result<T, ApiError> + Send + 'static,
    {
        if self.backing_path.is_some() {
            let store = self.clone();
            tokio::task::spawn_blocking(move || op(&store))
                .await
                .map_err(|e| ApiError::Storage(format!("persistence task failed: {e}")))?
        } else {
            op(self)
        }
    }

    pub async fn create_async(&self, input: CreateIssueInput) -> Result<Issue, ApiError> {
        self.run_mutation(move |s| s.create(&input)).await
    }

    pub async fn close_async(&self, input: CloseIssueInput) -> Result<Issue, ApiError> {
        self.run_mutation(move |s| s.close(&input)).await
    }

    pub async fn rename_async(&self, input: RenameIssueInput) -> Result<Issue, ApiError> {
        self.run_mutation(move |s| s.rename(&input)).await
    }

    pub async fn add_comment_async(
        &self,
        author: String,
        input: AddCommentInput,
    ) -> Result<Comment, ApiError> {
        self.run_mutation(move |s| s.add_comment(&author, &input))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_store_starts_empty_and_increments_from_one() {
        let store = IssueStore::new();
        assert_eq!(store.stats(), WorkspaceStats::default());
        assert_eq!(store.path(), None);
        let first = store
            .create(&CreateIssueInput {
                title: "First".into(),
                priority: Some(1),
            })
            .unwrap();
        assert_eq!(first.id, IssueId(1));
    }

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
