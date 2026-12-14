//! Live loopback E2E, concurrency, cancellation, multi-client push invalidation, reconnect
//! catch-up, backpressure coalescing, authorization, and adversarial wire-codec suites for
//! `nativeview-rpc-wire`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nativeview_http_hyper::{serve_rpc_with_shutdown, HyperTransport};
use nativeview_query::{QueryClient, QueryOptions};
use nativeview_rpc::{
    call, procedures, DomainStatus, ProcId, ReplyKind, RpcError, RpcStatus, Tag64,
    TransportErrorKind,
};
use nativeview_rpc_wire::{
    attach_query_client, encode_push_invalidate_into, encode_push_subscribe_into,
    encode_push_sync_into, encode_rpc_call_into, encode_rpc_cancel, encode_rpc_reply_into,
    CatchUpOutcome, PushInvalidateView, PushMessageView, RpcCallView, RpcMessageView, RpcReplyView,
    TagInvalidationHub, TagInvalidationHubConfig, WireCodecError, WireRpcServer,
    WireRpcServerConfig, WireTransport, WireTransportConfig, CATCHUP_RING_LEN,
    MAX_PUSH_DELTA_TAGS, MAX_PUSH_INVALIDATE_TAGS, MAX_PUSH_SYNC_TAGS, MAX_RPC_CALL_HEADERS,
    MAX_RPC_HEADER_NAME_BYTES, MAX_RPC_HEADER_VALUE_BYTES, MAX_RPC_REPLY_TAGS,
    PUSH_INVALIDATE_FLAG_ALL, RPC_REPLY_FLAG_HAS_MORE_CHUNKS, RPC_REPLY_FLAG_INVALIDATE_ALL,
};
use nativeview_server::{
    extract_bearer_token_strict, AuthError, AuthResolver, CsrfPolicy, Cx, RpcRegistry, Server,
    ServerConfig,
};
use nativeview_wire::{
    generate_bearer_token, NvWireChannel, NvWireClient, NvWireClientConfig, NvWireFrame,
    NvWireKind, NvWireServer, NvWireServerConfig, NvWireTransportKind, NvWireUri,
    ReconnectConfig, ReconnectingWireClient, WireInboundItem,
};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct Issue {
    #[n(0)]
    id: u64,
    #[n(1)]
    title: String,
    #[n(2)]
    author: String,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct SlowReq {
    #[n(0)]
    id: u64,
    #[n(1)]
    delay_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct CreateIssueReq {
    #[n(0)]
    title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum DemoErr {
    #[n(0)]
    EmptyTitle,
}

impl DomainStatus for DemoErr {
    fn rpc_status(&self) -> RpcStatus {
        RpcStatus::Unprocessable
    }
}

procedures! {
    query ListIssues = "demo.v1.Issues/List" (u64) -> Vec<Issue>, DemoErr,
        tags |_req, sink| { sink.push(Tag64::of("issues.list")); };
    query GetItem = "demo.v1.Items/Get" (u64) -> String, DemoErr,
        tags |id, sink| { sink.push(Tag64::keyed("item", *id)); };
    query SlowEcho = "demo.v1.Test/SlowEcho" (SlowReq) -> u64, DemoErr;
    query WhoAmI = "demo.v1.Auth/WhoAmI" (()) -> String, DemoErr;
    query BigReply = "demo.v1.Test/BigReply" (u32) -> Vec<u8>, DemoErr;
    action CreateIssue = "demo.v1.Issues/Create" (CreateIssueReq) -> Issue, DemoErr,
        invalidates |_req, sink| { sink.push(Tag64::of("issues.list")); };
}

#[derive(Clone, Default)]
struct AppState {
    issues: Arc<Mutex<Vec<Issue>>>,
    slow_started: Arc<AtomicUsize>,
    slow_aborted: Arc<AtomicUsize>,
    slow_finished: Arc<AtomicUsize>,
}

struct AbortProbe {
    aborted: Arc<AtomicUsize>,
    completed: bool,
}

impl Drop for AbortProbe {
    fn drop(&mut self) {
        if !self.completed {
            self.aborted.fetch_add(1, Ordering::AcqRel);
        }
    }
}

#[derive(Clone)]
struct BearerPrincipalAuth;

impl AuthResolver<AppState, String> for BearerPrincipalAuth {
    fn try_resolve_sync(
        &self,
        _state: &AppState,
        headers: &http::HeaderMap,
    ) -> Option<Result<String, AuthError>> {
        match extract_bearer_token_strict(headers) {
            Ok(Some(tok)) if tok.starts_with("user_") || tok.starts_with("tok_") => {
                Some(Ok(tok.to_owned()))
            }
            Ok(Some(_)) => Some(Err(AuthError::unauthenticated("unknown bearer principal"))),
            Ok(None) => Some(Err(AuthError::unauthenticated("missing bearer token"))),
            Err(_) => Some(Err(AuthError::unauthenticated("malformed bearer header"))),
        }
    }

    fn resolve<'a>(
        &'a self,
        state: &'a AppState,
        headers: &'a http::HeaderMap,
    ) -> nativeview_rpc::BoxFuture<'a, Result<String, AuthError>> {
        let res = self
            .try_resolve_sync(state, headers)
            .unwrap_or_else(|| Err(AuthError::unauthenticated("missing bearer token")));
        Box::pin(async move { res })
    }
}

fn build_demo_server(
    state: AppState,
    config: ServerConfig,
) -> Server<AppState, String, BearerPrincipalAuth> {
    let mut reg = RpcRegistry::<AppState, String>::builder();
    reg.register::<ListIssues, _, _>(|cx: Cx<AppState, String>, _page: u64| async move {
        Ok(cx
            .state
            .issues
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone())
    });
    reg.register::<GetItem, _, _>(|cx: Cx<AppState, String>, id: u64| async move {
        Ok(format!("item-{id}-{}", cx.principal))
    });
    reg.register::<WhoAmI, _, _>(|cx: Cx<AppState, String>, (): ()| async move {
        Ok(cx.principal)
    });
    reg.register::<BigReply, _, _>(|_cx: Cx<AppState, String>, len: u32| async move {
        Ok(vec![0xABu8; len as usize])
    });
    reg.register::<SlowEcho, _, _>(|cx: Cx<AppState, String>, req: SlowReq| async move {
        cx.state.slow_started.fetch_add(1, Ordering::AcqRel);
        let mut probe = AbortProbe {
            aborted: Arc::clone(&cx.state.slow_aborted),
            completed: false,
        };
        if req.delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(req.delay_ms)).await;
        }
        probe.completed = true;
        cx.state.slow_finished.fetch_add(1, Ordering::AcqRel);
        Ok(req.id)
    });
    reg.register::<CreateIssue, _, _>(|cx: Cx<AppState, String>, req: CreateIssueReq| async move {
        if req.title.trim().is_empty() {
            return Err(DemoErr::EmptyTitle);
        }
        let mut guard = cx.state.issues.lock().unwrap_or_else(|e| e.into_inner());
        let id = (guard.len() as u64) + 1;
        let issue = Issue {
            id,
            title: req.title,
            author: cx.principal,
        };
        guard.push(issue.clone());
        Ok(issue)
    });
    Server::new(
        state,
        reg.build(),
        BearerPrincipalAuth,
        CsrfPolicy::allow_origins(["http://127.0.0.1"]),
        config,
    )
}

async fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    pred()
}


mod pipelining;
mod reconnect;
mod security_and_backpressure;
mod transport;
