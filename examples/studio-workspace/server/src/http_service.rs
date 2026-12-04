//! HTTP/2 + FormRoute RPC service, WSS origin policy, and TLS 1.3 ALPN configuration for
//! `studio-sync-server`.

use core::convert::Infallible;
use core::future::Future;
use core::pin::Pin;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use http::{Method, Request, Response, StatusCode};
use hyper::body::Incoming;
use hyper::service::Service;
use nativeview_backend_web::WebBackend;
use nativeview_http_hyper::HttpBody;
use nativeview_rpc::{CborCodec, DomainStatus, FieldErrors, FormDecode, FormPairs, RpcStatus, procedures};
use nativeview_server::{AnonymousAuth, CsrfPolicy, Cx, RpcRegistry, Server, ServerConfig};
use nativeview_sync::RoomId;
use nativeview_sync_server::{
    HtmlDsdConfig, RoomRegistry, SyncLiveHttpConfig, SyncLiveHttpService, SyncWireServer,
    UiHostPool, ViewUiHostAppFactory,
};
use nativeview_wire::{
    NvDevCertificate, WsUpgradeDecision, WsUpgradePolicy, ensure_crypto_provider, ws_http,
};

use nativeview_studio_workspace::{
    LIVE_ADD_NOTE_PATH, LIVE_UPDATE_TITLE_PATH, SHARED_NOTES_KEY, SYNC_EDITS_COUNTER_KEY,
    WORKSPACE_TITLE_KEY, register_web_systems,
};

use crate::static_files;

// ============================================================================
// FormRoute RPC Procedures (0-JS `<form method="POST" target="nv-sink">`)
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct UpdateTitleReq {
    #[n(0)]
    title: String,
}

impl FormDecode for UpdateTitleReq {
    fn from_form(form: &FormPairs) -> Result<Self, FieldErrors> {
        let mut errs = FieldErrors::new();
        let title = form.get("title").unwrap_or("").trim().to_owned();
        if title.is_empty() {
            errs.push("title", "title must not be empty");
        }
        errs.into_result(Self { title })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct AddNoteReq {
    #[n(0)]
    note: String,
}

impl FormDecode for AddNoteReq {
    fn from_form(form: &FormPairs) -> Result<Self, FieldErrors> {
        let mut errs = FieldErrors::new();
        let note = form.get("note").unwrap_or("").trim().to_owned();
        if note.is_empty() {
            errs.push("note", "note must not be empty");
        }
        errs.into_result(Self { note })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct MutationOkRes {
    #[n(0)]
    ok: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum StudioServerErr {
    #[n(0)]
    RoomUnavailable,
}

impl DomainStatus for StudioServerErr {
    fn rpc_status(&self) -> RpcStatus {
        RpcStatus::Unavailable
    }
}

procedures! {
    action UpdateStudioTitle = "studio.v1.Room/UpdateTitle" (UpdateTitleReq) -> MutationOkRes, StudioServerErr;
    action AddStudioNote = "studio.v1.Room/AddNote" (AddNoteReq) -> MutationOkRes, StudioServerErr;
}

#[derive(Clone)]
pub(crate) struct StudioHttpState {
    pub(crate) sync_wire: Arc<SyncWireServer>,
    pub(crate) room_id: RoomId,
}

/// Origin allowlist guard for WSS upgrades so cross-origin CSWSH upgrades are rejected before `101`
/// while permitting loopback connections from the paired HTTPS / static origins.
pub(crate) struct LoopbackOriginWsPolicy {
    pub(crate) allowed_origins: Vec<String>,
}

impl WsUpgradePolicy for LoopbackOriginWsPolicy {
    fn check_upgrade(&self, _uri: &str, headers: &ws_http::HeaderMap) -> WsUpgradeDecision {
        if let Some(origin_hdr) = headers.get(http::header::ORIGIN) {
            let Ok(origin) = origin_hdr.to_str() else {
                return WsUpgradeDecision::Reject {
                    status: 403,
                    reason: "invalid Origin header".to_owned(),
                };
            };
            let trimmed = origin.trim().trim_end_matches('/');
            if !self
                .allowed_origins
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(trimmed))
            {
                return WsUpgradeDecision::Reject {
                    status: 403,
                    reason: "Origin not permitted for Studio sync WebSocket".to_owned(),
                };
            }
        }
        WsUpgradeDecision::Accept(None)
    }
}

/// Combined HTTPS/2 service routing static Studio WASM assets, `/health`, and `SyncLiveHttpService`
/// (`GET /rooms/live`, `POST /rooms/update-title`, `POST /rooms/add-note`).
#[derive(Clone)]
pub(crate) struct StudioCompositeService {
    live: SyncLiveHttpService<StudioHttpState, (), AnonymousAuth>,
    web_dir: Option<Arc<PathBuf>>,
    room_name: Arc<String>,
}

impl Service<Request<Incoming>> for StudioCompositeService {
    type Response = Response<HttpBody>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn call(&self, req: Request<Incoming>) -> Self::Future {
        let this = self.clone();
        Box::pin(async move {
            let path = req.uri().path();
            if req.method() == Method::GET && path == "/health" {
                return Ok(static_files::text_response(
                    StatusCode::OK,
                    format!("ok room={}\n", this.room_name),
                ));
            }
            if path == "/rooms/live"
                || path == LIVE_UPDATE_TITLE_PATH
                || path == LIVE_ADD_NOTE_PATH
                || path.starts_with("/rpc/")
            {
                return this.live.call(req).await;
            }
            if req.method() == Method::GET
                && let Some(dir) = this.web_dir.as_ref()
            {
                if let Some(resp) = static_files::serve_static_file(Arc::clone(dir), path).await {
                    return Ok(resp);
                }
                eprintln!("[studio-sync-server] static 404 path={path}");
            }
            Ok(static_files::text_response(
                StatusCode::NOT_FOUND,
                "not found\n",
            ))
        })
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1)
}

fn make_studio_web_backend() -> WebBackend {
    let mut backend = WebBackend::new();
    register_web_systems(backend.table_registry_mut());
    backend
}

pub(crate) fn build_https_h2_tls_config(
    cert: &NvDevCertificate,
) -> Result<Arc<rustls::ServerConfig>, String> {
    let provider = ensure_crypto_provider();
    let mut tls = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(|e| format!("TLS protocol config failed: {e}"))?
        .with_no_client_auth()
        .with_single_cert(vec![cert.cert_der.clone()], cert.private_key())
        .map_err(|e| format!("TLS cert config failed: {e}"))?;
    tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(Arc::new(tls))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_composite_service(
    sync_wire: Arc<SyncWireServer>,
    registry: RoomRegistry,
    ui_pool: UiHostPool,
    app_factory: ViewUiHostAppFactory,
    room_id: RoomId,
    room_name: Arc<String>,
    web_dir: Option<Arc<PathBuf>>,
    allowed_origins: [String; 2],
    max_live_updates: usize,
) -> Result<StudioCompositeService, String> {
    let mut rpc_builder = RpcRegistry::<StudioHttpState, (), CborCodec>::builder();
    rpc_builder.register_with_form::<UpdateStudioTitle, _, _>(
        |cx: Cx<StudioHttpState, ()>, req: UpdateTitleReq| async move {
            let state = cx.state.clone();
            let title = req.title;
            let res = state.sync_wire.mutate_room_doc(state.room_id, |doc| {
                let r1 = doc.set_lww(WORKSPACE_TITLE_KEY.state_key(), &title, now_ms())?;
                let r2 = doc.pn_increment(SYNC_EDITS_COUNTER_KEY.state_key(), 1)?;
                Ok(vec![r1, r2])
            });
            match res {
                Ok(_) => Ok(MutationOkRes { ok: true }),
                Err(_) => Err(StudioServerErr::RoomUnavailable),
            }
        },
    );
    rpc_builder.register_with_form::<AddStudioNote, _, _>(
        |cx: Cx<StudioHttpState, ()>, req: AddNoteReq| async move {
            let state = cx.state.clone();
            let note = req.note;
            let res = state.sync_wire.mutate_room_doc(state.room_id, |doc| {
                let (_, r1) = doc.rga_push(SHARED_NOTES_KEY.state_key(), &note)?;
                let r2 = doc.pn_increment(SYNC_EDITS_COUNTER_KEY.state_key(), 1)?;
                Ok(vec![r1, r2])
            });
            match res {
                Ok(_) => Ok(MutationOkRes { ok: true }),
                Err(_) => Err(StudioServerErr::RoomUnavailable),
            }
        },
    );

    let csrf = CsrfPolicy::try_allow_origins(allowed_origins)
        .map_err(|e| format!("CsrfPolicy init failed: {e}"))?;
    let http_server = Server::new(
        StudioHttpState { sync_wire, room_id },
        rpc_builder.build(),
        AnonymousAuth,
        csrf,
        ServerConfig::default()
            .with_form_route::<UpdateStudioTitle>(LIVE_UPDATE_TITLE_PATH, "/rooms/live")
            .with_form_route::<AddStudioNote>(LIVE_ADD_NOTE_PATH, "/rooms/live"),
    );

    let mut live_cfg = SyncLiveHttpConfig::new("/rooms/live", room_id).with_secure_cookies(true);
    live_cfg.dsd_config = HtmlDsdConfig::default()
        .with_title("Aether Studio · 0-JS Live Room")
        .with_max_live_updates(max_live_updates)
        .with_keepalive_interval(Duration::from_secs(15))
        .try_with_compaction_redirect("/rooms/live")
        .map_err(|e| format!("invalid compaction redirect: {e}"))?;

    let live = SyncLiveHttpService::new_view(
        http_server,
        registry,
        ui_pool,
        app_factory,
        Arc::new(make_studio_web_backend),
        live_cfg,
    );

    Ok(StudioCompositeService {
        live,
        web_dir,
        room_name,
    })
}
