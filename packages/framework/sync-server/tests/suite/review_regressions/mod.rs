//! Targeted regression tests covering every P0/P1/P2 finding from the Slice 3 4-lens review.

use core::pin::Pin;
use core::sync::atomic::{AtomicBool, Ordering};
use core::task::{Context, Poll};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures_util::{SinkExt as _, StreamExt as _};
use http::header::{
    ACCESS_CONTROL_ALLOW_ORIGIN, AUTHORIZATION, CONTENT_TYPE, COOKIE, LOCATION, ORIGIN, SET_COOKIE,
};
use http::{HeaderMap, Method, Request, StatusCode, Version};
use http_body_util::Full;
use hyper::body::{Body, Frame};
use hyper::service::Service;
use nativeview_abi::SurfaceId;
use nativeview_backend_web::{StreamingError, StreamingMode, WebBackend};
use nativeview_crdt::{
    CrdtRecord, CrdtValue, HlcTimestamp, NvCrdtDelta, OpId, PeerId, VersionVector,
};
use nativeview_rpc::{
    procedures, CborCodec, DomainStatus, FieldErrors, FormDecode, FormPairs, RpcStatus,
    CONTENT_TYPE_FORM_URLENCODED,
};
use nativeview_server::{
    AnonymousAuth, AuthError, AuthResolver, CorsPolicy, CsrfPolicy, Cx, RpcRegistry, Server,
    ServerConfig,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_sync::{
    encode_single_presence_into, PeerRole, PresenceEntryHeader, PresenceEntryRef,
    PresenceFrameView, PresenceOp, RoomConfig, RoomId, RoomStatus, SessionId, SyncBody, SyncError,
    SyncFrame, SyncKey, PRESENCE_SINGLE_UPDATE_BUF_LEN, RESERVED_SERVER_PEER_MIN,
    SYNC_FLAG_FULL_SNAPSHOT,
};
use nativeview_sync_view::{use_synced_state, LiveSlot, RoomHandle, RoomProvider};
use nativeview_sync_server::{
    HtmlDsdConfig, HtmlDsdProjection, PresenceSubscription, RoomRegistry, RoomUiEvent,
    SyncLiveHttpConfig, SyncLiveHttpService, SyncPresenceTickScratch, SyncWireServer,
    SyncWireServerConfig, UiHostAppFactory, UiHostControl, UiHostPool, UiHostPoolConfig,
    UiProjection, WireSyncTransport, DEFAULT_LIVE_SESSION_COOKIE, DEFAULT_LIVE_SESSION_QUERY,
};
use nativeview_tables::tables::{DebugId, TextContent, Visual};
use nativeview_view::{Node, ReactiveSurface, Text};
use nativeview_web_html::{StreamBoundary, StreamSlotRole};
use nativeview_wire::{
    generate_bearer_token, NvWireChannel, NvWireClient, NvWireClientConfig, NvWireFrame,
    NvWireKind, NvWireServer, NvWireServerConfig, NvWireTransportKind, NvWireUri,
    ReconnectConfig,
};

const TITLE_KEY: SyncKey<String> = SyncKey::of("reg.title");

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1)
}

fn quic_uri(port: u16, token: &str, cert_sha: [u8; 32]) -> NvWireUri {
    NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: Some(port),
        wss_port: None,
        token: token.to_owned(),
        cert_sha256: Some(cert_sha),
        transport: NvWireTransportKind::Quic,
        path: "/nativeview-wire".to_owned(),
        width: None,
        height: None,
    }
}

fn simple_factory() -> UiHostAppFactory {
    Arc::new(|room: RoomHandle| {
        ReactiveSurface::new(SurfaceId::from_raw(1).expect("surface 1"), move || {
            RoomProvider::new(room, || {
                let title = use_synced_state(TITLE_KEY, || "Init".to_owned());
                Node::new().child(
                    LiveSlot::new("main").child(Text(move || format!("title={}", *title.get()))),
                )
            })
        })
    })
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct TitleForm {
    #[n(0)]
    title: String,
}

impl FormDecode for TitleForm {
    fn from_form(form: &FormPairs) -> Result<Self, FieldErrors> {
        let mut errs = FieldErrors::new();
        let title = form.get("title").unwrap_or("").trim().to_owned();
        if title.is_empty() {
            errs.push("title", "required");
        }
        errs.into_result(Self { title })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct OkRes {
    #[n(0)]
    ok: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum DemoErr {
    #[n(0)]
    Failed,
}

impl DomainStatus for DemoErr {
    fn rpc_status(&self) -> RpcStatus {
        RpcStatus::Unavailable
    }
}

procedures! {
    action UpdateTitle = "reg.v1.Room/UpdateTitle" (TitleForm) -> OkRes, DemoErr;
    action PingRpc = "reg.v1.Room/Ping" (TitleForm) -> OkRes, DemoErr;
}

/// Body recording whether any server code attempted to poll a single byte from it.
struct TrackedUnpolledBody {
    polled: Arc<AtomicBool>,
}

impl Body for TrackedUnpolledBody {
    type Data = Bytes;
    type Error = &'static str;

    fn poll_frame(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        self.polled.store(true, Ordering::Release);
        Poll::Ready(Some(Err("body must not be polled when preflight fails")))
    }
}

fn extract_set_cookie_value(
    resp: &http::Response<nativeview_http_hyper::HttpBody>,
    name: &str,
) -> Option<String> {
    let prefix = format!("{name}=");
    for val in resp.headers().get_all(SET_COOKIE) {
        if let Ok(s) = val.to_str()
            && let Some(rest) = s.strip_prefix(&prefix)
        {
            let value = rest.split(';').next().unwrap_or("");
            return Some(value.to_owned());
        }
    }
    None
}


mod auth_and_isolation;
mod registry_and_forms;
mod resilience_and_shutdown;
