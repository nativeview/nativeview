//! Real `wasm32-wasip2` HTTP Component Model fixture wiring `nve-example-issues-api` +
//! sans-I/O `nve-server` + `nve-http-wasip2` via `export_nve_wasip2_handler!`.

use core::cell::OnceCell;
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use http::HeaderMap;
use nve_example_issues_api::{
    AddComment, AddCommentInput, ApiError, CloseIssue, CloseIssueInput, Comment, CommentId,
    CreateIssue, CreateIssueInput, GetIssue, GetWorkspaceStats, Issue, IssueFilter, IssueId,
    IssueState, ListComments, ListIssues, RenameIssue, RenameIssueInput, StatsRequest,
    WorkspaceStats,
};
use nve_rpc::{BoxFuture, FieldErrors};
use nve_server::{
    extract_credential, AuthCredential, AuthError, AuthResolver, CorsPolicy, CsrfPolicy, Cx,
    RpcRegistry, Server, ServerConfig,
};

pub const SESSION_COOKIE_NAME: &str = "nve_issues_session";
pub const DEMO_WEB_COOKIE_TOKEN: &str = "web-demo-session";
pub const DEMO_NATIVE_BEARER_TOKEN: &str = "native-demo-bearer";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdgeActor {
    pub username: String,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct EdgeAuth;

impl EdgeAuth {
    fn resolve_sync(headers: &HeaderMap) -> Result<EdgeActor, AuthError> {
        match extract_credential(headers, SESSION_COOKIE_NAME) {
            AuthCredential::Bearer(DEMO_NATIVE_BEARER_TOKEN) => Ok(EdgeActor {
                username: "edge-bearer-alice".to_owned(),
            }),
            AuthCredential::Cookie(DEMO_WEB_COOKIE_TOKEN) => Ok(EdgeActor {
                username: "edge-cookie-bob".to_owned(),
            }),
            AuthCredential::Bearer(_) | AuthCredential::Cookie(_) => {
                Err(AuthError::unauthenticated("invalid session credentials"))
            }
            AuthCredential::None => Err(AuthError::unauthenticated("authentication required")),
        }
    }
}

impl AuthResolver<EdgeIssueStore, EdgeActor> for EdgeAuth {
    #[inline]
    fn try_resolve_sync(
        &self,
        _state: &EdgeIssueStore,
        headers: &HeaderMap,
    ) -> Option<Result<EdgeActor, AuthError>> {
        Some(Self::resolve_sync(headers))
    }

    fn resolve<'a>(
        &'a self,
        _state: &'a EdgeIssueStore,
        headers: &'a HeaderMap,
    ) -> BoxFuture<'a, Result<EdgeActor, AuthError>> {
        let resolved = Self::resolve_sync(headers);
        Box::pin(async move { resolved })
    }
}

struct StoreData {
    issues: BTreeMap<IssueId, Issue>,
    comments: BTreeMap<IssueId, Vec<Comment>>,
    next_issue_id: u64,
    next_comment_id: u64,
}

/// Zero-Tokio in-memory store backing the WASI P2 edge component fixture.
#[derive(Clone)]
pub struct EdgeIssueStore {
    inner: Arc<RwLock<StoreData>>,
}

impl Default for EdgeIssueStore {
    fn default() -> Self {
        Self::seeded()
    }
}

fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() {
        return true;
    }
    if nb.len() > hb.len() {
        return false;
    }
    hb.windows(nb.len()).any(|w| w.eq_ignore_ascii_case(nb))
}

impl EdgeIssueStore {
    pub fn seeded() -> Self {
        let mut issues = BTreeMap::new();
        let mut comments = BTreeMap::new();

        issues.insert(
            IssueId(1),
            Issue {
                id: IssueId(1),
                title: "Wire minicbor RPC over WASI P2 incoming-handler".into(),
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
                body: "Zero-Tokio WASI Preview 2 component is live.".into(),
            }],
        );
        issues.insert(
            IssueId(2),
            Issue {
                id: IssueId(2),
                title: "Verify bounded streaming reads and 64 KiB+ chunked writes".into(),
                state: IssueState::Open,
                priority: Some(2),
                comment_count: 0,
            },
        );

        Self {
            inner: Arc::new(RwLock::new(StoreData {
                issues,
                comments,
                next_issue_id: 3,
                next_comment_id: 2,
            })),
        }
    }

    pub fn list(&self, filter: &IssueFilter) -> Vec<Issue> {
        let needle = filter
            .query
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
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
                if let Some(q) = needle
                    && !contains_ascii_ci(&issue.title, q)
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

    pub fn stats(&self) -> WorkspaceStats {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        WorkspaceStats::from_issues(guard.issues.values())
    }

    pub fn create(&self, input: &CreateIssueInput) -> Result<Issue, ApiError> {
        input.validate().map_err(ApiError::Validation)?;
        let trimmed = input.title.trim();
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        if guard
            .issues
            .values()
            .any(|existing| existing.title.eq_ignore_ascii_case(trimmed))
        {
            let mut errs = FieldErrors::new();
            errs.push("title", "an issue with this title already exists");
            return Err(ApiError::Validation(errs));
        }
        let id = IssueId(guard.next_issue_id);
        guard.next_issue_id = guard.next_issue_id.saturating_add(1);
        let issue = Issue {
            id,
            title: trimmed.to_owned(),
            state: IssueState::Open,
            priority: input.priority,
            comment_count: 0,
        };
        guard.issues.insert(id, issue.clone());
        Ok(issue)
    }

    pub fn close(&self, input: &CloseIssueInput) -> Result<Issue, ApiError> {
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        let issue = guard
            .issues
            .get_mut(&input.id)
            .ok_or(ApiError::NotFound(input.id))?;
        issue.state = IssueState::Closed;
        Ok(issue.clone())
    }

    pub fn rename(&self, input: &RenameIssueInput) -> Result<Issue, ApiError> {
        input.validate().map_err(ApiError::Validation)?;
        let trimmed = input.title.trim();
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        let issue = guard
            .issues
            .get_mut(&input.id)
            .ok_or(ApiError::NotFound(input.id))?;
        issue.title = trimmed.to_owned();
        Ok(issue.clone())
    }

    pub fn add_comment(&self, author: &str, input: &AddCommentInput) -> Result<Comment, ApiError> {
        input.validate().map_err(ApiError::Validation)?;
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        if !guard.issues.contains_key(&input.issue_id) {
            return Err(ApiError::NotFound(input.issue_id));
        }
        let id = CommentId(guard.next_comment_id);
        guard.next_comment_id = guard.next_comment_id.saturating_add(1);
        let comment = Comment {
            id,
            issue_id: input.issue_id,
            author: author.to_owned(),
            body: input.body.trim().to_owned(),
        };
        guard
            .comments
            .entry(input.issue_id)
            .or_default()
            .push(comment.clone());
        if let Some(issue) = guard.issues.get_mut(&input.issue_id) {
            issue.comment_count = issue.comment_count.saturating_add(1);
        }
        Ok(comment)
    }
}

pub type EdgeIssuesServer = Server<EdgeIssueStore, EdgeActor, EdgeAuth>;

/// Builds the full sans-I/O `nve-server` instance for the WASI P2 issues component.
pub fn build_edge_issues_server() -> EdgeIssuesServer {
    let mut reg = RpcRegistry::<EdgeIssueStore, EdgeActor>::builder();

    reg.register::<ListIssues, _, _>(
        |cx: Cx<EdgeIssueStore, EdgeActor>, filter: IssueFilter| async move {
            Ok(cx.state.list(&filter))
        },
    );
    reg.register::<GetIssue, _, _>(|cx: Cx<EdgeIssueStore, EdgeActor>, id: IssueId| async move {
        cx.state.get(id)
    });
    reg.register::<ListComments, _, _>(
        |cx: Cx<EdgeIssueStore, EdgeActor>, id: IssueId| async move { cx.state.list_comments(id) },
    );
    reg.register::<GetWorkspaceStats, _, _>(
        |cx: Cx<EdgeIssueStore, EdgeActor>, _req: StatsRequest| async move { Ok(cx.state.stats()) },
    );
    reg.register_with_form::<CreateIssue, _, _>(
        |cx: Cx<EdgeIssueStore, EdgeActor>, input: CreateIssueInput| async move {
            cx.state.create(&input)
        },
    );
    reg.register_with_form::<CloseIssue, _, _>(
        |cx: Cx<EdgeIssueStore, EdgeActor>, input: CloseIssueInput| async move {
            cx.state.close(&input)
        },
    );
    reg.register_with_form::<RenameIssue, _, _>(
        |cx: Cx<EdgeIssueStore, EdgeActor>, input: RenameIssueInput| async move {
            cx.state.rename(&input)
        },
    );
    reg.register_with_form::<AddComment, _, _>(
        |cx: Cx<EdgeIssueStore, EdgeActor>, input: AddCommentInput| async move {
            cx.state.add_comment(&cx.principal.username, &input)
        },
    );

    let config = ServerConfig::default()
        .with_form_route::<CreateIssue>("/issues/create", "/issues")
        .with_form_route::<CloseIssue>("/issues/close", "/issues")
        .with_form_route::<RenameIssue>("/issues/rename", "/issues")
        .with_form_route::<AddComment>("/issues/comment", "/issues")
        .with_cors(CorsPolicy::allow_origins([
            "http://127.0.0.1:8080",
            "http://localhost:8080",
        ]));

    Server::new(
        EdgeIssueStore::seeded(),
        reg.build(),
        EdgeAuth,
        CsrfPolicy::allow_origins(["http://127.0.0.1:8080", "http://localhost:8080"]),
        config,
    )
}

/// Cached singleton server instance shared across incoming WASI P2 requests.
///
/// Uses `thread_local! { OnceCell<_> }` + O(1) `Arc::clone` because `nve_server::Server` is
/// intentionally `?Send + ?Sync` on `wasm32` targets.
pub fn edge_server() -> EdgeIssuesServer {
    thread_local! {
        static SERVER: OnceCell<EdgeIssuesServer> = const { OnceCell::new() };
    }
    SERVER.with(|cell| cell.get_or_init(build_edge_issues_server).clone())
}

nve_http_wasip2::export_nve_wasip2_handler!(edge_server);

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use http::Method;
    use nve_http_wasip2::testing::MockWasiExchange;
    use nve_http_wasip2::{handle_exchange, WasiHttpConfig, WasiMethod};
    use nve_rpc::{CborCodec, RpcCodec, CONTENT_TYPE_CBOR, HEADER_INVALIDATE};

    use super::*;

    #[test]
    fn edge_issues_server_handles_cbor_list_create_and_preflight_rejection() {
        let server = build_edge_issues_server();
        let cfg = WasiHttpConfig::new();

        // 1. List seeded issues.
        let mut list_req = Vec::new();
        CborCodec::default()
            .encode_into(&IssueFilter::default(), &mut list_req)
            .unwrap();
        let (ex, handle) = MockWasiExchange::new(
            WasiMethod::Standard(Method::POST),
            Some("/rpc/issues.v1.Issues/List"),
        );
        let ex = ex
            .with_header("content-type", CONTENT_TYPE_CBOR)
            .with_header("authorization", format!("Bearer {DEMO_NATIVE_BEARER_TOKEN}"))
            .with_body(list_req);
        handle_exchange(&server, ex, cfg).unwrap();
        let rep = handle.report();
        assert!(rep.invariant_violations().is_empty());
        assert_eq!(rep.status, Some(200));
        let issues: Vec<Issue> = CborCodec::default().decode_bounded(&rep.body).unwrap();
        assert_eq!(issues.len(), 2);

        // 2. Create issue emits Nve-Invalidate header.
        let mut create_req = Vec::new();
        CborCodec::default()
            .encode_into(
                &CreateIssueInput {
                    title: "Edge WASI P2 issue".to_owned(),
                    priority: Some(1),
                },
                &mut create_req,
            )
            .unwrap();
        let (ex, handle) = MockWasiExchange::new(
            WasiMethod::Standard(Method::POST),
            Some("/rpc/issues.v1.Issues/Create"),
        );
        let ex = ex
            .with_header("content-type", CONTENT_TYPE_CBOR)
            .with_header("authorization", format!("Bearer {DEMO_NATIVE_BEARER_TOKEN}"))
            .with_body(create_req);
        handle_exchange(&server, ex, cfg).unwrap();
        let rep = handle.report();
        assert!(rep.invariant_violations().is_empty());
        assert_eq!(rep.status, Some(200));
        assert_eq!(rep.header_values(HEADER_INVALIDATE).len(), 1);

        // 3. Unauthenticated request rejects before consuming body.
        let (ex, handle) = MockWasiExchange::new(
            WasiMethod::Standard(Method::POST),
            Some("/rpc/issues.v1.Issues/List"),
        );
        let ex = ex
            .with_header("content-type", CONTENT_TYPE_CBOR)
            .with_header("origin", "http://127.0.0.1:8080")
            .with_body(vec![0xa0]);
        handle_exchange(&server, ex, cfg).unwrap();
        let rep = handle.report();
        assert!(rep.invariant_violations().is_empty());
        assert_eq!(rep.status, Some(401));
        assert!(!rep.body_consumed);
    }
}
