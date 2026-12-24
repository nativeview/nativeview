//! Adversarial security regression tests for `OriginPolicyProxy` covering P0 #1, #2, #4, #5, #6
//! and P1 #2, #3, #4 (storage quota), #6.

use std::sync::Arc;

use nativeview_abi::{HostServiceId, InterfaceId, NvModStatus, SurfaceId, NV_DIRECT_METHOD_SUBMIT_BATCH};
use nativeview_codec::{ByteReader, ByteSink, ByteWriter, NvDecode, NvEncode, DEFAULT_MAX_BYTES};
use nativeview_guest_wasm::policy::{
    Capability, OriginPolicyConfig, OriginPolicyProxy, PermissionStore, PostReplyAction,
    ProxyAction, SVC_APP_SCENE, SVC_CAMERA, SVC_GPU_CANVAS, SVC_HTTP, SVC_NOTIFICATIONS,
    SVC_SECURE_STORE, SVC_STORAGE, SVC_VIDEO, SVC_WEBVIEW,
};
use nativeview_http::HttpRequest;
use nativeview_storage::spec::{StorageBatch, NV_MOD_STORAGE_METHOD_PUT};
use nv_runtime::direct::wire_dispatch::DirectCallPolicy;

fn proxy_with_root(root: &std::path::Path, surface_id: SurfaceId) -> (Arc<PermissionStore>, OriginPolicyProxy) {
    let perms = Arc::new(PermissionStore::with_data_root(root));
    let mut cfg = OriginPolicyConfig::new("https://nativeview.org");
    cfg.surface_id = Some(surface_id);
    cfg.asset_base = Some("https://nativeview.org/assets/".into());
    cfg.allowed_http_origins = vec!["https://api.partner.example".into()];
    let proxy = OriginPolicyProxy::new(cfg, Arc::clone(&perms));
    (perms, proxy)
}

fn encode_camera_session_config(enable_audio: bool) -> Vec<u8> {
    let mut w = ByteWriter::new();
    w.put_str("").expect("encode"); // device_id
    w.put_u8(0).expect("encode"); // position
    w.put_u8(0).expect("encode"); // lens_kind
    Option::<u32>::None.encode(&mut w).expect("encode"); // format_id
    w.put_u32(0).expect("encode"); // constraints
    w.put_bool(true).expect("encode"); // enable_photo
    w.put_bool(true).expect("encode"); // enable_video
    w.put_bool(enable_audio).expect("encode"); // enable_audio
    w.put_bool(false).expect("encode"); // enable_frame_processor
    w.put_f32(30.0).expect("encode"); // target_fps
    w.put_f32(1.0).expect("encode"); // zoom
    w.put_u8(0).expect("encode"); // torch
    w.put_u8(0).expect("encode"); // stabilization
    w.put_bool(true).expect("encode"); // active
    w.put_bool(false).expect("encode"); // enable_hdr
    w.put_bool(false).expect("encode"); // enable_multi_cam
    w.put_u8(0).expect("encode"); // photo_quality_prioritization
    w.put_bool(false).expect("encode"); // max_photo_dimensions: None
    w.put_bool(false).expect("encode"); // barcode_scan.enabled
    w.put_u32(0).expect("encode"); // barcode_scan.formats
    w.put_u32(0).expect("encode"); // barcode_scan.throttle_ms
    w.into_bytes()
}

fn encode_video_player_config(source_uri: &str) -> Vec<u8> {
    let mut w = ByteWriter::new();
    w.put_str(source_uri).expect("encode");
    w.put_bool(false).expect("encode"); // autoplay
    w.put_bool(false).expect("encode"); // muted
    w.put_bool(false).expect("encode"); // looping
    w.put_bool(false).expect("encode"); // allow_background_audio
    w.put_f32(1.0).expect("encode"); // volume
    w.put_f32(1.0).expect("encode"); // playback_rate
    w.put_u32(250).expect("encode"); // progress_interval_ms
    w.into_bytes()
}

#[test]
fn p0_1_gpu_canvas_denies_raw_gpu_handles_and_scopes_surface_id() {
    let tmp = tempfile::tempdir().unwrap();
    let own = SurfaceId::new(7, 1);
    let foreign = SurfaceId::new(9, 1);
    let (_perms, proxy) = proxy_with_root(tmp.path(), own);

    // Method 2 (publish_gpu_frame) is unconditionally denied.
    assert!(matches!(
        proxy.evaluate_call(SVC_GPU_CANVAS, 2, &[0u8; 48]),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));

    // Method 3 (publish_cpu_frame) allows own SurfaceId, denies foreign/zero.
    let mut cpu_own = vec![0u8; 36];
    cpu_own[0..4].copy_from_slice(&own.raw().to_le_bytes());
    assert!(matches!(proxy.evaluate_call(SVC_GPU_CANVAS, 3, &cpu_own), ProxyAction::Forward { .. }));

    let mut cpu_foreign = vec![0u8; 36];
    cpu_foreign[0..4].copy_from_slice(&foreign.raw().to_le_bytes());
    assert!(matches!(
        proxy.evaluate_call(SVC_GPU_CANVAS, 3, &cpu_foreign),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));

    // Method 4 (remove_surface) allows own SurfaceId, denies foreign/zero.
    assert!(matches!(
        proxy.evaluate_call(SVC_GPU_CANVAS, 4, &own.raw().to_le_bytes()),
        ProxyAction::Forward { .. }
    ));
    assert!(matches!(
        proxy.evaluate_call(SVC_GPU_CANVAS, 4, &foreign.raw().to_le_bytes()),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));
    assert!(matches!(
        proxy.evaluate_call(SVC_GPU_CANVAS, 4, &0u32.to_le_bytes()),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));
}

#[test]
fn p0_2_direct_call_policy_admit_is_pure_and_non_mutating() {
    let tmp = tempfile::tempdir().unwrap();
    let (perms, proxy) = proxy_with_root(tmp.path(), SurfaceId::new(1, 0));

    // Calling admit on secure-store::set must NOT record any key in PermissionStore.
    let mut ss = ByteWriter::new();
    ss.put_str("svc").unwrap();
    ss.put_str("acct").unwrap();
    ss.put_bytes(b"val").unwrap();
    let req = ss.into_bytes();
    assert!(proxy.admit(InterfaceId(SVC_SECURE_STORE), 2, &req).is_ok());
    assert!(perms.tracked_secure_keys(proxy.origin_id()).is_empty());

    // Calling admit on video::close_session must NOT remove owned session IDs.
    let _ = proxy.apply_post_reply(&PostReplyAction::RecordVideoSession, 0, &5u32.to_le_bytes());
    assert!(proxy.admit(InterfaceId(SVC_VIDEO), 3, &5u32.to_le_bytes()).is_ok());
    // Session 5 is still owned when evaluate_call actually runs close_session.
    assert!(matches!(
        proxy.evaluate_call(SVC_VIDEO, 3, &5u32.to_le_bytes()),
        ProxyAction::Forward { .. }
    ));
}

#[test]
fn p0_4_notifications_poll_events_is_per_origin_local_and_filter_fails_closed() {
    let tmp = tempfile::tempdir().unwrap();
    let (perms, proxy) = proxy_with_root(tmp.path(), SurfaceId::new(1, 0));
    perms.grant(proxy.origin_id(), Capability::Notifications);

    // Schedule one notification to register an opaque OS ID.
    let mut notif = ByteWriter::new();
    notif.put_str("my-notif").unwrap();
    notif.put_str("Hi").unwrap();
    notif.put_str("Body").unwrap();
    Option::<String>::None.encode(&mut notif).unwrap();
    Some("thread-1".to_owned()).encode(&mut notif).unwrap(); // tag must be origin-scoped
    Option::<String>::None.encode(&mut notif).unwrap();
    notif.put_u8(1).unwrap();
    notif.put_bool(false).unwrap();
    Option::<u32>::None.encode(&mut notif).unwrap();
    Option::<String>::None.encode(&mut notif).unwrap();
    notif.put_bool(false).unwrap();
    notif.put_u32(0).unwrap();
    notif.put_u32(0).unwrap();
    notif.put_u32(0).unwrap();
    let os_id = match proxy.evaluate_call(SVC_NOTIFICATIONS, 4, &notif.into_bytes()) {
        ProxyAction::Forward { req, .. } => {
            let mut r = ByteReader::new(&req);
            let id = r.read_str(DEFAULT_MAX_BYTES).unwrap().to_owned();
            let _ = (r.read_str(DEFAULT_MAX_BYTES), r.read_str(DEFAULT_MAX_BYTES));
            let _ = Option::<String>::decode(&mut r).unwrap();
            let tag = Option::<String>::decode(&mut r).unwrap().unwrap();
            assert!(tag.starts_with("nvt-"), "tag must be origin-scoped: {tag}");
            assert!(tag.ends_with("-thread-1"));
            id
        }
        _ => panic!("expected Forward"),
    };

    // Deliver foreign dismissed event (dropped) and own dismissed event (queued for poll_events).
    let mut foreign_ev = ByteWriter::new();
    foreign_ev.put_str("nvg-foreign-99").unwrap();
    assert!(proxy.filter_event(HostServiceId(SVC_NOTIFICATIONS), 2, 0, &foreign_ev.into_bytes()).is_none());

    let mut own_ev = ByteWriter::new();
    own_ev.put_str(&os_id).unwrap();
    assert!(proxy.filter_event(HostServiceId(SVC_NOTIFICATIONS), 2, 0, &own_ev.into_bytes()).is_some());

    // Method 16 (poll_events) MUST return LocalReply (never Forward!) with only our event.
    match proxy.evaluate_call(SVC_NOTIFICATIONS, 16, &[]) {
        ProxyAction::LocalReply { status: NvModStatus::Ok, payload } => {
            let mut r = ByteReader::new(&payload);
            assert_eq!(r.read_u32().unwrap(), 1);
            assert_eq!(r.read_u8().unwrap(), 2); // Dismissed
            assert_eq!(r.read_str(DEFAULT_MAX_BYTES).unwrap(), "my-notif");
        }
        _ => panic!("poll_events must return LocalReply"),
    }
    // Second poll_events drains empty.
    match proxy.evaluate_call(SVC_NOTIFICATIONS, 16, &[]) {
        ProxyAction::LocalReply { status: NvModStatus::Ok, payload } => {
            assert_eq!(payload, vec![0, 0, 0, 0]);
        }
        _ => panic!("expected empty LocalReply"),
    }

    // Fail-closed on corrupt reply bytes for methods 7, 8, and 16.
    let corrupt = b"\xFF\xFF\xFF\xFFgarbage-cross-origin-secret";
    for mid in [7u32, 8, 16] {
        let filtered = proxy.apply_post_reply(
            &PostReplyAction::FilterNotifications { method_id: mid },
            0,
            corrupt,
        );
        assert_eq!(&*filtered, &[0u8, 0, 0, 0], "method {mid} must fail closed");
    }
}

fn file_uri(path: &std::path::Path) -> String {
    nativeview_codec::percent::file_uri_for_path(path.to_str().expect("UTF-8 path"), cfg!(windows))
}

#[test]
fn p0_5_media_camera_file_uri_symlinks_and_notification_asset_rewrite() {
    let tmp = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let secret_file = outside.path().join("secret.mp4");
    std::fs::write(&secret_file, b"secret").unwrap();

    let (perms, proxy) = proxy_with_root(tmp.path(), SurfaceId::new(1, 0));
    perms.grant(proxy.origin_id(), Capability::Camera);
    perms.grant(proxy.origin_id(), Capability::Notifications);
    let _ = proxy.apply_post_reply(&PostReplyAction::RecordCameraSession, 0, &11u32.to_le_bytes());

    let origin_tmp = perms.origin_tmp_dir(proxy.origin_id()).unwrap();
    std::fs::create_dir_all(&origin_tmp).unwrap();
    let ok_file = origin_tmp.join("ok.mp4");
    std::fs::write(&ok_file, b"ok").unwrap();

    // Create a symlink inside origins/<id>/tmp pointing OUTSIDE the sandbox.
    #[cfg(unix)]
    {
        let escape_link = origin_tmp.join("escape.mp4");
        std::os::unix::fs::symlink(&secret_file, &escape_link).unwrap();
        let escape_uri = format!("file://{}", escape_link.display());
        assert!(matches!(
            proxy.evaluate_call(SVC_VIDEO, 2, &encode_video_player_config(&escape_uri)),
            ProxyAction::Deny(NvModStatus::PermissionDenied)
        ));
    }

    // video::create_session (method 2) blocks file:///etc/passwd and %2e%2e traversal, allows tmp file & https.
    assert!(matches!(
        proxy.evaluate_call(SVC_VIDEO, 2, &encode_video_player_config("file:///etc/passwd")),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));
    let trav_uri = format!("{}/%2e%2e/storage/secret.wal", file_uri(&origin_tmp));
    assert!(matches!(
        proxy.evaluate_call(SVC_VIDEO, 2, &encode_video_player_config(&trav_uri)),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));
    // Encoded twice: `%2e%2e` is a plain file name here and must not become `..` in the host, which
    // decodes the URI again. What is forwarded still names the file inside the sandbox.
    let twice = format!("{}/%252e%252e/storage/secret.wal", file_uri(&origin_tmp));
    match proxy.evaluate_call(SVC_VIDEO, 2, &encode_video_player_config(&twice)) {
        ProxyAction::Forward { req, .. } => {
            let req = String::from_utf8_lossy(&req);
            assert!(req.contains("/%252e%252e/storage/secret.wal"), "{req}");
        }
        ProxyAction::Deny(status) => assert_eq!(status, NvModStatus::PermissionDenied),
        _ => panic!("a call of the host for a file"),
    }
    let ok_uri = file_uri(&ok_file);
    assert!(matches!(
        proxy.evaluate_call(SVC_VIDEO, 2, &encode_video_player_config(&ok_uri)),
        ProxyAction::Forward { .. }
    ));

    // camera::set_background_replacement_url (method 28) decodes String (not Option<String>) + r.finish().
    let mut bg_bad = ByteWriter::new();
    bg_bad.put_u32(11).unwrap();
    bg_bad.put_str("file:///etc/passwd").unwrap();
    assert!(matches!(
        proxy.evaluate_call(SVC_CAMERA, 28, &bg_bad.into_bytes()),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));
    // Trailing garbage rejected with Codec.
    let mut bg_trailing = ByteWriter::new();
    bg_trailing.put_u32(11).unwrap();
    bg_trailing.put_str("https://nativeview.org/bg.jpg").unwrap();
    bg_trailing.put_u8(0xAA).unwrap();
    assert!(matches!(
        proxy.evaluate_call(SVC_CAMERA, 28, &bg_trailing.into_bytes()),
        ProxyAction::Deny(NvModStatus::Codec)
    ));
    // Empty string restores OS default and is allowed.
    let mut bg_empty = ByteWriter::new();
    bg_empty.put_u32(11).unwrap();
    bg_empty.put_str("").unwrap();
    assert!(matches!(
        proxy.evaluate_call(SVC_CAMERA, 28, &bg_empty.into_bytes()),
        ProxyAction::Forward { .. }
    ));

    // Notification attachment `asset://icons/bell.png` is rewritten against manifest.asset_base!
    let mut notif = ByteWriter::new();
    notif.put_str("att-1").unwrap();
    notif.put_str("Title").unwrap();
    notif.put_str("Body").unwrap();
    Option::<String>::None.encode(&mut notif).unwrap();
    Option::<String>::None.encode(&mut notif).unwrap();
    Option::<String>::None.encode(&mut notif).unwrap();
    notif.put_u8(1).unwrap();
    notif.put_bool(false).unwrap();
    Option::<u32>::None.encode(&mut notif).unwrap();
    Option::<String>::None.encode(&mut notif).unwrap();
    notif.put_bool(false).unwrap();
    notif.put_u32(0).unwrap(); // 0 actions
    notif.put_u32(1).unwrap(); // 1 attachment
    notif.put_str("asset://icons/bell.png").unwrap();
    notif.put_u8(0).unwrap();
    Option::<String>::None.encode(&mut notif).unwrap();
    notif.put_u32(0).unwrap(); // 0 data
    match proxy.evaluate_call(SVC_NOTIFICATIONS, 4, &notif.into_bytes()) {
        ProxyAction::Forward { req, .. } => {
            let expected = b"https://nativeview.org/assets/icons/bell.png";
            assert!(req.windows(expected.len()).any(|w| w == expected));
            assert!(!req.windows(8).any(|w| w == b"asset://"));
        }
        _ => panic!("expected rewritten notification with asset_base"),
    }
}

#[test]
fn p0_6_and_p1_2_3_4_6_http_redirects_app_scene_webview_camera_storage_quota() {
    let tmp = tempfile::tempdir().unwrap();
    let own = SurfaceId::new(3, 0);
    let (perms, proxy) = proxy_with_root(tmp.path(), own);

    // P0 #6: http forces follow_redirects = false.
    let mut req = HttpRequest::get("https://nativeview.org/data");
    req.follow_redirects = true;
    match proxy.evaluate_call(SVC_HTTP, 1, &req.encode_to_vec().unwrap()) {
        ProxyAction::Forward { req: rewritten, .. } => {
            let decoded = HttpRequest::decode_exact(&rewritten).unwrap();
            assert!(!decoded.follow_redirects, "follow_redirects must be forced false");
        }
        _ => panic!("expected Forward"),
    }

    // P1 #2: app-scene::set_surface_title verifies own SurfaceId.
    let mut bad_title = ByteWriter::new();
    bad_title.put_u32(SurfaceId::new(99, 0).raw()).unwrap();
    bad_title.put_str("Hijack").unwrap();
    assert!(matches!(
        proxy.evaluate_call(SVC_APP_SCENE, 9, &bad_title.into_bytes()),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));

    // P1 #3: webview SSRF blocked in create_session & navigate.
    perms.grant(proxy.origin_id(), Capability::WebView);
    let refused = |url: &str| {
        let mut req = ByteWriter::new();
        req.put_str(url).unwrap();
        req.put_bool(true).unwrap();
        req.put_bool(true).unwrap();
        Option::<String>::None.encode(&mut req).unwrap();
        Option::<String>::None.encode(&mut req).unwrap();
        req.put_bool(false).unwrap();
        matches!(
            proxy.evaluate_call(SVC_WEBVIEW, 2, &req.into_bytes()),
            ProxyAction::Deny(NvModStatus::PermissionDenied)
        )
    };
    for url in [
        "https://169.254.169.254/latest",
        "https://169.254.43518/latest",
        "https://2852039166/latest",
        "https://localhost./",
        "https://%31%32%37.0.0.1/",
        "https://\u{ff11}\u{ff12}\u{ff17}.0.0.1/",
    ] {
        assert!(refused(url), "{url}");
    }
    assert!(!refused("https://example.com/"));

    // P1 #6: camera check_permission/open_session/configure_session mic checks + thermal event 4.
    perms.grant(proxy.origin_id(), Capability::Camera);
    assert!(matches!(
        proxy.evaluate_call(SVC_CAMERA, 2, &[]),
        ProxyAction::Deny(NvModStatus::Codec)
    ));
    assert!(matches!(
        proxy.evaluate_call(SVC_CAMERA, 6, &encode_camera_session_config(true)),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));
    assert!(matches!(
        proxy.evaluate_call(SVC_CAMERA, 6, &encode_camera_session_config(false)),
        ProxyAction::Forward { .. }
    ));
    perms.grant(proxy.origin_id(), Capability::Microphone);
    assert!(matches!(
        proxy.evaluate_call(SVC_CAMERA, 6, &encode_camera_session_config(true)),
        ProxyAction::Forward { .. }
    ));
    assert!(proxy.filter_event(HostServiceId(SVC_CAMERA), 4, 0, &[2u8]).is_some());
    assert!(proxy.filter_event(HostServiceId(SVC_CAMERA), 4, 0, &[2u8, 3u8]).is_none());

    // P1 #6: notifications upsert_channel forces show_badge = false & scopes group_id.
    perms.grant(proxy.origin_id(), Capability::Notifications);
    let mut ch = ByteWriter::new();
    ch.put_str("alerts").unwrap();
    ch.put_str("Alerts").unwrap();
    Option::<String>::None.encode(&mut ch).unwrap();
    ch.put_u8(2).unwrap();
    ch.put_bool(false).unwrap();
    ch.put_bool(true).unwrap();
    ch.put_bool(true).unwrap(); // guest requests show_badge = true
    Some("grp1".to_owned()).encode(&mut ch).unwrap();
    match proxy.evaluate_call(SVC_NOTIFICATIONS, 9, &ch.into_bytes()) {
        ProxyAction::Forward { req: rewritten, .. } => {
            let mut r = ByteReader::new(&rewritten);
            assert!(r.read_str(DEFAULT_MAX_BYTES).unwrap().starts_with("nvc-"));
            let _ = r.read_str(DEFAULT_MAX_BYTES).unwrap();
            let _ = Option::<String>::decode(&mut r).unwrap();
            let _ = (r.read_u8().unwrap(), r.read_bool().unwrap(), r.read_bool().unwrap());
            assert!(!r.read_bool().unwrap(), "show_badge must be forced false");
            let grp = Option::<String>::decode(&mut r).unwrap().unwrap();
            assert!(grp.starts_with("nvcg-"), "group_id must be origin-scoped: {grp}");
        }
        _ => panic!("expected Forward"),
    }

    // P1 #6: in_memory PermissionStore denies camera output paths rather than writing to CWD.
    let mem_perms = Arc::new(PermissionStore::in_memory());
    let mem_proxy = OriginPolicyProxy::new(OriginPolicyConfig::new("https://nativeview.org"), Arc::clone(&mem_perms));
    mem_perms.grant(mem_proxy.origin_id(), Capability::Camera);
    let _ = mem_proxy.apply_post_reply(&PostReplyAction::RecordCameraSession, 0, &1u32.to_le_bytes());
    let mut snap = ByteWriter::new();
    snap.put_u32(1).unwrap();
    snap.put_u8(80).unwrap();
    Option::<String>::None.encode(&mut snap).unwrap();
    snap.put_u8(0).unwrap();
    assert!(matches!(
        mem_proxy.evaluate_call(SVC_CAMERA, 20, &snap.into_bytes()),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));

    // P1 #4: storage_bytes_used initializes from existing disk usage & batch tracks overwrites/deletes.
    let mut put = ByteWriter::new();
    put.put_str("app").unwrap();
    put.put_bytes(b"k1").unwrap();
    put.put_bytes(&[0xABu8; 40]).unwrap();
    assert!(matches!(
        proxy.evaluate_call(SVC_STORAGE, NV_MOD_STORAGE_METHOD_PUT, &put.into_bytes()),
        ProxyAction::LocalReply { status: NvModStatus::Ok, .. }
    ));
    let mut batch = StorageBatch::new();
    batch.put("app", b"k1", [0xCDu8; 10]); // overwrite shrinks k1
    let _ = batch.delete("app", b"k1"); // delete frees k1
    let batch_wire = batch.batch_bytes().unwrap();
    assert!(matches!(
        proxy.evaluate_call(SVC_STORAGE, NV_DIRECT_METHOD_SUBMIT_BATCH, batch_wire),
        ProxyAction::LocalReply { status: NvModStatus::Ok, .. }
    ));
    assert_eq!(proxy.storage_bytes_used(), 0);

    // Restart proxy on same disk root: storage_bytes_used picks up existing WAL bytes on disk!
    let reopened = OriginPolicyProxy::new(
        OriginPolicyConfig::new("https://nativeview.org"),
        Arc::clone(&perms),
    );
    assert!(reopened.storage_bytes_used() > 0, "must scan existing disk usage on startup");
}

#[test]
fn http_v2_guest_sandbox_blocks_fs_sessions_cookies_and_forces_manual_redirects() {
    use nativeview_http::{
        HttpBodySource, HttpMultipartPart, HttpMultipartSource, HttpRedirectPolicy,
        NV_MOD_HTTP_METHOD_CAPABILITIES, NV_MOD_HTTP_METHOD_CLEAR_CACHE,
        NV_MOD_HTTP_METHOD_CLEAR_COOKIES, NV_MOD_HTTP_METHOD_CREATE_SESSION,
        NV_MOD_HTTP_METHOD_GET_COOKIES, NV_MOD_HTTP_METHOD_OPEN_STREAM,
        NV_MOD_HTTP_METHOD_RESPOND_AUTH_CHALLENGE, NV_MOD_HTTP_METHOD_SEND,
        NV_MOD_HTTP_METHOD_SEND_BEACON, NV_MOD_HTTP_METHOD_SET_COOKIE,
        NV_MOD_HTTP_METHOD_START_DOWNLOAD, NV_MOD_HTTP_METHOD_START_UPLOAD,
    };

    let tmp = tempfile::tempdir().unwrap();
    let (_perms, proxy) = proxy_with_root(tmp.path(), SurfaceId::new(4, 0));

    // Capabilities is read-only and allowed.
    assert!(matches!(
        proxy.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_CAPABILITIES, &[]),
        ProxyAction::Forward { .. }
    ));

    // File body source is blocked on send.
    let file_req = HttpRequest::get("https://nativeview.org/up").with_body_source(
        HttpBodySource::File {
            path: "/etc/passwd".into(),
            offset: 0,
            length: None,
        },
    );
    assert!(matches!(
        proxy.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_SEND, &file_req.encode_to_vec().unwrap()),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));

    // Multipart containing a File part is blocked.
    let mp_file_req = HttpRequest::get("https://nativeview.org/up").with_body_source(
        HttpBodySource::Multipart {
            boundary: None,
            parts: vec![HttpMultipartPart {
                name: "f".into(),
                filename: Some("secret".into()),
                content_type: None,
                headers: Vec::new(),
                source: HttpMultipartSource::File {
                    path: "/etc/hosts".into(),
                    offset: 0,
                    length: None,
                },
            }],
        },
    );
    assert!(matches!(
        proxy.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_SEND, &mp_file_req.encode_to_vec().unwrap()),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));

    // Non-zero session_id is blocked.
    let mut bad_sess = HttpRequest::get("https://nativeview.org/api");
    bad_sess.session_id = 7;
    assert!(matches!(
        proxy.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_SEND, &bad_sess.encode_to_vec().unwrap()),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));

    // open_stream forces manual redirects and allows same-origin session 0.
    let mut os_w = ByteWriter::new();
    os_w.put_u64(0).unwrap();
    let mut os_req = HttpRequest::get("https://nativeview.org/stream");
    os_req.follow_redirects = true;
    os_req.encode(&mut os_w).unwrap();
    os_w.put_u32(65_536).unwrap();
    match proxy.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_OPEN_STREAM, &os_w.into_bytes()) {
        ProxyAction::Forward { req: rewritten, .. } => {
            let mut r = nativeview_codec::ByteReader::new(&rewritten);
            assert_eq!(r.read_u64().unwrap(), 0);
            let dec = HttpRequest::decode(&mut r).unwrap();
            assert!(!dec.follow_redirects);
            assert_eq!(dec.redirect_policy_override, Some(HttpRedirectPolicy::Manual));
            assert_eq!(r.read_u32().unwrap(), 65_536);
        }
        _ => panic!("expected Forward for same-origin open_stream"),
    }

    // Beacon exceeding MAX_BEACON_BYTES is rejected.
    let mut big_beacon = ByteWriter::new();
    big_beacon.put_u64(0).unwrap();
    HttpRequest::post("https://nativeview.org/beacon", vec![0u8; 70_000])
        .encode(&mut big_beacon)
        .unwrap();
    assert!(matches!(
        proxy.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_SEND_BEACON, &big_beacon.into_bytes()),
        ProxyAction::Deny(NvModStatus::InvalidArg)
    ));

    // Host sessions, transfers, caches, cookies, and auth challenges are denied for untrusted guests.
    for mid in [
        NV_MOD_HTTP_METHOD_CREATE_SESSION,
        NV_MOD_HTTP_METHOD_START_DOWNLOAD,
        NV_MOD_HTTP_METHOD_START_UPLOAD,
        NV_MOD_HTTP_METHOD_CLEAR_CACHE,
        NV_MOD_HTTP_METHOD_GET_COOKIES,
        NV_MOD_HTTP_METHOD_SET_COOKIE,
        NV_MOD_HTTP_METHOD_CLEAR_COOKIES,
        NV_MOD_HTTP_METHOD_RESPOND_AUTH_CHALLENGE,
    ] {
        assert!(
            matches!(proxy.evaluate_call(SVC_HTTP, mid, &[]), ProxyAction::Deny(NvModStatus::PermissionDenied)),
            "method_id {mid} must be denied for untrusted guest"
        );
    }
}

#[test]
fn http_v2_stream_ownership_event_isolation_and_beacon_body_source_validation() {
    use nativeview_abi::NV_DIRECT_EVENT_FLAG_RETAINED;
    use nativeview_http::{
        HttpBodySource, HttpMultipartPart, HttpMultipartSource, NV_MOD_HTTP_EVENT_AUTH_CHALLENGE,
        NV_MOD_HTTP_EVENT_RESPONSE_HEAD, NV_MOD_HTTP_EVENT_STREAM_CHUNK,
        NV_MOD_HTTP_EVENT_STREAM_CLOSED, NV_MOD_HTTP_EVENT_TRANSFER_PROGRESS,
        NV_MOD_HTTP_METHOD_CANCEL_STREAM, NV_MOD_HTTP_METHOD_GRANT_READ_CREDITS,
        NV_MOD_HTTP_METHOD_OPEN_STREAM, NV_MOD_HTTP_METHOD_SEND_BEACON,
        NV_MOD_HTTP_METHOD_WRITE_STREAM_CHUNK,
    };

    let tmp = tempfile::tempdir().unwrap();
    let (perms, proxy_a) = proxy_with_root(tmp.path(), SurfaceId::new(10, 0));
    let proxy_b = OriginPolicyProxy::new(
        OriginPolicyConfig::new("https://other.example"),
        Arc::clone(&perms),
    );

    let encode_open = |url: &str| {
        let mut w = ByteWriter::new();
        w.put_u64(0).unwrap();
        HttpRequest::get(url).encode(&mut w).unwrap();
        w.put_u32(4096).unwrap();
        w.into_bytes()
    };
    let encode_credits = |sid: u64, bytes: u32| {
        let mut w = ByteWriter::new();
        w.put_u64(sid).unwrap();
        w.put_u32(bytes).unwrap();
        w.into_bytes()
    };
    let encode_chunk = |sid: u64, data: &[u8], eof: bool| {
        let mut w = ByteWriter::new();
        w.put_u64(sid).unwrap();
        w.put_bytes(data).unwrap();
        w.put_bool(eof).unwrap();
        w.into_bytes()
    };

    // open_stream attaches RecordHttpStream post-reply action.
    match proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_OPEN_STREAM, &encode_open("https://nativeview.org/s")) {
        ProxyAction::Forward { post_reply, .. } => assert_eq!(post_reply, PostReplyAction::RecordHttpStream),
        _ => panic!("expected Forward"),
    }
    let answer_open = |id: u64| {
        let reply = id.to_le_bytes();
        let _ = proxy_a.apply_post_reply(&PostReplyAction::RecordHttpStream, 0, &reply);
        proxy_a.release_early_events(&PostReplyAction::RecordHttpStream, 0, &reply, |_, _, _, _| {});
    };
    answer_open(42);

    // Owner A can control stream 42; foreign guest B cannot hijack it.
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_GRANT_READ_CREDITS, &encode_credits(42, 1024)), ProxyAction::Forward { .. }));
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_WRITE_STREAM_CHUNK, &encode_chunk(42, b"hi", false)), ProxyAction::Forward { .. }));
    assert!(matches!(proxy_b.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_GRANT_READ_CREDITS, &encode_credits(42, 1024)), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    assert!(matches!(proxy_b.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_WRITE_STREAM_CHUNK, &encode_chunk(42, b"hi", false)), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    assert!(matches!(proxy_b.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_CANCEL_STREAM, &42u64.to_le_bytes()), ProxyAction::Deny(NvModStatus::PermissionDenied)));

    // Events: owner observes head/chunk/closed; foreign guest & non-stream/retained events are dropped.
    let ev42 = [42u64.to_le_bytes().as_slice(), b"payload"].concat();
    assert!(proxy_a.filter_event(HostServiceId(SVC_HTTP), NV_MOD_HTTP_EVENT_RESPONSE_HEAD, 0, &ev42).is_some());
    assert!(proxy_a.filter_event(HostServiceId(SVC_HTTP), NV_MOD_HTTP_EVENT_STREAM_CHUNK, 0, &ev42).is_some());
    assert!(proxy_b.filter_event(HostServiceId(SVC_HTTP), NV_MOD_HTTP_EVENT_STREAM_CHUNK, 0, &ev42).is_none());
    assert!(proxy_a.filter_event(HostServiceId(SVC_HTTP), NV_MOD_HTTP_EVENT_STREAM_CHUNK, NV_DIRECT_EVENT_FLAG_RETAINED, &ev42).is_none());
    assert!(proxy_a.filter_event(HostServiceId(SVC_HTTP), NV_MOD_HTTP_EVENT_TRANSFER_PROGRESS, 0, &ev42).is_none());
    assert!(proxy_a.filter_event(HostServiceId(SVC_HTTP), NV_MOD_HTTP_EVENT_AUTH_CHALLENGE, 0, &ev42).is_none());

    // stream_closed delivers once and removes ownership so subsequent ops/events fail.
    assert!(proxy_a.filter_event(HostServiceId(SVC_HTTP), NV_MOD_HTTP_EVENT_STREAM_CLOSED, 0, &ev42).is_some());
    assert!(proxy_a.filter_event(HostServiceId(SVC_HTTP), NV_MOD_HTTP_EVENT_STREAM_CHUNK, 0, &ev42).is_none());
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_GRANT_READ_CREDITS, &encode_credits(42, 1)), ProxyAction::Deny(NvModStatus::PermissionDenied)));

    // The cap of 64 counts opens still in flight; an ended or failed stream frees its slot, and a
    // cancelled one keeps it until the host confirms the close.
    let cap_req = encode_open("https://nativeview.org/cap");
    let open = || proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_OPEN_STREAM, &cap_req);
    for _ in 0..64 {
        assert!(matches!(open(), ProxyAction::Forward { .. }));
    }
    assert!(matches!(open(), ProxyAction::Deny(NvModStatus::IoError)));
    for id in 1..=63 {
        answer_open(id);
    }
    assert!(matches!(open(), ProxyAction::Deny(NvModStatus::IoError)));
    let _ = proxy_a.apply_post_reply(&PostReplyAction::RecordHttpStream, NvModStatus::IoError.as_i32(), &[]);
    assert!(matches!(open(), ProxyAction::Forward { .. }));
    proxy_a.abandon_call(&PostReplyAction::RecordHttpStream);
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_CANCEL_STREAM, &1u64.to_le_bytes()), ProxyAction::Forward { .. }));
    assert!(proxy_a.filter_event(HostServiceId(SVC_HTTP), NV_MOD_HTTP_EVENT_STREAM_CLOSED, 0, &1u64.to_le_bytes()).is_some());
    assert!(matches!(open(), ProxyAction::Forward { .. }));

    // P2 #15: send_beacon validates body_source size and denies Stream/Multipart/File.
    let encode_beacon = |req: HttpRequest| {
        let mut w = ByteWriter::new();
        w.put_u64(0).unwrap();
        req.encode(&mut w).unwrap();
        w.into_bytes()
    };
    let big_bytes = HttpRequest::get("https://nativeview.org/b").with_body_source(HttpBodySource::Bytes(vec![1u8; 70_000]));
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_SEND_BEACON, &encode_beacon(big_bytes)), ProxyAction::Deny(NvModStatus::InvalidArg)));
    let ok_bytes = HttpRequest::get("https://nativeview.org/b").with_body_source(HttpBodySource::Bytes(b"ok".to_vec()));
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_SEND_BEACON, &encode_beacon(ok_bytes)), ProxyAction::Forward { .. }));
    let mut hidden = HttpRequest::get("https://nativeview.org/b").with_body_source(HttpBodySource::Empty);
    hidden.body = vec![1];
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_SEND_BEACON, &encode_beacon(hidden)), ProxyAction::Deny(NvModStatus::InvalidArg)));
    let stream_b = HttpRequest::get("https://nativeview.org/b").with_body_source(HttpBodySource::Stream);
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_SEND_BEACON, &encode_beacon(stream_b)), ProxyAction::Deny(NvModStatus::InvalidArg)));
    let mp_b = HttpRequest::get("https://nativeview.org/b").with_body_source(HttpBodySource::Multipart {
        boundary: None,
        parts: vec![HttpMultipartPart { name: "a".into(), filename: None, content_type: None, headers: Vec::new(), source: HttpMultipartSource::Bytes(b"x".to_vec()) }],
    });
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_SEND_BEACON, &encode_beacon(mp_b)), ProxyAction::Deny(NvModStatus::InvalidArg)));
    let file_b = HttpRequest::get("https://nativeview.org/b").with_body_source(HttpBodySource::File { path: "/etc/passwd".into(), offset: 0, length: None });
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_SEND_BEACON, &encode_beacon(file_b)), ProxyAction::Deny(NvModStatus::PermissionDenied)));
}

#[test]
fn http_stream_events_that_overtake_the_open_reply_are_delivered_in_order_and_only_to_the_owner() {
    use nativeview_http::{
        NV_MOD_HTTP_EVENT_RESPONSE_HEAD, NV_MOD_HTTP_EVENT_STREAM_CHUNK,
        NV_MOD_HTTP_EVENT_STREAM_CLOSED, NV_MOD_HTTP_METHOD_CANCEL_STREAM,
        NV_MOD_HTTP_METHOD_OPEN_STREAM,
    };

    let tmp = tempfile::tempdir().unwrap();
    let (_perms, proxy) = proxy_with_root(tmp.path(), SurfaceId::new(11, 0));
    let mut w = ByteWriter::new();
    w.put_u64(0).unwrap();
    HttpRequest::get("https://nativeview.org/s").encode(&mut w).unwrap();
    w.put_u32(4096).unwrap();
    let open_req = w.into_bytes();
    let open = || {
        assert!(matches!(
            proxy.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_OPEN_STREAM, &open_req),
            ProxyAction::Forward { .. }
        ));
    };
    let event = |id: u64, tag: u8| [id.to_le_bytes().as_slice(), &[tag]].concat();
    let emit = |id: u64, event_id: u32, tag: u8| {
        proxy
            .filter_event(HostServiceId(SVC_HTTP), event_id, 0, &event(id, tag))
            .is_some()
    };
    let action = PostReplyAction::RecordHttpStream;
    let reply = 7u64.to_le_bytes();

    // Everything about stream 7, its end included, happens before the guest learns the id. Stream
    // 9 belongs to someone else.
    open();
    assert!(!emit(7, NV_MOD_HTTP_EVENT_RESPONSE_HEAD, 0));
    assert!(!emit(9, NV_MOD_HTTP_EVENT_STREAM_CHUNK, 9));
    assert!(!emit(7, NV_MOD_HTTP_EVENT_STREAM_CHUNK, 1));
    let _ = proxy.apply_post_reply(&action, 0, &reply);
    assert!(!emit(7, NV_MOD_HTTP_EVENT_STREAM_CLOSED, 2), "must not overtake the held events");
    let mut seen = Vec::new();
    proxy.release_early_events(&action, 0, &reply, |_, id, _, bytes| seen.push((id, bytes)));
    assert_eq!(
        seen,
        [
            (NV_MOD_HTTP_EVENT_RESPONSE_HEAD, event(7, 0)),
            (NV_MOD_HTTP_EVENT_STREAM_CHUNK, event(7, 1)),
            (NV_MOD_HTTP_EVENT_STREAM_CLOSED, event(7, 2)),
        ]
    );
    // The stream has ended, so its slot is free and its id grants nothing.
    assert!(matches!(
        proxy.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_CANCEL_STREAM, &reply),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));

    // Events held for a stream nobody claimed are gone once no open call is left.
    open();
    assert!(!emit(9, NV_MOD_HTTP_EVENT_STREAM_CHUNK, 9));
    let _ = proxy.apply_post_reply(&action, 0, &8u64.to_le_bytes());
    let mut seen = 0;
    proxy.release_early_events(&action, 0, &9u64.to_le_bytes(), |_, _, _, _| seen += 1);
    assert_eq!(seen, 0);
}
