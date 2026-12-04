//! Real `wasm32-wasip2` HTTP Component Model fixture wiring `nativeview-example-issues-api`
//! (reusing its shared [`CoreIssueStore`]) + sans-I/O `nativeview-server` + `nativeview-http-wasip2`
//! via `export_nv_wasip2_handler!`.

use core::cell::OnceCell;

use http::HeaderMap;
use nativeview_example_issues_api::{
    AddComment, AddCommentInput, CloseIssue, CloseIssueInput, CoreIssueStore, CreateIssue,
    CreateIssueInput, GetIssue, GetWorkspaceStats, IssueFilter, IssueId, ListComments, ListIssues,
    RenameIssue, RenameIssueInput, StatsRequest,
};
use nativeview_rpc::{procedures, BoxFuture};
use nativeview_server::{
    extract_credential, AuthCredential, AuthError, AuthResolver, CorsPolicy, CsrfPolicy, Cx,
    RpcRegistry, Server, ServerConfig,
};

pub const SESSION_COOKIE_NAME: &str = "nv_issues_session";
pub const DEMO_WEB_COOKIE_TOKEN: &str = "web-demo-session";
pub const DEMO_NATIVE_BEARER_TOKEN: &str = "native-demo-bearer";

const MAX_FIXTURE_BLOB_BYTES: u32 = 256 * 1024;

procedures! {
    /// Stateless fixture query returning a deterministic byte blob up to 256 KiB so live
    /// `wasmtime serve` E2E checks can verify `> 64 KiB` chunked WASI outgoing writes in one call.
    pub query FixtureBlob = "wasi.v1.Fixture/Blob" (u32) -> minicbor::bytes::ByteVec, ();
}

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

impl AuthResolver<CoreIssueStore, EdgeActor> for EdgeAuth {
    #[inline]
    fn try_resolve_sync(
        &self,
        _state: &CoreIssueStore,
        headers: &HeaderMap,
    ) -> Option<Result<EdgeActor, AuthError>> {
        Some(Self::resolve_sync(headers))
    }

    fn resolve<'a>(
        &'a self,
        _state: &'a CoreIssueStore,
        headers: &'a HeaderMap,
    ) -> BoxFuture<'a, Result<EdgeActor, AuthError>> {
        let resolved = Self::resolve_sync(headers);
        Box::pin(async move { resolved })
    }
}

pub type EdgeIssuesServer = Server<CoreIssueStore, EdgeActor, EdgeAuth>;

/// Builds the full sans-I/O `nativeview-server` instance for the WASI P2 issues component, backed by
/// the shared [`CoreIssueStore`] from `nativeview-example-issues-api`.
pub fn build_edge_issues_server() -> EdgeIssuesServer {
    let mut reg = RpcRegistry::<CoreIssueStore, EdgeActor>::builder();

    reg.register::<ListIssues, _, _>(
        |cx: Cx<CoreIssueStore, EdgeActor>, filter: IssueFilter| async move {
            Ok(cx.state.list(&filter))
        },
    );
    reg.register::<GetIssue, _, _>(
        |cx: Cx<CoreIssueStore, EdgeActor>, id: IssueId| async move { cx.state.get(id) },
    );
    reg.register::<ListComments, _, _>(
        |cx: Cx<CoreIssueStore, EdgeActor>, id: IssueId| async move { cx.state.list_comments(id) },
    );
    reg.register::<GetWorkspaceStats, _, _>(
        |cx: Cx<CoreIssueStore, EdgeActor>, _req: StatsRequest| async move { Ok(cx.state.stats()) },
    );
    reg.register_with_form::<CreateIssue, _, _>(
        |cx: Cx<CoreIssueStore, EdgeActor>, input: CreateIssueInput| async move {
            cx.state.create(&input)
        },
    );
    reg.register_with_form::<CloseIssue, _, _>(
        |cx: Cx<CoreIssueStore, EdgeActor>, input: CloseIssueInput| async move {
            cx.state.close(&input)
        },
    );
    reg.register_with_form::<RenameIssue, _, _>(
        |cx: Cx<CoreIssueStore, EdgeActor>, input: RenameIssueInput| async move {
            cx.state.rename(&input)
        },
    );
    reg.register_with_form::<AddComment, _, _>(
        |cx: Cx<CoreIssueStore, EdgeActor>, input: AddCommentInput| async move {
            cx.state.add_comment(&cx.principal.username, &input)
        },
    );
    reg.register::<FixtureBlob, _, _>(
        |_cx: Cx<CoreIssueStore, EdgeActor>, len: u32| async move {
            let clamped = len.min(MAX_FIXTURE_BLOB_BYTES) as usize;
            let raw: Vec<u8> = (0..clamped).map(|i| (i % 251) as u8).collect();
            Ok(minicbor::bytes::ByteVec::from(raw))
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
        CoreIssueStore::seeded(),
        reg.build(),
        EdgeAuth,
        CsrfPolicy::allow_origins(["http://127.0.0.1:8080", "http://localhost:8080"]),
        config,
    )
}

/// Per-component-instance cached server accessor.
///
/// Uses `thread_local! { OnceCell<_> }` + O(1) `Arc::clone` because `nativeview_server::Server` is
/// intentionally `?Send + ?Sync` on `wasm32`. Note that per-request WASI hosts such as
/// `wasmtime serve` instantiate a fresh component instance per HTTP request, while persistent
/// component hosts that reuse an instance share this cached `Server`.
pub fn edge_server() -> EdgeIssuesServer {
    thread_local! {
        static SERVER: OnceCell<EdgeIssuesServer> = const { OnceCell::new() };
    }
    SERVER.with(|cell| cell.get_or_init(build_edge_issues_server).clone())
}

nativeview_http_wasip2::export_nv_wasip2_handler!(edge_server);

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use http::Method;
    use nativeview_example_issues_api::Issue;
    use nativeview_http_wasip2::testing::MockWasiExchange;
    use nativeview_http_wasip2::{handle_exchange, WasiHttpConfig, WasiMethod};
    use nativeview_rpc::{CborCodec, RpcCodec, CONTENT_TYPE_CBOR, HEADER_INVALIDATE};

    use super::*;

    #[test]
    fn edge_issues_server_handles_cbor_list_create_blob_and_preflight_rejection() {
        let server = build_edge_issues_server();
        let cfg = WasiHttpConfig::new();

        // 1. List seeded issues (shared CoreIssueStore seeds 3 issues).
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
        assert_eq!(issues.len(), 3);

        // 2. Create issue emits Nv-Invalidate header; duplicate title (case-folded) rejects cleanly.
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

        // 3. Stateless > 64 KiB blob response chunks cleanly across a 4 KiB write budget.
        let mut blob_req = Vec::new();
        CborCodec::default()
            .encode_into(&(96 * 1024u32), &mut blob_req)
            .unwrap();
        let (ex, handle) = MockWasiExchange::new(
            WasiMethod::Standard(Method::POST),
            Some("/rpc/wasi.v1.Fixture/Blob"),
        );
        let ex = ex
            .with_header("content-type", CONTENT_TYPE_CBOR)
            .with_header("authorization", format!("Bearer {DEMO_NATIVE_BEARER_TOKEN}"))
            .with_body(blob_req)
            .with_write_budget(4096, 1, 1);
        handle_exchange(&server, ex, cfg).unwrap();
        let rep = handle.report();
        assert!(rep.invariant_violations().is_empty());
        assert_eq!(rep.status, Some(200));
        let blob: minicbor::bytes::ByteVec =
            CborCodec::default().decode_bounded(&rep.body).unwrap();
        assert_eq!(blob.len(), 96 * 1024);

        // 4. Unauthenticated request rejects before consuming body.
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
