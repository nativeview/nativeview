//! Pure-Rust [`CoreIssueStore`] shared by both the native Hyper server
//! (`examples/fullstack-issues/server`) and the WASI Preview 2 component fixture
//! (`examples/fullstack-issues/wasip2`), eliminating store drift and duplicate logic.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, RwLock};

use nativeview_rpc::FieldErrors;

use crate::{
    AddCommentInput, ApiError, CloseIssueInput, Comment, CommentId, CreateIssueInput, Issue,
    IssueFilter, IssueId, IssueState, RenameIssueInput, WorkspaceStats,
};

/// Integer-keyed CBOR snapshot of the entire [`CoreIssueStore`] state for crash-atomic persistence.
#[derive(Debug, Clone, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
pub struct IssueStoreSnapshot {
    #[n(0)]
    pub issues: Vec<Issue>,
    #[n(1)]
    pub comments: Vec<Comment>,
    #[n(2)]
    pub next_issue_id: u64,
    #[n(3)]
    pub next_comment_id: u64,
}

/// Structural integrity error returned when loading a malformed [`IssueStoreSnapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotError {
    ZeroIssueId,
    ZeroCommentId,
    DuplicateIssueId(IssueId),
    DuplicateIssueTitle(IssueId),
    DuplicateCommentId(CommentId),
    OrphanComment { comment_id: CommentId, issue_id: IssueId },
    InvalidNextIssueId { next_issue_id: u64, min_required: u64 },
    InvalidNextCommentId { next_comment_id: u64, min_required: u64 },
    CommentCountMismatch { issue_id: IssueId, recorded: u32, actual: usize },
    InvalidIssue { issue_id: IssueId, reason: &'static str },
    InvalidComment { comment_id: CommentId, reason: &'static str },
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::ZeroIssueId => write!(f, "issue id 0 is invalid"),
            Self::ZeroCommentId => write!(f, "comment id 0 is invalid"),
            Self::DuplicateIssueId(id) => write!(f, "duplicate issue id {}", id.0),
            Self::DuplicateIssueTitle(id) => {
                write!(f, "duplicate case-insensitive issue title on issue {}", id.0)
            }
            Self::DuplicateCommentId(id) => write!(f, "duplicate comment id {}", id.0),
            Self::OrphanComment {
                comment_id,
                issue_id,
            } => write!(
                f,
                "comment {} references missing issue {}",
                comment_id.0, issue_id.0
            ),
            Self::InvalidNextIssueId {
                next_issue_id,
                min_required,
            } => write!(
                f,
                "next_issue_id {next_issue_id} must be >= {min_required}"
            ),
            Self::InvalidNextCommentId {
                next_comment_id,
                min_required,
            } => write!(
                f,
                "next_comment_id {next_comment_id} must be >= {min_required}"
            ),
            Self::CommentCountMismatch {
                issue_id,
                recorded,
                actual,
            } => write!(
                f,
                "issue {} comment_count {recorded} does not match {actual} comments",
                issue_id.0
            ),
            Self::InvalidIssue { issue_id, reason } => {
                write!(f, "issue {} invalid: {reason}", issue_id.0)
            }
            Self::InvalidComment { comment_id, reason } => {
                write!(f, "comment {} invalid: {reason}", comment_id.0)
            }
        }
    }
}

impl std::error::Error for SnapshotError {}

/// Outcome of a transactional mutate-and-persist operation on [`CoreIssueStore`].
#[derive(Debug)]
pub enum PersistMutationError<E> {
    Domain(ApiError),
    Persist(E),
}

#[derive(Clone)]
struct StoreData {
    issues: BTreeMap<IssueId, Issue>,
    comments: BTreeMap<IssueId, Vec<Comment>>,
    next_issue_id: u64,
    next_comment_id: u64,
}

impl StoreData {
    fn empty() -> Self {
        Self {
            issues: BTreeMap::new(),
            comments: BTreeMap::new(),
            next_issue_id: 1,
            next_comment_id: 1,
        }
    }

    fn seeded() -> Self {
        let mut issues = BTreeMap::new();
        let mut comments = BTreeMap::new();

        issues.insert(
            IssueId(1),
            Issue {
                id: IssueId(1),
                title: "Wire minicbor RPC over Hyper + tower::Service".into(),
                state: IssueState::InProgress,
                priority: Some(1),
                comment_count: 1,
            },
        );
        comments.insert(
            IssueId(1),
            vec![Comment {
                id: CommentId(1),
                issue_id: IssueId(1),
                author: "alice".into(),
                body: "Zero-envelope HTTP + Nv-Invalidate header is live.".into(),
            }],
        );

        issues.insert(
            IssueId(2),
            Issue {
                id: IssueId(2),
                title: "Add H0 preloaded SSR + fail-closed hydration".into(),
                state: IssueState::Open,
                priority: Some(2),
                comment_count: 0,
            },
        );

        issues.insert(
            IssueId(3),
            Issue {
                id: IssueId(3),
                title: "Verify wasm32-wasip2 SSR under wasmtime serve".into(),
                state: IssueState::Closed,
                priority: None,
                comment_count: 0,
            },
        );

        Self {
            issues,
            comments,
            next_issue_id: 4,
            next_comment_id: 2,
        }
    }

    fn from_snapshot(snapshot: IssueStoreSnapshot) -> Result<Self, SnapshotError> {
        let mut issues = BTreeMap::new();
        let mut seen_titles = BTreeSet::new();
        let mut max_issue_id = 0u64;
        for issue in snapshot.issues {
            if issue.id.0 == 0 {
                return Err(SnapshotError::ZeroIssueId);
            }
            let trimmed_title = issue.title.trim();
            if trimmed_title.is_empty() {
                return Err(SnapshotError::InvalidIssue {
                    issue_id: issue.id,
                    reason: "title must not be empty",
                });
            }
            if trimmed_title.len() > 200 || issue.title.len() > 200 {
                return Err(SnapshotError::InvalidIssue {
                    issue_id: issue.id,
                    reason: "title must be <= 200 bytes",
                });
            }
            if let Some(p) = issue.priority
                && !(1..=3).contains(&p)
            {
                return Err(SnapshotError::InvalidIssue {
                    issue_id: issue.id,
                    reason: "priority must be between 1 and 3",
                });
            }
            if !seen_titles.insert(trimmed_title.to_lowercase()) {
                return Err(SnapshotError::DuplicateIssueTitle(issue.id));
            }
            if issues.insert(issue.id, issue.clone()).is_some() {
                return Err(SnapshotError::DuplicateIssueId(issue.id));
            }
            max_issue_id = max_issue_id.max(issue.id.0);
        }
        let min_next_issue =
            max_issue_id
                .checked_add(1)
                .ok_or(SnapshotError::InvalidNextIssueId {
                    next_issue_id: snapshot.next_issue_id,
                    min_required: u64::MAX,
                })?;
        if snapshot.next_issue_id < min_next_issue {
            return Err(SnapshotError::InvalidNextIssueId {
                next_issue_id: snapshot.next_issue_id,
                min_required: min_next_issue,
            });
        }

        let mut comments: BTreeMap<IssueId, Vec<Comment>> = BTreeMap::new();
        let mut seen_comment_ids = BTreeSet::new();
        let mut max_comment_id = 0u64;
        for comment in snapshot.comments {
            if comment.id.0 == 0 {
                return Err(SnapshotError::ZeroCommentId);
            }
            if comment.author.trim().is_empty() {
                return Err(SnapshotError::InvalidComment {
                    comment_id: comment.id,
                    reason: "comment author must not be empty",
                });
            }
            let trimmed_body = comment.body.trim();
            if trimmed_body.is_empty() {
                return Err(SnapshotError::InvalidComment {
                    comment_id: comment.id,
                    reason: "comment body must not be empty",
                });
            }
            if trimmed_body.len() > 2000 || comment.body.len() > 2000 {
                return Err(SnapshotError::InvalidComment {
                    comment_id: comment.id,
                    reason: "comment body must be <= 2000 bytes",
                });
            }
            if !seen_comment_ids.insert(comment.id) {
                return Err(SnapshotError::DuplicateCommentId(comment.id));
            }
            if !issues.contains_key(&comment.issue_id) {
                return Err(SnapshotError::OrphanComment {
                    comment_id: comment.id,
                    issue_id: comment.issue_id,
                });
            }
            max_comment_id = max_comment_id.max(comment.id.0);
            comments.entry(comment.issue_id).or_default().push(comment);
        }
        let min_next_comment =
            max_comment_id
                .checked_add(1)
                .ok_or(SnapshotError::InvalidNextCommentId {
                    next_comment_id: snapshot.next_comment_id,
                    min_required: u64::MAX,
                })?;
        if snapshot.next_comment_id < min_next_comment {
            return Err(SnapshotError::InvalidNextCommentId {
                next_comment_id: snapshot.next_comment_id,
                min_required: min_next_comment,
            });
        }

        for (&issue_id, issue) in &issues {
            let actual = comments.get(&issue_id).map_or(0, Vec::len);
            if actual != issue.comment_count as usize {
                return Err(SnapshotError::CommentCountMismatch {
                    issue_id,
                    recorded: issue.comment_count,
                    actual,
                });
            }
        }

        Ok(Self {
            issues,
            comments,
            next_issue_id: snapshot.next_issue_id,
            next_comment_id: snapshot.next_comment_id,
        })
    }

    fn snapshot(&self) -> IssueStoreSnapshot {
        let issues = self.issues.values().cloned().collect();
        let comments = self
            .comments
            .values()
            .flat_map(|list| list.iter().cloned())
            .collect();
        IssueStoreSnapshot {
            issues,
            comments,
            next_issue_id: self.next_issue_id,
            next_comment_id: self.next_comment_id,
        }
    }

    fn create(&mut self, input: &CreateIssueInput) -> Result<Issue, ApiError> {
        input.validate().map_err(ApiError::Validation)?;
        let trimmed = input.title.trim();
        let trimmed_lower = trimmed.to_lowercase();
        if self
            .issues
            .values()
            .any(|existing| existing.title.to_lowercase() == trimmed_lower)
        {
            let mut errs = FieldErrors::new();
            errs.push("title", "an issue with this title already exists");
            return Err(ApiError::Validation(errs));
        }
        if self.next_issue_id == 0 {
            return Err(ApiError::Storage("issue id counter invalid".to_owned()));
        }
        let next_issue_id = self
            .next_issue_id
            .checked_add(1)
            .ok_or_else(|| ApiError::Storage("issue id space exhausted".to_owned()))?;
        let id = IssueId(self.next_issue_id);
        self.next_issue_id = next_issue_id;
        let issue = Issue {
            id,
            title: trimmed.to_owned(),
            state: IssueState::Open,
            priority: input.priority,
            comment_count: 0,
        };
        self.issues.insert(id, issue.clone());
        Ok(issue)
    }

    fn close(&mut self, input: &CloseIssueInput) -> Result<Issue, ApiError> {
        let issue = self
            .issues
            .get_mut(&input.id)
            .ok_or(ApiError::NotFound(input.id))?;
        issue.state = IssueState::Closed;
        Ok(issue.clone())
    }

    fn rename(&mut self, input: &RenameIssueInput) -> Result<Issue, ApiError> {
        input.validate().map_err(ApiError::Validation)?;
        let trimmed = input.title.trim();
        let trimmed_lower = trimmed.to_lowercase();
        if !self.issues.contains_key(&input.id) {
            return Err(ApiError::NotFound(input.id));
        }
        if self
            .issues
            .values()
            .any(|existing| existing.id != input.id && existing.title.to_lowercase() == trimmed_lower)
        {
            let mut errs = FieldErrors::new();
            errs.push("title", "an issue with this title already exists");
            return Err(ApiError::Validation(errs));
        }
        let issue = self
            .issues
            .get_mut(&input.id)
            .ok_or(ApiError::NotFound(input.id))?;
        issue.title = trimmed.to_owned();
        Ok(issue.clone())
    }

    fn add_comment(&mut self, author: &str, input: &AddCommentInput) -> Result<Comment, ApiError> {
        input.validate().map_err(ApiError::Validation)?;
        let Some(current_count) = self.issues.get(&input.issue_id).map(|i| i.comment_count) else {
            return Err(ApiError::NotFound(input.issue_id));
        };
        if self.next_comment_id == 0 {
            return Err(ApiError::Storage("comment id counter invalid".to_owned()));
        }
        let next_comment_id = self
            .next_comment_id
            .checked_add(1)
            .ok_or_else(|| ApiError::Storage("comment id space exhausted".to_owned()))?;
        let next_count = current_count
            .checked_add(1)
            .ok_or_else(|| ApiError::Storage("issue comment_count overflow".to_owned()))?;
        let cid = CommentId(self.next_comment_id);
        self.next_comment_id = next_comment_id;
        let comment = Comment {
            id: cid,
            issue_id: input.issue_id,
            author: author.to_owned(),
            body: input.body.trim().to_owned(),
        };
        self.comments
            .entry(input.issue_id)
            .or_default()
            .push(comment.clone());
        if let Some(issue) = self.issues.get_mut(&input.issue_id) {
            issue.comment_count = next_count;
        }
        Ok(comment)
    }
}

/// Thread-safe, zero-Tokio store for `examples/fullstack-issues`.
#[derive(Clone)]
pub struct CoreIssueStore {
    inner: Arc<RwLock<StoreData>>,
}

impl Default for CoreIssueStore {
    fn default() -> Self {
        Self::seeded()
    }
}

impl CoreIssueStore {
    /// Constructs an empty store with monotonic ID counters starting at `1`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Arc::new(RwLock::new(StoreData::empty())),
        }
    }

    #[must_use]
    pub fn seeded() -> Self {
        Self {
            inner: Arc::new(RwLock::new(StoreData::seeded())),
        }
    }

    /// Validates and restores a [`CoreIssueStore`] from a decoded [`IssueStoreSnapshot`].
    pub fn from_snapshot(snapshot: IssueStoreSnapshot) -> Result<Self, SnapshotError> {
        Ok(Self {
            inner: Arc::new(RwLock::new(StoreData::from_snapshot(snapshot)?)),
        })
    }

    /// Captures a consistent point-in-time [`IssueStoreSnapshot`] under the read lock.
    #[must_use]
    pub fn snapshot(&self) -> IssueStoreSnapshot {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        guard.snapshot()
    }

    /// Computes live aggregate issue and comment counters across the workspace.
    #[must_use]
    pub fn stats(&self) -> WorkspaceStats {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        WorkspaceStats::from_issues(guard.issues.values())
    }

    pub fn list(&self, filter: &IssueFilter) -> Vec<Issue> {
        let query_lower = filter
            .query
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_lowercase);
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        guard
            .issues
            .values()
            .filter(|issue| {
                if let Some(state) = filter.state
                    && issue.state != state
                {
                    return false;
                }
                if let Some(q_lower) = query_lower.as_deref()
                    && !issue.title.to_lowercase().contains(q_lower)
                {
                    return false;
                }
                true
            })
            .cloned()
            .collect()
    }

    pub fn get(&self, id: IssueId) -> Result<Issue, ApiError> {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        guard.issues.get(&id).cloned().ok_or(ApiError::NotFound(id))
    }

    pub fn list_comments(&self, id: IssueId) -> Result<Vec<Comment>, ApiError> {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        if !guard.issues.contains_key(&id) {
            return Err(ApiError::NotFound(id));
        }
        Ok(guard.comments.get(&id).cloned().unwrap_or_default())
    }

    pub fn create(&self, input: &CreateIssueInput) -> Result<Issue, ApiError> {
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        guard.create(input)
    }

    pub fn close(&self, input: &CloseIssueInput) -> Result<Issue, ApiError> {
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        guard.close(input)
    }

    pub fn rename(&self, input: &RenameIssueInput) -> Result<Issue, ApiError> {
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        guard.rename(input)
    }

    pub fn add_comment(&self, author: &str, input: &AddCommentInput) -> Result<Comment, ApiError> {
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        guard.add_comment(author, input)
    }

    /// Serializes a mutation with a persistence hook under the write lock, committing in-memory
    /// state only if `persist` succeeds (atomic rollback on error, zero lost updates).
    fn mutate_and_persist<T, E>(
        &self,
        op: impl FnOnce(&mut StoreData) -> Result<T, ApiError>,
        persist: impl FnOnce(&IssueStoreSnapshot) -> Result<(), E>,
    ) -> Result<T, PersistMutationError<E>> {
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        let mut staged = guard.clone();
        let out = op(&mut staged).map_err(PersistMutationError::Domain)?;
        let snapshot = staged.snapshot();
        persist(&snapshot).map_err(PersistMutationError::Persist)?;
        *guard = staged;
        Ok(out)
    }

    pub fn create_and_persist<E>(
        &self,
        input: &CreateIssueInput,
        persist: impl FnOnce(&IssueStoreSnapshot) -> Result<(), E>,
    ) -> Result<Issue, PersistMutationError<E>> {
        self.mutate_and_persist(|d| d.create(input), persist)
    }

    pub fn close_and_persist<E>(
        &self,
        input: &CloseIssueInput,
        persist: impl FnOnce(&IssueStoreSnapshot) -> Result<(), E>,
    ) -> Result<Issue, PersistMutationError<E>> {
        self.mutate_and_persist(|d| d.close(input), persist)
    }

    pub fn rename_and_persist<E>(
        &self,
        input: &RenameIssueInput,
        persist: impl FnOnce(&IssueStoreSnapshot) -> Result<(), E>,
    ) -> Result<Issue, PersistMutationError<E>> {
        self.mutate_and_persist(|d| d.rename(input), persist)
    }

    pub fn add_comment_and_persist<E>(
        &self,
        author: &str,
        input: &AddCommentInput,
        persist: impl FnOnce(&IssueStoreSnapshot) -> Result<(), E>,
    ) -> Result<Comment, PersistMutationError<E>> {
        self.mutate_and_persist(|d| d.add_comment(author, input), persist)
    }
}
