//! Integration tests proving crash-atomic persistence, fail-closed corruption handling,
//! concurrent serialization, atomic rollback, and CLI `--data-file` / `ISSUES_DATA_FILE` restart
//! durability for `examples/fullstack-issues/server`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_engine::{
    PersistenceError, StateFile, MAX_STATE_FILE_BYTES, STATE_FILE_HEADER_SIZE,
};
use nativeview_example_issues_api::{
    AddComment, AddCommentInput, ApiError, CloseIssue, CloseIssueInput, Comment, CommentId,
    CoreIssueStore, CreateIssue, CreateIssueInput, GetIssue, GetWorkspaceStats, Issue, IssueFilter,
    IssueId, IssueState, IssueStoreSnapshot, ListComments, ListIssues, RenameIssue,
    RenameIssueInput, SnapshotError, StatsRequest, WorkspaceStats,
};
use nativeview_example_issues_server::auth::DEMO_NATIVE_BEARER_TOKEN;
use nativeview_example_issues_server::build_issues_server;
use nativeview_example_issues_server::store::{
    IssueStore, StoreError, ISSUES_STORE_SCHEMA_VERSION,
};
use nativeview_http_hyper::HyperTransport;
use nativeview_rpc::{call, RpcError, RpcStatus};
use nativeview_server::DirectTransport;

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDirGuard {
    dir: PathBuf,
}

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("nv-issues-persist-{label}-{pid}-{seq}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self { dir }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn entries(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.dir)
            .expect("read temp dir")
            .map(|e| e.expect("dir entry").file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[tokio::test]
async fn full_crud_persists_across_server_drop_and_restart_with_monotonic_ids() {
    let tmp = TempDirGuard::new("crud-restart");
    let data_file = tmp.file("issues.nv");
    assert!(!data_file.exists());

    // First server lifecycle: missing file seeds the 3 demo issues and creates the backing file.
    {
        let store = IssueStore::open(&data_file).expect("open new persistent store");
        assert!(data_file.is_file());
        assert_eq!(store.path(), Some(data_file.as_path()));

        let server = build_issues_server(store, ["http://127.0.0.1:8080"]);
        let client = DirectTransport::strict_http(server)
            .with_bearer_token(DEMO_NATIVE_BEARER_TOKEN)
            .unwrap();

        let created = call::<CreateIssue>(
            &client,
            &CreateIssueInput {
                title: "Persist across crash".into(),
                priority: Some(1),
            },
        )
        .await
        .unwrap()
        .value;
        assert_eq!(created.id, IssueId(4));
        assert_eq!(created.state, IssueState::Open);

        let renamed = call::<RenameIssue>(
            &client,
            &RenameIssueInput {
                id: created.id,
                title: "Persist across server restart".into(),
            },
        )
        .await
        .unwrap()
        .value;
        assert_eq!(renamed.title, "Persist across server restart");

        let comment = call::<AddComment>(
            &client,
            &AddCommentInput {
                issue_id: created.id,
                body: "Verified crash-atomic durability".into(),
            },
        )
        .await
        .unwrap()
        .value;
        assert_eq!(comment.id, CommentId(2));
        assert_eq!(comment.author, "native-alice");

        let closed = call::<CloseIssue>(&client, &CloseIssueInput { id: created.id })
            .await
            .unwrap()
            .value;
        assert_eq!(closed.state, IssueState::Closed);
        assert_eq!(closed.comment_count, 1);
    }

    assert_eq!(tmp.entries(), vec!["issues.nv"]);

    // Second server lifecycle: reopen from the exact same backing file.
    {
        let store = IssueStore::open(&data_file).expect("reopen persistent store");
        let server = build_issues_server(store, ["http://127.0.0.1:8080"]);
        let client = DirectTransport::strict_http(server)
            .with_bearer_token(DEMO_NATIVE_BEARER_TOKEN)
            .unwrap();

        let all = call::<ListIssues>(&client, &IssueFilter::default())
            .await
            .unwrap()
            .value;
        assert_eq!(all.len(), 4);

        let persisted = call::<GetIssue>(&client, &IssueId(4)).await.unwrap().value;
        assert_eq!(persisted.title, "Persist across server restart");
        assert_eq!(persisted.state, IssueState::Closed);
        assert_eq!(persisted.priority, Some(1));
        assert_eq!(persisted.comment_count, 1);

        let comments = call::<ListComments>(&client, &IssueId(4))
            .await
            .unwrap()
            .value;
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].id, CommentId(2));
        assert_eq!(comments[0].author, "native-alice");
        assert_eq!(comments[0].body, "Verified crash-atomic durability");

        let stats = call::<GetWorkspaceStats>(&client, &StatsRequest::default())
            .await
            .unwrap()
            .value;
        assert_eq!(
            stats,
            WorkspaceStats {
                total: 4,
                open: 1,
                in_progress: 1,
                closed: 2,
                total_comments: 2,
            }
        );

        // Next IDs stay strictly monotonic after restart (never collide with existing IDs).
        let next_issue = call::<CreateIssue>(
            &client,
            &CreateIssueInput {
                title: "Post-restart issue".into(),
                priority: Some(2),
            },
        )
        .await
        .unwrap()
        .value;
        assert_eq!(next_issue.id, IssueId(5));

        let next_comment = call::<AddComment>(
            &client,
            &AddCommentInput {
                issue_id: next_issue.id,
                body: "Post-restart comment".into(),
            },
        )
        .await
        .unwrap()
        .value;
        assert_eq!(next_comment.id, CommentId(3));
    }

    assert_eq!(tmp.entries(), vec!["issues.nv"]);
}

fn assert_fail_closed_preserves_bytes(path: &Path, bad_bytes: &[u8]) -> StoreError {
    fs::write(path, bad_bytes).expect("write corrupt test bytes");
    let err = IssueStore::open(path).err().expect("open must fail closed");
    let after = fs::read(path).expect("corrupt file must remain untouched on disk");
    assert_eq!(
        after, bad_bytes,
        "IssueStore::open must never overwrite or move a corrupt file"
    );
    err
}

#[test]
fn fail_closed_on_corrupt_truncated_bad_checksum_schema_and_invalid_snapshots() {
    let tmp = TempDirGuard::new("fail-closed");
    let data_file = tmp.file("issues.nv");

    // Seed a valid file first so we can derive realistic corrupt mutations from it.
    let valid_bytes = {
        let store = IssueStore::open(&data_file).unwrap();
        store
            .create(&CreateIssueInput {
                title: "Seed baseline".into(),
                priority: Some(2),
            })
            .unwrap();
        fs::read(&data_file).unwrap()
    };

    // 1. Truncated header (< 24 bytes).
    let err = assert_fail_closed_preserves_bytes(&data_file, &valid_bytes[..10]);
    assert!(matches!(
        err,
        StoreError::Persistence(PersistenceError::Corrupt(_))
    ));

    // 2. Truncated payload.
    let err =
        assert_fail_closed_preserves_bytes(&data_file, &valid_bytes[..valid_bytes.len() - 3]);
    assert!(matches!(
        err,
        StoreError::Persistence(PersistenceError::Corrupt(_))
    ));

    // 3. Single-bit flip in payload (XXH64 checksum mismatch).
    let mut flipped = valid_bytes.clone();
    let last = flipped.len() - 1;
    flipped[last] ^= 0x01;
    let err = assert_fail_closed_preserves_bytes(&data_file, &flipped);
    assert!(matches!(
        err,
        StoreError::Persistence(PersistenceError::Corrupt(_))
    ));

    // 4. Schema version mismatch (valid checksum, wrong schema).
    let valid_payload = StateFile::decode_envelope(&valid_bytes, ISSUES_STORE_SCHEMA_VERSION)
        .unwrap()
        .to_vec();
    let wrong_schema = StateFile::encode_envelope(99, &valid_payload).unwrap();
    let err = assert_fail_closed_preserves_bytes(&data_file, &wrong_schema);
    assert!(matches!(
        err,
        StoreError::Persistence(PersistenceError::SchemaMismatch {
            expected: 1,
            actual: 99,
        })
    ));

    // 5. Trailing garbage bytes after CBOR payload inside a valid checksummed envelope.
    let mut with_trailing = valid_payload.clone();
    with_trailing.push(0xFF);
    let trailing_env =
        StateFile::encode_envelope(ISSUES_STORE_SCHEMA_VERSION, &with_trailing).unwrap();
    let err = assert_fail_closed_preserves_bytes(&data_file, &trailing_env);
    assert!(matches!(err, StoreError::Decode(_)));

    // 6. Structurally invalid snapshot (orphan comment referencing nonexistent issue).
    let bad_snapshot = IssueStoreSnapshot {
        issues: vec![Issue {
            id: IssueId(1),
            title: "Only issue".into(),
            state: IssueState::Open,
            priority: None,
            comment_count: 0,
        }],
        comments: vec![Comment {
            id: CommentId(1),
            issue_id: IssueId(99),
            author: "ghost".into(),
            body: "orphan".into(),
        }],
        next_issue_id: 2,
        next_comment_id: 2,
    };
    let bad_cbor = minicbor::to_vec(&bad_snapshot).unwrap();
    let bad_snap_env = StateFile::encode_envelope(ISSUES_STORE_SCHEMA_VERSION, &bad_cbor).unwrap();
    let err = assert_fail_closed_preserves_bytes(&data_file, &bad_snap_env);
    assert!(matches!(
        err,
        StoreError::InvalidSnapshot(SnapshotError::OrphanComment {
            comment_id: CommentId(1),
            issue_id: IssueId(99),
        })
    ));

    // 7. Missing file name (empty path or directory).
    assert!(IssueStore::open("").is_err());
    assert!(IssueStore::open(&tmp.dir).is_err());

    // 8. Oversized file (> MAX_STATE_FILE_BYTES + STATE_FILE_HEADER_SIZE) fails closed without touching disk.
    let huge_file = tmp.file("huge.nv");
    {
        let f = fs::File::create(&huge_file).unwrap();
        f.set_len((MAX_STATE_FILE_BYTES + STATE_FILE_HEADER_SIZE + 1) as u64)
            .unwrap();
    }
    let err = IssueStore::open(&huge_file).err().expect("oversized must fail");
    assert!(matches!(
        err,
        StoreError::Persistence(PersistenceError::PayloadTooLarge(_))
    ));
    assert_eq!(
        fs::metadata(&huge_file).unwrap().len(),
        (MAX_STATE_FILE_BYTES + STATE_FILE_HEADER_SIZE + 1) as u64
    );
    fs::remove_file(&huge_file).unwrap();

    // Confirm no `.corrupt` or `.tmp.*` files were created.
    assert_eq!(tmp.entries(), vec!["issues.nv"]);
}

fn sample_issue(id: u64, title: &str, comment_count: u32) -> Issue {
    Issue {
        id: IssueId(id),
        title: title.into(),
        state: IssueState::Open,
        priority: Some(2),
        comment_count,
    }
}

fn sample_comment(id: u64, issue_id: u64, body: &str) -> Comment {
    Comment {
        id: CommentId(id),
        issue_id: IssueId(issue_id),
        author: "alice".into(),
        body: body.into(),
    }
}

#[test]
fn snapshot_validation_rejects_every_structural_and_field_invariant_violation() {
    let cases: [(&str, IssueStoreSnapshot, SnapshotError); 16] = [
        (
            "zero issue id",
            IssueStoreSnapshot {
                issues: vec![sample_issue(0, "Zero", 0)],
                comments: vec![],
                next_issue_id: 1,
                next_comment_id: 1,
            },
            SnapshotError::ZeroIssueId,
        ),
        (
            "zero comment id",
            IssueStoreSnapshot {
                issues: vec![sample_issue(1, "One", 1)],
                comments: vec![sample_comment(0, 1, "bad")],
                next_issue_id: 2,
                next_comment_id: 1,
            },
            SnapshotError::ZeroCommentId,
        ),
        (
            "duplicate issue id",
            IssueStoreSnapshot {
                issues: vec![sample_issue(1, "First", 0), sample_issue(1, "Second", 0)],
                comments: vec![],
                next_issue_id: 2,
                next_comment_id: 1,
            },
            SnapshotError::DuplicateIssueId(IssueId(1)),
        ),
        (
            "duplicate case-insensitive issue title",
            IssueStoreSnapshot {
                issues: vec![sample_issue(1, "Alpha", 0), sample_issue(2, " alpha ", 0)],
                comments: vec![],
                next_issue_id: 3,
                next_comment_id: 1,
            },
            SnapshotError::DuplicateIssueTitle(IssueId(2)),
        ),
        (
            "duplicate comment id",
            IssueStoreSnapshot {
                issues: vec![sample_issue(1, "One", 2)],
                comments: vec![sample_comment(5, 1, "a"), sample_comment(5, 1, "b")],
                next_issue_id: 2,
                next_comment_id: 6,
            },
            SnapshotError::DuplicateCommentId(CommentId(5)),
        ),
        (
            "orphan comment",
            IssueStoreSnapshot {
                issues: vec![sample_issue(1, "One", 0)],
                comments: vec![sample_comment(1, 77, "orphan")],
                next_issue_id: 2,
                next_comment_id: 2,
            },
            SnapshotError::OrphanComment {
                comment_id: CommentId(1),
                issue_id: IssueId(77),
            },
        ),
        (
            "invalid next_issue_id below max+1",
            IssueStoreSnapshot {
                issues: vec![sample_issue(4, "Four", 0)],
                comments: vec![],
                next_issue_id: 4,
                next_comment_id: 1,
            },
            SnapshotError::InvalidNextIssueId {
                next_issue_id: 4,
                min_required: 5,
            },
        ),
        (
            "u64::MAX issue id overflows next_issue_id",
            IssueStoreSnapshot {
                issues: vec![sample_issue(u64::MAX, "Max", 0)],
                comments: vec![],
                next_issue_id: u64::MAX,
                next_comment_id: 1,
            },
            SnapshotError::InvalidNextIssueId {
                next_issue_id: u64::MAX,
                min_required: u64::MAX,
            },
        ),
        (
            "invalid next_comment_id below max+1",
            IssueStoreSnapshot {
                issues: vec![sample_issue(1, "One", 1)],
                comments: vec![sample_comment(3, 1, "hi")],
                next_issue_id: 2,
                next_comment_id: 3,
            },
            SnapshotError::InvalidNextCommentId {
                next_comment_id: 3,
                min_required: 4,
            },
        ),
        (
            "u64::MAX comment id overflows next_comment_id",
            IssueStoreSnapshot {
                issues: vec![sample_issue(1, "One", 1)],
                comments: vec![sample_comment(u64::MAX, 1, "max")],
                next_issue_id: 2,
                next_comment_id: u64::MAX,
            },
            SnapshotError::InvalidNextCommentId {
                next_comment_id: u64::MAX,
                min_required: u64::MAX,
            },
        ),
        (
            "comment_count mismatch",
            IssueStoreSnapshot {
                issues: vec![sample_issue(1, "One", 2)],
                comments: vec![sample_comment(1, 1, "only one")],
                next_issue_id: 2,
                next_comment_id: 2,
            },
            SnapshotError::CommentCountMismatch {
                issue_id: IssueId(1),
                recorded: 2,
                actual: 1,
            },
        ),
        (
            "empty issue title",
            IssueStoreSnapshot {
                issues: vec![sample_issue(1, "   ", 0)],
                comments: vec![],
                next_issue_id: 2,
                next_comment_id: 1,
            },
            SnapshotError::InvalidIssue {
                issue_id: IssueId(1),
                reason: "title must not be empty",
            },
        ),
        (
            "overlong issue title",
            IssueStoreSnapshot {
                issues: vec![sample_issue(1, &"x".repeat(201), 0)],
                comments: vec![],
                next_issue_id: 2,
                next_comment_id: 1,
            },
            SnapshotError::InvalidIssue {
                issue_id: IssueId(1),
                reason: "title must be <= 200 bytes",
            },
        ),
        (
            "invalid issue priority",
            IssueStoreSnapshot {
                issues: vec![Issue {
                    id: IssueId(1),
                    title: "Bad prio".into(),
                    state: IssueState::Open,
                    priority: Some(4),
                    comment_count: 0,
                }],
                comments: vec![],
                next_issue_id: 2,
                next_comment_id: 1,
            },
            SnapshotError::InvalidIssue {
                issue_id: IssueId(1),
                reason: "priority must be between 1 and 3",
            },
        ),
        (
            "empty comment body",
            IssueStoreSnapshot {
                issues: vec![sample_issue(1, "One", 1)],
                comments: vec![sample_comment(1, 1, "   ")],
                next_issue_id: 2,
                next_comment_id: 2,
            },
            SnapshotError::InvalidComment {
                comment_id: CommentId(1),
                reason: "comment body must not be empty",
            },
        ),
        (
            "empty comment author",
            IssueStoreSnapshot {
                issues: vec![sample_issue(1, "One", 1)],
                comments: vec![Comment {
                    id: CommentId(1),
                    issue_id: IssueId(1),
                    author: " ".into(),
                    body: "valid body".into(),
                }],
                next_issue_id: 2,
                next_comment_id: 2,
            },
            SnapshotError::InvalidComment {
                comment_id: CommentId(1),
                reason: "comment author must not be empty",
            },
        ),
    ];

    for (label, snap, expected) in cases {
        let actual = CoreIssueStore::from_snapshot(snap)
            .err()
            .unwrap_or_else(|| panic!("case `{label}` must fail"));
        assert_eq!(actual, expected, "case `{label}` mismatch");
    }

    // Runtime `u64::MAX` exhaustion in `create` and `add_comment` fails cleanly with `ApiError::Storage`.
    let exhausted_issues = CoreIssueStore::from_snapshot(IssueStoreSnapshot {
        issues: vec![sample_issue(1, "Existing", 0)],
        comments: vec![],
        next_issue_id: u64::MAX,
        next_comment_id: u64::MAX,
    })
    .unwrap();
    assert!(matches!(
        exhausted_issues.create(&CreateIssueInput {
            title: "Cannot overflow issue id".into(),
            priority: Some(1),
        }),
        Err(ApiError::Storage(_))
    ));
    assert!(matches!(
        exhausted_issues.add_comment(
            "alice",
            &AddCommentInput {
                issue_id: IssueId(1),
                body: "Cannot overflow comment id".into(),
            }
        ),
        Err(ApiError::Storage(_))
    ));
}

#[test]
fn concurrent_cold_open_never_clobbers_or_fails() {
    let tmp = TempDirGuard::new("cold-open-race");
    let data_file = tmp.file("race.nv");

    let handles: Vec<_> = (0..8)
        .map(|_| {
            let p = data_file.clone();
            std::thread::spawn(move || IssueStore::open(&p).expect("concurrent cold open"))
        })
        .collect();

    for h in handles {
        let store = h.join().expect("opener panicked");
        assert_eq!(store.stats().total, 3);
    }
    assert_eq!(tmp.entries(), vec!["race.nv"]);
}

#[test]
fn concurrent_mutations_stay_serialized_crash_atomic_and_leave_zero_temp_files() {
    let tmp = TempDirGuard::new("concurrent");
    let data_file = tmp.file("concurrent.nv");
    let store = IssueStore::open(&data_file).expect("open concurrent store");

    const THREADS: usize = 8;
    const PER_THREAD: usize = 6;

    let handles: Vec<_> = (0..THREADS)
        .map(|tid| {
            let store = store.clone();
            std::thread::spawn(move || {
                for i in 0..PER_THREAD {
                    let created = store
                        .create(&CreateIssueInput {
                            title: format!("Worker {tid} task {i}"),
                            priority: Some(((i % 3) + 1) as u8),
                        })
                        .expect("concurrent create");
                    store
                        .add_comment(
                            &format!("worker-{tid}"),
                            &AddCommentInput {
                                issue_id: created.id,
                                body: format!("comment {tid}-{i}"),
                            },
                        )
                        .expect("concurrent comment");
                    if i % 2 == 0 {
                        store
                            .close(&CloseIssueInput { id: created.id })
                            .expect("concurrent close");
                    }
                }
            })
        })
        .collect();

    for h in handles {
        h.join().expect("worker thread panicked");
    }

    let expected_stats = store.stats();
    let expected_issues = store.list(&IssueFilter::default());
    assert_eq!(expected_issues.len(), 3 + THREADS * PER_THREAD);
    assert_eq!(expected_stats.total as usize, 3 + THREADS * PER_THREAD);
    assert_eq!(
        expected_stats.total_comments as usize,
        1 + THREADS * PER_THREAD
    );

    // Drop in-memory store and reopen from disk: zero lost updates, zero leftover temp files.
    drop(store);
    assert_eq!(tmp.entries(), vec!["concurrent.nv"]);

    let reopened = IssueStore::open(&data_file).expect("reopen after concurrent writes");
    assert_eq!(reopened.stats(), expected_stats);
    assert_eq!(reopened.list(&IssueFilter::default()), expected_issues);
    for issue in &expected_issues {
        let comments = reopened.list_comments(issue.id).unwrap();
        assert_eq!(comments.len(), issue.comment_count as usize);
    }
}

#[tokio::test]
async fn failed_persist_rolls_back_returns_internal_500_and_recovers_monotonic_id() {
    let tmp = TempDirGuard::new("rollback");
    let data_file = tmp.file("issues.nv");
    let store = IssueStore::open(&data_file).expect("open store");
    let before_stats = store.stats();

    let server = build_issues_server(store.clone(), ["http://127.0.0.1:8080"]);
    let client = DirectTransport::strict_http(server)
        .with_bearer_token(DEMO_NATIVE_BEARER_TOKEN)
        .unwrap();

    // Replace the backing file with a directory so atomic rename over it fails cleanly.
    fs::remove_file(&data_file).unwrap();
    fs::create_dir(&data_file).unwrap();

    let err = call::<CreateIssue>(
        &client,
        &CreateIssueInput {
            title: "Must roll back on write failure".into(),
            priority: Some(1),
        },
    )
    .await
    .unwrap_err();
    assert!(
        matches!(
            err,
            RpcError::Domain {
                status: RpcStatus::Internal,
                error: ApiError::Storage(_),
            }
        ),
        "expected HTTP 500 Internal + ApiError::Storage, got {err:?}"
    );

    // In-memory state must remain untouched when disk persistence failed.
    assert_eq!(store.stats(), before_stats);
    assert!(store.get(IssueId(4)).is_err());
    assert_eq!(tmp.entries(), vec!["issues.nv"]);

    // Restore a writable path: next create succeeds and still receives monotonic IssueId(4).
    fs::remove_dir(&data_file).unwrap();
    let recovered = call::<CreateIssue>(
        &client,
        &CreateIssueInput {
            title: "Recovered after rollback".into(),
            priority: Some(2),
        },
    )
    .await
    .unwrap()
    .value;
    assert_eq!(recovered.id, IssueId(4));
    let reopened = IssueStore::open(&data_file).expect("reopen recovered store");
    assert_eq!(reopened.get(IssueId(4)).unwrap().title, "Recovered after rollback");
}

struct ChildGuard {
    child: std::process::Child,
    _stdout: std::io::BufReader<std::process::ChildStdout>,
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn spawn_issues_bin(args: &[&str], env_data_file: Option<&Path>) -> (ChildGuard, String) {
    use std::io::{BufRead as _, BufReader};

    let bin = env!("CARGO_BIN_EXE_nativeview-example-issues-server");
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .env("NV_ISSUES_BIND", "127.0.0.1:0")
        .env("NV_ISSUES_WASM_DIR", "")
        .env_remove("ISSUES_DATA_FILE")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(path) = env_data_file {
        cmd.env("ISSUES_DATA_FILE", path);
    }
    let mut child = cmd.spawn().expect("spawn issues server binary");
    let stdout = child.stdout.take().expect("capture stdout");
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    let origin = loop {
        line.clear();
        let n = reader.read_line(&mut line).expect("read server stdout");
        assert!(n > 0, "server exited before printing listen address");
        if let Some(rest) = line.split("listening on ").nth(1)
            && let Some(addr) = rest.split_whitespace().next()
        {
            break addr.to_owned();
        }
    };
    (
        ChildGuard {
            child,
            _stdout: reader,
        },
        origin,
    )
}

#[tokio::test]
async fn server_binary_persists_across_process_restart_via_cli_flag_and_env_var() {
    let tmp = TempDirGuard::new("bin-restart");
    let data_file = tmp.file("server.nv");

    // Process 1: launch with `--data-file <path>`, create an issue over real HTTP RPC, kill process.
    {
        let (_proc1, origin) = spawn_issues_bin(
            &["--data-file", data_file.to_str().expect("utf-8 path")],
            None,
        );
        let http = HyperTransport::new(&origin)
            .with_bearer_token(DEMO_NATIVE_BEARER_TOKEN)
            .unwrap();
        let created = call::<CreateIssue>(
            &http,
            &CreateIssueInput {
                title: "Survived process restart".into(),
                priority: Some(1),
            },
        )
        .await
        .unwrap()
        .value;
        assert_eq!(created.id, IssueId(4));
    }

    // Process 2: launch with `ISSUES_DATA_FILE=<path>` env var, verify issue #4 survived!
    {
        let (_proc2, origin) = spawn_issues_bin(&[], Some(&data_file));
        let http = HyperTransport::new(&origin)
            .with_bearer_token(DEMO_NATIVE_BEARER_TOKEN)
            .unwrap();
        let loaded = call::<GetIssue>(&http, &IssueId(4)).await.unwrap().value;
        assert_eq!(loaded.title, "Survived process restart");
        assert_eq!(loaded.priority, Some(1));
    }
}
