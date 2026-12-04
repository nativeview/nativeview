#![cfg(feature = "view")]
//! End-to-end tests for `SyncLiveHttpService::new_view`:
//! - HTTP/2 live DSD stream with `Set-Cookie` live session token
//! - `POST` `FormRoute` returning `204 No Content` and pushing a targeted DSD `<template>` delta
//! - Unauthenticated/non-live `POST` `FormRoute` returning `303 See Other` PRG fallback
//! - Clean `UiHostPool::available_permits()` reclamation after stream drop

use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use http::header::{CONTENT_TYPE, COOKIE, LOCATION, ORIGIN, SET_COOKIE};
use http::{Method, Request, StatusCode, Version};
use http_body_util::{BodyExt as _, Full};
use hyper::service::Service as _;
use nativeview_abi::SurfaceId;
use nativeview_backend_web::WebBackend;
use nativeview_rpc::{
    procedures, CborCodec, DomainStatus, FieldErrors, FormDecode, FormPairs, RpcStatus,
    CONTENT_TYPE_FORM_URLENCODED,
};
use nativeview_server::{AnonymousAuth, CsrfPolicy, Cx, RpcRegistry, Server, ServerConfig};
use nativeview_sync::{AllowAllPolicy, RoomConfig, RoomId, SyncKey};
use nativeview_sync_server::view::UiHostAppFactory;
use nativeview_sync_server::{
    HtmlDsdConfig, RoomRegistry, SyncLiveHttpConfig, SyncLiveHttpService, UiHostPool,
    UiHostPoolConfig,
};
use nativeview_sync_view::{use_synced_state, LiveSlot, RoomHandle, RoomProvider};
use nativeview_view::{Node, ReactiveSurface, Text};

const TITLE_KEY: SyncKey<String> = SyncKey::of("http_live_view.title");

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct RenameArgs {
    #[n(0)]
    title: String,
}

impl FormDecode for RenameArgs {
    fn from_form(pairs: &FormPairs) -> Result<Self, FieldErrors> {
        let title = pairs.get("title").unwrap_or("").trim().to_owned();
        if title.is_empty() {
            let mut errs = FieldErrors::new();
            errs.push("title", "Title required");
            return Err(errs);
        }
        Ok(Self { title })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum AppErr {
    #[n(0)]
    Failed,
}

impl DomainStatus for AppErr {
    fn rpc_status(&self) -> RpcStatus {
        RpcStatus::Internal
    }
}

procedures! {
    action RenameTitle = "test.v1.ViewLive/Rename" (RenameArgs) -> String, AppErr;
}

fn new_web_backend() -> WebBackend {
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    web
}

fn make_live_app_factory() -> UiHostAppFactory {
    Arc::new(move |room: RoomHandle| {
        ReactiveSurface::new(SurfaceId::ROOT, move || {
            RoomProvider::new(room, || {
                let title = use_synced_state(TITLE_KEY, || "Initial Live Title".to_owned());
                Node::new().child(
                    LiveSlot::new("headline")
                        .child(Text(move || format!("Headline: {}", *title.get()))),
                )
            })
        })
    })
}

#[tokio::test]
async fn sync_live_http_service_new_view_streams_dsd_handles_204_and_303_and_reclaims_permits() {
    let room_id = RoomId::of("test.view.http_live_service");
    let room_registry = RoomRegistry::new();
    room_registry.create_room(RoomConfig::new(room_id), AllowAllPolicy);

    let pool = UiHostPool::with_config(UiHostPoolConfig {
        worker_count: 1,
        max_sessions_per_worker: 4,
    })
    .expect("pool");
    assert_eq!(pool.available_permits(), 4);

    let mut rpc_builder = RpcRegistry::<RoomRegistry<AllowAllPolicy>, (), CborCodec>::builder();
    rpc_builder.register_with_form::<RenameTitle, _, _>(
        move |cx: Cx<RoomRegistry<AllowAllPolicy>, ()>, args: RenameArgs| async move {
            let mut outbound = Vec::new();
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(1);
            cx.state
                .mutate_room_doc(
                    room_id,
                    |doc| Ok(vec![doc.set_lww(TITLE_KEY.state_key(), &args.title, now_ms)?]),
                    &mut outbound,
                )
                .map_err(|_| AppErr::Failed)?;
            Ok(args.title)
        },
    );
    let rpc = rpc_builder.build();

    let server = Server::new(
        room_registry.clone(),
        rpc,
        AnonymousAuth,
        CsrfPolicy::allow_origins(["http://localhost"]),
        ServerConfig::default().with_form_route::<RenameTitle>("/actions/rename", "/live"),
    );

    let mut cfg = SyncLiveHttpConfig::new("/live", room_id);
    cfg.dsd_config = HtmlDsdConfig::default().with_keepalive_interval(Duration::ZERO);
    let svc = SyncLiveHttpService::new_view(
        server,
        room_registry,
        pool.clone(),
        make_live_app_factory(),
        Arc::new(new_web_backend),
        cfg,
    );

    // 1. HTTP/2 GET /live opens live DSD stream, mints Set-Cookie, and consumes 1 permit.
    let get_req = Request::builder()
        .method(Method::GET)
        .uri("/live")
        .version(Version::HTTP_2)
        .body(Full::new(Bytes::new()))
        .expect("get req");
    let resp = svc.call(get_req).await.expect("call get");
    assert_eq!(resp.status(), StatusCode::OK);
    let set_cookie = resp
        .headers()
        .get(SET_COOKIE)
        .expect("Set-Cookie header")
        .to_str()
        .expect("cookie str")
        .to_owned();
    let cookie_pair = set_cookie
        .split(';')
        .next()
        .expect("cookie kv")
        .to_owned();
    assert_eq!(pool.available_permits(), 3);

    let mut body = resp.into_body();
    let initial = tokio::time::timeout(Duration::from_secs(2), body.frame())
        .await
        .expect("initial timeout")
        .expect("initial frame")
        .expect("initial ok")
        .into_data()
        .expect("data");
    let initial_html = String::from_utf8(initial.to_vec()).expect("utf8");
    assert!(
        initial_html.contains("Headline: Initial Live Title"),
        "unexpected initial HTML:\n{initial_html}"
    );

    // 2. POST /actions/rename with live session cookie -> 204 No Content + live DSD delta!
    let post_live = Request::builder()
        .method(Method::POST)
        .uri("/actions/rename")
        .version(Version::HTTP_2)
        .header(ORIGIN, "http://localhost")
        .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
        .header(COOKIE, &cookie_pair)
        .body(Full::new(Bytes::from_static(b"title=Updated+Via+View+HTTP")))
        .expect("post live");
    let post_resp = svc.call(post_live).await.expect("call post live");
    assert_eq!(post_resp.status(), StatusCode::NO_CONTENT);

    let delta = tokio::time::timeout(Duration::from_secs(2), body.frame())
        .await
        .expect("delta timeout")
        .expect("delta frame")
        .expect("delta ok")
        .into_data()
        .expect("data");
    let delta_html = String::from_utf8(delta.to_vec()).expect("utf8");
    assert!(
        delta_html.contains("Headline: Updated Via View HTTP"),
        "expected targeted DSD delta, got:\n{delta_html}"
    );

    // 3. POST /actions/rename without live cookie -> 303 See Other PRG fallback.
    let post_prg = Request::builder()
        .method(Method::POST)
        .uri("/actions/rename")
        .version(Version::HTTP_11)
        .header(ORIGIN, "http://localhost")
        .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
        .body(Full::new(Bytes::from_static(b"title=PRG+Fallback")))
        .expect("post prg");
    let prg_resp = svc.call(post_prg).await.expect("call post prg");
    assert_eq!(prg_resp.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        prg_resp.headers().get(LOCATION).and_then(|v| v.to_str().ok()),
        Some("/live")
    );

    // 4. Dropping the live stream body closes the session and reclaims its UiHostPool permit!
    drop(body);
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && pool.available_permits() < 4 {
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert_eq!(
        pool.available_permits(),
        4,
        "dropping live HTTP DSD stream must reclaim UiHostPool permit"
    );
}
