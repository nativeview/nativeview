//! Exhaustive tests for `OriginId`, `PermissionStore`, `OriginPolicyProxy` across ALL 21
//! Direct-FFI modules, deny-by-default unknown services, and
//! `DirectEventHub` event isolation (`filter_event`).

use std::sync::{Arc, Mutex};

use nativeview_abi::{HostServiceId, InterfaceId, NvModStatus, SurfaceId, NV_DIRECT_EVENT_FLAG_RETAINED};
use nativeview_codec::{ByteReader, ByteSink, ByteWriter, NvDecode, NvEncode, DEFAULT_MAX_BYTES};
use nativeview_guest_wasm::policy::{
    lookup_module_policy, Capability, OriginId, OriginPolicyConfig, OriginPolicyProxy,
    PermissionDecision, PermissionStore, PolicyTier, PostReplyAction, ProxyAction,
    ORIGIN_POLICY_TABLE, SVC_AI, SVC_APP_LIFECYCLE, SVC_APP_SCENE, SVC_ASSETS, SVC_AUDIO,
    SVC_BIOMETRICS, SVC_CAMERA, SVC_CHARTS, SVC_CLIPBOARD, SVC_DESKTOP_MENU, SVC_DOCUMENT_EXTRACT,
    SVC_DRAG_OUT, SVC_FILESYSTEM, SVC_FONTS, SVC_GESTURES, SVC_GPU_CANVAS, SVC_GRAPH_LAYOUT,
    SVC_HAPTICS, SVC_HTTP, SVC_I18N, SVC_ICONS, SVC_LINKING, SVC_LOCATION, SVC_LOTTIE, SVC_MATH,
    SVC_MDX, SVC_MEDIA_FIT, SVC_MEDIA_PICKER, SVC_MOTION, SVC_NETWORK, SVC_NOTIFICATIONS,
    SVC_PERMISSIONS, SVC_PRINT, SVC_QUERY, SVC_ROUTER, SVC_SECURE_STORE, SVC_SENSORS, SVC_SHARE,
    SVC_SHORTCUTS, SVC_SPLASH, SVC_STORAGE, SVC_SVG, SVC_SYNC, SVC_SYSTEM_ENV, SVC_TV, SVC_UPDATER,
    SVC_VAULT, SVC_VIDEO, SVC_WEBVIEW, SVC_WEB_AUTH, SVC_WIDGETS,
};
use nativeview_http::HttpRequest;
use nativeview_storage::spec::{
    NV_MOD_STORAGE_METHOD_DELETE, NV_MOD_STORAGE_METHOD_GET, NV_MOD_STORAGE_METHOD_PUT,
};
use nv_runtime::direct::wire_dispatch::DirectCallPolicy;

fn make_proxy(origin: &str, perms: Arc<PermissionStore>) -> OriginPolicyProxy {
    let mut cfg = OriginPolicyConfig::new(origin);
    cfg.surface_id = Some(SurfaceId::new(1, 0));
    cfg.asset_base = Some(format!("{origin}/assets/"));
    cfg.allowed_http_origins = vec!["https://api.partner.example".into()];
    OriginPolicyProxy::new(cfg, perms)
}

#[test]
fn origin_id_is_128_bit_sha256_hex_and_collision_resistant() {
    let a = OriginId::from_canonical_origin("https://nativeview.org");
    let b = OriginId::from_canonical_origin("https://docs.nativeview.org");
    let c = OriginId::from_canonical_origin("https://nativeview.org:8443");
    assert_eq!(a.as_hex().len(), 32);
    assert!(a.as_hex().bytes().all(|ch| matches!(ch, b'0'..=b'9' | b'a'..=b'f')));
    assert_ne!(a, b);
    assert_ne!(a, c);
    assert_ne!(b, c);
}

#[test]
fn policy_table_covers_all_direct_modules_and_denies_unknown() {
    assert_eq!(ORIGIN_POLICY_TABLE.len(), 52);
    for denied in [SVC_AUDIO, SVC_FONTS, SVC_APP_LIFECYCLE, SVC_DRAG_OUT, SVC_LOCATION, SVC_PRINT, SVC_SENSORS] {
        assert_eq!(lookup_module_policy(denied).map(|e| e.tier), Some(PolicyTier::Denied));
    }
    assert_eq!(
        lookup_module_policy(nativeview_guest_wasm::policy::SVC_WEBSOCKET).map(|e| e.tier),
        Some(PolicyTier::Denied)
    );
    assert_eq!(
        lookup_module_policy(SVC_UPDATER).map(|e| e.tier),
        Some(PolicyTier::Denied)
    );
    assert_eq!(lookup_module_policy(SVC_BIOMETRICS).map(|e| e.tier), Some(PolicyTier::Denied));
    assert_eq!(lookup_module_policy(SVC_PERMISSIONS).map(|e| e.tier), Some(PolicyTier::Denied));
    assert_eq!(lookup_module_policy(SVC_NETWORK).map(|e| e.tier), Some(PolicyTier::Restricted));
    assert_eq!(lookup_module_policy(SVC_LOTTIE).map(|e| e.tier), Some(PolicyTier::Restricted));
    assert_eq!(lookup_module_policy(SVC_SVG).map(|e| e.tier), Some(PolicyTier::Restricted));
    let mut unique = std::collections::BTreeSet::new();
    for entry in ORIGIN_POLICY_TABLE {
        assert!(
            entry.interface_id >= nativeview_abi::NV_HYBRID_INTERFACE_ID_BASE,
            "service `{}` ID 0x{:08X} overlaps reserved core range",
            entry.module_dir,
            entry.interface_id
        );
        assert!(
            unique.insert(entry.interface_id),
            "duplicate interface_id 0x{:08X} in ORIGIN_POLICY_TABLE",
            entry.interface_id
        );
        assert!(
            lookup_module_policy(entry.interface_id).is_some(),
            "missing policy entry for `{}` (0x{:08X})",
            entry.module_dir,
            entry.interface_id
        );
    }
    assert!(lookup_module_policy(0x0025).is_none());
    assert!(lookup_module_policy(0x9999).is_none());

    let perms = Arc::new(PermissionStore::in_memory());
    let proxy = make_proxy("https://nativeview.org", perms);
    assert!(matches!(
        proxy.evaluate_call(0x9999, 1, &[]),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));
    // On-device AI is auto-granted and forwarded untouched, like the browser Prompt API.
    assert!(matches!(
        proxy.evaluate_call(SVC_AI, 1, &[]),
        ProxyAction::Forward { .. }
    ));
}

#[test]
fn permission_store_persists_and_clear_origin_data_wipes_everything() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let origin = OriginId::from_canonical_origin("https://example.org");
    let other = OriginId::from_canonical_origin("https://other.org");

    {
        let store = PermissionStore::with_data_root(tmp.path());
        store.grant(&origin, Capability::Camera);
        store.deny(&origin, Capability::Notifications);
        store.grant(&other, Capability::Camera);
        store.record_secure_key(&origin, &format!("nv-guest:{}:auth", origin.as_hex()), "alice");

        let st_dir = store.origin_storage_dir(&origin).expect("storage dir");
        let tmp_dir = store.origin_tmp_dir(&origin).expect("tmp dir");
        std::fs::create_dir_all(&st_dir).expect("mkdir storage");
        std::fs::create_dir_all(&tmp_dir).expect("mkdir tmp");
        std::fs::write(st_dir.join("data.wal"), b"secret").expect("write storage");
        std::fs::write(tmp_dir.join("photo.jpg"), b"jpg").expect("write tmp");
    }

    // Reopen from disk to prove persistence via nativeview-storage WAL.
    let reopened = PermissionStore::with_data_root(tmp.path());
    assert_eq!(reopened.decision(&origin, Capability::Camera), PermissionDecision::Granted);
    assert_eq!(reopened.decision(&origin, Capability::Notifications), PermissionDecision::Denied);
    assert_eq!(reopened.tracked_secure_keys(&origin).len(), 1);

    let deleted_keys = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let dk = Arc::clone(&deleted_keys);
    let report = reopened.clear_origin_data(
        &origin,
        Some(&move |svc, acct| {
            dk.lock().unwrap().push((svc.to_owned(), acct.to_owned()));
        }),
    );

    assert_eq!(report.permissions_cleared, 2);
    assert_eq!(report.secure_keys_deleted, 1);
    assert!(report.storage_dir_removed);
    assert!(report.tmp_dir_removed);
    assert_eq!(reopened.decision(&origin, Capability::Camera), PermissionDecision::Prompt);
    assert_eq!(reopened.decision(&other, Capability::Camera), PermissionDecision::Granted);
    assert_eq!(deleted_keys.lock().unwrap().len(), 1);
}

#[test]
fn auto_granted_unsupported_and_denied_modules() {
    let perms = Arc::new(PermissionStore::in_memory());
    let proxy = make_proxy("https://nativeview.org", perms);

    for id in [
        SVC_SYSTEM_ENV,
        SVC_HAPTICS,
        SVC_SPLASH,
        SVC_CHARTS,
        SVC_GESTURES,
        SVC_GRAPH_LAYOUT,
        SVC_ICONS,
        SVC_MEDIA_FIT,
        SVC_MOTION,
        SVC_SHORTCUTS,
        SVC_TV,
        SVC_I18N,
        SVC_MATH,
        SVC_MDX,
        SVC_QUERY,
        SVC_ROUTER,
        SVC_SYNC,
    ] {
        assert_eq!(lookup_module_policy(id).unwrap().tier, PolicyTier::AutoGranted);
        assert!(matches!(
            proxy.evaluate_call(id, 1, &[]),
            ProxyAction::Forward { .. }
        ));
    }
    assert_eq!(lookup_module_policy(SVC_DOCUMENT_EXTRACT).unwrap().tier, PolicyTier::Restricted);
    assert!(matches!(
        proxy.evaluate_call(SVC_DOCUMENT_EXTRACT, 1, &[]),
        ProxyAction::Forward { .. }
    ));
    assert!(matches!(
        proxy.evaluate_call(
            SVC_DOCUMENT_EXTRACT,
            nativeview_document_extract::spec::NV_MOD_DOCUMENT_EXTRACT_METHOD_EXTRACT_FILE_ASYNC,
            &[]
        ),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));
    assert_eq!(lookup_module_policy(SVC_GPU_CANVAS).unwrap().tier, PolicyTier::Restricted);
    assert!(matches!(
        proxy.evaluate_call(SVC_GPU_CANVAS, 1, &[]),
        ProxyAction::Forward { .. }
    ));
    // filesystem -> Unsupported in v1
    assert!(matches!(
        proxy.evaluate_call(SVC_FILESYSTEM, 1, &[]),
        ProxyAction::Deny(NvModStatus::Unsupported)
    ));
    // desktop-menu, widgets, assets, vault -> Denied
    for id in [SVC_DESKTOP_MENU, SVC_WIDGETS, SVC_ASSETS, SVC_VAULT] {
        assert_eq!(lookup_module_policy(id).unwrap().tier, PolicyTier::Denied);
        assert!(matches!(
            proxy.evaluate_call(id, 1, &[]),
            ProxyAction::Deny(NvModStatus::PermissionDenied)
        ));
    }
}

#[test]
fn storage_origin_isolation_and_quota_enforcement() {
    let perms = Arc::new(PermissionStore::in_memory());
    let mut cfg_a = OriginPolicyConfig::new("https://a.example");
    cfg_a.storage_quota_bytes = 64;
    let proxy_a = OriginPolicyProxy::new(cfg_a, Arc::clone(&perms));
    let proxy_b = OriginPolicyProxy::new(OriginPolicyConfig::new("https://b.example"), perms);

    let encode_put = |ns: &str, k: &[u8], v: &[u8]| {
        let mut w = ByteWriter::new();
        w.put_str(ns).unwrap();
        w.put_bytes(k).unwrap();
        w.put_bytes(v).unwrap();
        w.into_bytes()
    };
    let encode_key = |ns: &str, k: &[u8]| {
        let mut w = ByteWriter::new();
        w.put_str(ns).unwrap();
        w.put_bytes(k).unwrap();
        w.into_bytes()
    };

    // Put inside quota succeeds.
    let put_req = encode_put("app", b"k1", &[7u8; 30]);
    assert!(matches!(
        proxy_a.evaluate_call(SVC_STORAGE, NV_MOD_STORAGE_METHOD_PUT, &put_req),
        ProxyAction::LocalReply { status: NvModStatus::Ok, .. }
    ));

    // Origin B cannot see Origin A's key.
    let get_req = encode_key("app", b"k1");
    match proxy_b.evaluate_call(SVC_STORAGE, NV_MOD_STORAGE_METHOD_GET, &get_req) {
        ProxyAction::LocalReply { status: NvModStatus::Ok, payload } => {
            assert_eq!(payload, vec![0u8]); // Option::None
        }
        _ => panic!("expected LocalReply None for origin B"),
    }

    // Exceeding quota fails with IoError.
    let over_req = encode_put("app", b"k2", &[9u8; 40]);
    assert!(matches!(
        proxy_a.evaluate_call(SVC_STORAGE, NV_MOD_STORAGE_METHOD_PUT, &over_req),
        ProxyAction::Deny(NvModStatus::IoError)
    ));

    // Deleting k1 frees quota so k2 now fits.
    assert!(matches!(
        proxy_a.evaluate_call(SVC_STORAGE, NV_MOD_STORAGE_METHOD_DELETE, &get_req),
        ProxyAction::LocalReply { status: NvModStatus::Ok, .. }
    ));
    assert!(matches!(
        proxy_a.evaluate_call(SVC_STORAGE, NV_MOD_STORAGE_METHOD_PUT, &over_req),
        ProxyAction::LocalReply { status: NvModStatus::Ok, .. }
    ));
}

#[test]
fn secure_store_prefixes_service_and_leaves_account_intact() {
    let perms = Arc::new(PermissionStore::in_memory());
    let proxy = make_proxy("https://nativeview.org", Arc::clone(&perms));

    let mut w = ByteWriter::new();
    w.put_str("tokens").unwrap();
    w.put_str("user@example.com").unwrap();
    w.put_bytes(b"s3cr3t").unwrap();
    let req = w.into_bytes();

    match proxy.evaluate_call(SVC_SECURE_STORE, 2, &req) {
        ProxyAction::Forward { req: rewritten, .. } => {
            let mut r = ByteReader::new(&rewritten);
            let svc = r.read_str(DEFAULT_MAX_BYTES).unwrap();
            let acct = r.read_str(DEFAULT_MAX_BYTES).unwrap();
            let secret = r.read_bytes(DEFAULT_MAX_BYTES).unwrap();
            assert_eq!(svc, format!("nv-guest:{}:tokens", proxy.origin_id().as_hex()));
            assert_eq!(acct, "user@example.com");
            assert_eq!(secret, b"s3cr3t");
        }
        _ => panic!("expected rewritten Forward"),
    }
    assert_eq!(perms.tracked_secure_keys(proxy.origin_id()).len(), 1);
}

#[test]
fn linking_clipboard_share_web_auth_and_app_scene_policies() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let perms = Arc::new(PermissionStore::with_data_root(tmp.path()));
    let proxy = make_proxy("https://nativeview.org", Arc::clone(&perms));

    let enc_str = |s: &str| {
        let mut w = ByteWriter::new();
        w.put_str(s).unwrap();
        w.into_bytes()
    };

    // Linking: allow https/mailto/tel; block nv://, file://, custom://
    assert!(matches!(proxy.evaluate_call(SVC_LINKING, 1, &enc_str("https://rust-lang.org")), ProxyAction::Forward { .. }));
    assert!(matches!(proxy.evaluate_call(SVC_LINKING, 1, &enc_str("mailto:hi@example.com")), ProxyAction::Forward { .. }));
    assert!(matches!(proxy.evaluate_call(SVC_LINKING, 1, &enc_str("nv://pair?host=127.0.0.1")), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    assert!(matches!(proxy.evaluate_call(SVC_LINKING, 1, &enc_str("file:///etc/passwd")), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    assert!(matches!(proxy.evaluate_call(SVC_LINKING, 1, &enc_str("myapp://hijack")), ProxyAction::Deny(NvModStatus::PermissionDenied)));

    // Linking pending queue isolated per origin.
    proxy.push_pending_url("https://nativeview.org/docs/camera");
    match proxy.evaluate_call(SVC_LINKING, 3, &[]) {
        ProxyAction::LocalReply { status: NvModStatus::Ok, payload } => {
            let mut r = ByteReader::new(&payload);
            assert!(r.read_bool().unwrap());
            assert_eq!(r.read_str(DEFAULT_MAX_BYTES).unwrap(), "https://nativeview.org/docs/camera");
        }
        _ => panic!("expected queued URL"),
    }

    // Clipboard: read_files/write_files always denied; read requires gesture + ClipboardRead.
    assert!(matches!(proxy.evaluate_call(SVC_CLIPBOARD, 16, &[]), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    assert!(matches!(proxy.evaluate_call(SVC_CLIPBOARD, 17, &[]), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    assert!(matches!(proxy.evaluate_call(SVC_CLIPBOARD, 1, &[]), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    proxy.set_user_gesture(true);
    assert!(matches!(proxy.evaluate_call(SVC_CLIPBOARD, 2, &enc_str("hi")), ProxyAction::Forward { .. }));
    assert!(matches!(proxy.evaluate_call(SVC_CLIPBOARD, 1, &[]), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    perms.grant(proxy.origin_id(), Capability::ClipboardRead);
    assert!(matches!(proxy.evaluate_call(SVC_CLIPBOARD, 1, &[]), ProxyAction::Forward { .. }));

    // Share: blocks /etc/passwd, allows file inside origin sandbox.
    let mut bad_share = ByteWriter::new();
    Option::<String>::None.encode(&mut bad_share).unwrap();
    Option::<String>::None.encode(&mut bad_share).unwrap();
    Option::<String>::None.encode(&mut bad_share).unwrap();
    vec!["/etc/passwd".to_owned()].encode(&mut bad_share).unwrap();
    Option::<String>::None.encode(&mut bad_share).unwrap();
    assert!(matches!(
        proxy.evaluate_call(SVC_SHARE, 2, &bad_share.into_bytes()),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));

    let safe_path = perms
        .origin_tmp_dir(proxy.origin_id())
        .unwrap()
        .join("export.png")
        .to_string_lossy()
        .into_owned();
    let mut ok_share = ByteWriter::new();
    Option::<String>::None.encode(&mut ok_share).unwrap();
    Some("hello".to_owned()).encode(&mut ok_share).unwrap();
    Option::<String>::None.encode(&mut ok_share).unwrap();
    vec![safe_path].encode(&mut ok_share).unwrap();
    Option::<String>::None.encode(&mut ok_share).unwrap();
    assert!(matches!(
        proxy.evaluate_call(SVC_SHARE, 2, &ok_share.into_bytes()),
        ProxyAction::Forward { .. }
    ));

    // WebAuth: forces ephemeral_session = true and scopes callback_scheme.
    let mut wa = ByteWriter::new();
    wa.put_str("https://idp.example/auth").unwrap();
    wa.put_str("evil-scheme").unwrap();
    wa.put_bool(false).unwrap();
    match proxy.evaluate_call(SVC_WEB_AUTH, 2, &wa.into_bytes()) {
        ProxyAction::Forward { req: rewritten, .. } => {
            let mut r = ByteReader::new(&rewritten);
            assert_eq!(r.read_str(DEFAULT_MAX_BYTES).unwrap(), "https://idp.example/auth");
            assert!(r.read_str(DEFAULT_MAX_BYTES).unwrap().starts_with("nv-auth-"));
            assert!(r.read_bool().unwrap(), "ephemeral_session must be forced true");
        }
        _ => panic!("expected rewritten web-auth Forward"),
    }

    use nativeview_app_scene as scene;
    let mut title_req = ByteWriter::new();
    title_req.put_u32(SurfaceId::new(1, 0).raw()).unwrap();
    title_req.put_str("Docs").unwrap();
    let title = title_req.into_bytes();
    for (m, r) in [(scene::METHOD_SET_SURFACE_TITLE, title.as_slice()), (scene::METHOD_CAPABILITIES, &[][..]), (scene::METHOD_LIST_DISPLAYS, &[][..])] {
        assert!(matches!(proxy.evaluate_call(SVC_APP_SCENE, m, r), ProxyAction::Forward { .. }));
        assert_eq!(proxy.admit(InterfaceId(SVC_APP_SCENE), m, r), Ok(()));
    }
    for m in [scene::METHOD_SET_APP_PRESENCE, scene::METHOD_SET_APP_BADGE, scene::METHOD_SET_APP_PROGRESS, scene::METHOD_REQUEST_APP_QUIT, scene::METHOD_FOCUS_SURFACE, scene::METHOD_RESPOND_CLOSE_REQUEST] {
        assert!(matches!(proxy.evaluate_call(SVC_APP_SCENE, m, &[]), ProxyAction::Deny(NvModStatus::PermissionDenied)));
        assert_eq!(proxy.admit(InterfaceId(SVC_APP_SCENE), m, &[]), Err(NvModStatus::PermissionDenied));
    }
}

#[test]
fn notifications_webview_camera_video_media_picker_http_and_event_filtering() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let perms = Arc::new(PermissionStore::with_data_root(tmp.path()));
    let proxy = make_proxy("https://nativeview.org", Arc::clone(&perms));

    // --- Notifications ---
    // Push & badge methods are always denied.
    assert!(matches!(proxy.evaluate_call(SVC_NOTIFICATIONS, 11, &[]), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    assert!(matches!(proxy.evaluate_call(SVC_NOTIFICATIONS, 13, &[]), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    perms.grant(proxy.origin_id(), Capability::Notifications);
    let mut notif = ByteWriter::new();
    notif.put_str("reminder-1").unwrap();
    notif.put_str("Title").unwrap();
    notif.put_str("Body").unwrap();
    Option::<String>::None.encode(&mut notif).unwrap();
    Option::<String>::None.encode(&mut notif).unwrap();
    Option::<String>::None.encode(&mut notif).unwrap();
    notif.put_u8(1).unwrap();
    notif.put_bool(false).unwrap();
    Some(99u32).encode(&mut notif).unwrap(); // badge must be stripped
    Option::<String>::None.encode(&mut notif).unwrap();
    notif.put_bool(false).unwrap(); // no trigger
    notif.put_u32(0).unwrap(); // 0 actions
    notif.put_u32(0).unwrap(); // 0 attachments
    notif.put_u32(0).unwrap(); // 0 data
    let os_id = match proxy.evaluate_call(SVC_NOTIFICATIONS, 4, &notif.into_bytes()) {
        ProxyAction::Forward { req: rewritten, .. } => {
            let mut r = ByteReader::new(&rewritten);
            let id = r.read_str(DEFAULT_MAX_BYTES).unwrap().to_owned();
            assert!(id.starts_with("nvg-"));
            id
        }
        _ => panic!("expected rewritten notification"),
    };
    // Inbound dismissed event translates opaque OS ID back to guest ID; foreign ID is dropped!
    let mut ev_own = ByteWriter::new();
    ev_own.put_str(&os_id).unwrap();
    let ev_own_bytes = ev_own.into_bytes();
    let translated = proxy
        .filter_event(HostServiceId(SVC_NOTIFICATIONS), 2, 0, &ev_own_bytes)
        .expect("own notification event passes");
    let mut r = ByteReader::new(&translated);
    assert_eq!(r.read_str(DEFAULT_MAX_BYTES).unwrap(), "reminder-1");

    let mut ev_foreign = ByteWriter::new();
    ev_foreign.put_str("nvg-otherorigin-1").unwrap();
    assert!(proxy.filter_event(HostServiceId(SVC_NOTIFICATIONS), 2, 0, &ev_foreign.into_bytes()).is_none());
    // Push token / push received events always dropped.
    assert!(proxy.filter_event(HostServiceId(SVC_NOTIFICATIONS), 3, 0, &[]).is_none());

    // cancel_all yields only this origin's tracked IDs.
    match proxy.evaluate_call(SVC_NOTIFICATIONS, 6, &[]) {
        ProxyAction::CancelNotifications { os_ids } => assert_eq!(os_ids, vec![os_id]),
        _ => panic!("expected CancelNotifications"),
    }

    // --- WebView ---
    perms.grant(proxy.origin_id(), Capability::WebView);
    let mut wv = ByteWriter::new();
    wv.put_str("https://nativeview.org/embed").unwrap();
    wv.put_bool(true).unwrap();
    wv.put_bool(true).unwrap();
    Option::<String>::None.encode(&mut wv).unwrap();
    Some("spoofed-partition".to_owned()).encode(&mut wv).unwrap();
    wv.put_bool(false).unwrap();
    let post = match proxy.evaluate_call(SVC_WEBVIEW, 2, &wv.into_bytes()) {
        ProxyAction::Forward { req: rewritten, post_reply } => {
            let mut r = ByteReader::new(&rewritten);
            let _ = r.read_str(DEFAULT_MAX_BYTES).unwrap();
            let _ = r.read_bool().unwrap();
            let _ = r.read_bool().unwrap();
            let _ = Option::<String>::decode(&mut r).unwrap();
            let part = Option::<String>::decode(&mut r).unwrap();
            let route = part.unwrap();
            assert!(route.starts_with("http://") && route.contains("@127.0.0.1:"));
            assert!(route.ends_with(proxy.origin_id().as_hex()));
            assert!(r.read_bool().unwrap(), "the guest owns an isolated network store");
            post_reply
        }
        _ => panic!("expected rewritten webview create_session"),
    };
    let _ = proxy.apply_post_reply(&post, 0, &7u32.to_le_bytes());
    // evaluate_script is denied for untrusted guests; file:// navigate rejected!
    let mut eval_req = ByteWriter::new();
    eval_req.put_u32(7).unwrap();
    eval_req.put_str("1+1").unwrap();
    assert!(matches!(
        proxy.evaluate_call(SVC_WEBVIEW, 14, &eval_req.into_bytes()),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));
    let mut bad_nav = ByteWriter::new();
    bad_nav.put_u32(7).unwrap();
    bad_nav.put_str("file:///etc/passwd").unwrap();
    assert!(matches!(proxy.evaluate_call(SVC_WEBVIEW, 4, &bad_nav.into_bytes()), ProxyAction::Deny(NvModStatus::PermissionDenied)));

    // --- Camera ---
    perms.grant(proxy.origin_id(), Capability::Camera);
    let _ = proxy.apply_post_reply(&PostReplyAction::RecordCameraSession, 0, &42u32.to_le_bytes());
    let mut photo_req = ByteWriter::new();
    photo_req.put_u32(42).unwrap();
    photo_req.put_u8(0).unwrap();
    photo_req.put_u8(85).unwrap();
    photo_req.put_bool(false).unwrap();
    photo_req.put_bool(true).unwrap();
    Some("/etc/evil.jpg".to_owned()).encode(&mut photo_req).unwrap();
    photo_req.put_u8(0).unwrap();
    photo_req.put_bool(false).unwrap();
    match proxy.evaluate_call(SVC_CAMERA, 19, &photo_req.into_bytes()) {
        ProxyAction::Forward { req: rewritten, .. } => {
            let mut r = ByteReader::new(&rewritten);
            assert_eq!(r.read_u32().unwrap(), 42);
            let _ = (r.read_u8(), r.read_u8(), r.read_bool(), r.read_bool());
            let path = Option::<String>::decode(&mut r).unwrap().unwrap();
            assert!(path.contains(proxy.origin_id().as_hex()));
            assert!(std::path::Path::new(&path).ends_with("tmp/evil.jpg"), "{path}");
        }
        _ => panic!("expected sandboxed photo path"),
    }
    // Foreign camera session event dropped.
    assert!(proxy.filter_event(HostServiceId(SVC_CAMERA), 2, 0, &99u32.to_le_bytes()).is_none());
    assert!(proxy.filter_event(HostServiceId(SVC_CAMERA), 2, 0, &42u32.to_le_bytes()).is_some());

    // --- Video & Media Picker ---
    let empty = nativeview_video::VideoPlayerConfig {
        source_uri: String::new(),
        autoplay: false,
        muted: false,
        looping: false,
        allow_background_audio: false,
        volume: 1.0,
        playback_rate: 1.0,
        progress_interval_ms: 0,
    }
    .encode_to_vec()
    .unwrap();
    let ProxyAction::Forward { post_reply, .. } = proxy.evaluate_call(SVC_VIDEO, 2, &empty) else {
        panic!("a player without a source");
    };
    let _ = proxy.apply_post_reply(&post_reply, 0, &3u32.to_le_bytes());
    let mut bad_vid = ByteWriter::new();
    bad_vid.put_u32(3).unwrap();
    bad_vid.put_str("file:///etc/passwd").unwrap();
    assert!(matches!(proxy.evaluate_call(SVC_VIDEO, 4, &bad_vid.into_bytes()), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    let mut ok_vid = ByteWriter::new();
    ok_vid.put_u32(3).unwrap();
    ok_vid.put_str("https://nativeview.org/clip.mp4").unwrap();
    assert!(matches!(proxy.evaluate_call(SVC_VIDEO, 4, &ok_vid.into_bytes()), ProxyAction::Forward { .. }));

    proxy.set_user_gesture(false);
    assert!(matches!(proxy.evaluate_call(SVC_MEDIA_PICKER, 2, &[]), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    proxy.set_user_gesture(true);
    assert!(matches!(proxy.evaluate_call(SVC_MEDIA_PICKER, 2, &[]), ProxyAction::Forward { .. }));

    // --- HTTP ---
    let same = HttpRequest::get("https://nativeview.org/api/v1").encode_to_vec().unwrap();
    let allowlisted = HttpRequest::get("https://api.partner.example/data").encode_to_vec().unwrap();
    let cross = HttpRequest::get("https://evil.example/exfil").encode_to_vec().unwrap();
    let ssrf = HttpRequest::get("https://169.254.169.254/latest/meta-data").encode_to_vec().unwrap();
    assert!(matches!(proxy.evaluate_call(SVC_HTTP, 1, &same), ProxyAction::Forward { .. }));
    // Cross-origin allowlisted URL requires explicit Capability::HttpCrossOrigin grant.
    assert!(matches!(proxy.evaluate_call(SVC_HTTP, 1, &allowlisted), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    perms.grant(proxy.origin_id(), Capability::HttpCrossOrigin);
    assert!(matches!(proxy.evaluate_call(SVC_HTTP, 1, &allowlisted), ProxyAction::Forward { .. }));
    assert!(matches!(proxy.evaluate_call(SVC_HTTP, 1, &cross), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    assert!(matches!(proxy.evaluate_call(SVC_HTTP, 1, &ssrf), ProxyAction::Deny(NvModStatus::PermissionDenied)));

    // --- DirectEventHub broadcast / retained isolation ---
    assert!(proxy.filter_event(HostServiceId(SVC_LINKING), 1, 0, &[]).is_none());
    assert!(proxy.filter_event(HostServiceId(SVC_DESKTOP_MENU), 1, 0, &[]).is_none());
    assert!(proxy.filter_event(HostServiceId(SVC_APP_SCENE), 1, 0, &[]).is_none());
    assert!(proxy.filter_event(HostServiceId(SVC_WIDGETS), 1, 0, &[]).is_none());
    assert!(proxy.filter_event(HostServiceId(SVC_SYSTEM_ENV), 1, NV_DIRECT_EVENT_FLAG_RETAINED, &[]).is_some());
    assert!(proxy.filter_event(HostServiceId(SVC_WEBVIEW), 1, NV_DIRECT_EVENT_FLAG_RETAINED, &7u32.to_le_bytes()).is_none());
}

#[test]
fn biometrics_permissions_network_lottie_and_svg_policies() {
    let proxy = make_proxy("https://nativeview.org", Arc::new(PermissionStore::in_memory()));

    // Biometrics & permissions are host-owned and denied on every method/event.
    for method in [
        nativeview_biometrics::NV_MOD_BIOMETRICS_METHOD_PROBE, nativeview_biometrics::NV_MOD_BIOMETRICS_METHOD_AUTHENTICATE,
        nativeview_biometrics::NV_MOD_BIOMETRICS_METHOD_CREATE_PASSKEY, nativeview_biometrics::NV_MOD_BIOMETRICS_METHOD_AUTHENTICATE_PASSKEY,
        nativeview_biometrics::NV_MOD_BIOMETRICS_METHOD_IS_CONDITIONAL_MEDIATION_AVAILABLE, nativeview_biometrics::NV_MOD_BIOMETRICS_METHOD_ABORT,
    ] {
        assert_eq!(proxy.admit(InterfaceId(SVC_BIOMETRICS), method, &[]), Err(NvModStatus::PermissionDenied));
        assert!(matches!(proxy.evaluate_call(SVC_BIOMETRICS, method, &[]), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    }
    for method in [
        nativeview_permissions::NV_MOD_PERMISSIONS_METHOD_CHECK,
        nativeview_permissions::NV_MOD_PERMISSIONS_METHOD_REQUEST,
        nativeview_permissions::NV_MOD_PERMISSIONS_METHOD_OPEN_APP_SETTINGS,
    ] {
        assert_eq!(proxy.admit(InterfaceId(SVC_PERMISSIONS), method, &[]), Err(NvModStatus::PermissionDenied));
        assert!(matches!(proxy.evaluate_call(SVC_PERMISSIONS, method, &[]), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    }
    for flags in [0, NV_DIRECT_EVENT_FLAG_RETAINED] {
        assert!(proxy.filter_event(HostServiceId(SVC_PERMISSIONS), nativeview_permissions::NV_MOD_PERMISSIONS_EVENT_CHANGED, flags, &[0, 1]).is_none());
    }

    // Network: only empty-arg `status` and validated retained `changed` snapshots pass.
    let net_status = nativeview_network::NV_MOD_NETWORK_METHOD_STATUS;
    assert_eq!(proxy.admit(InterfaceId(SVC_NETWORK), net_status, &[]), Ok(()));
    assert!(matches!(proxy.evaluate_call(SVC_NETWORK, net_status, &[]), ProxyAction::Forward { .. }));
    assert!(matches!(proxy.evaluate_call(SVC_NETWORK, net_status, &[0]), ProxyAction::Deny(NvModStatus::Codec)));
    for bad_method in [0, net_status + 1] {
        assert_eq!(proxy.admit(InterfaceId(SVC_NETWORK), bad_method, &[]), Err(NvModStatus::PermissionDenied));
        assert!(matches!(proxy.evaluate_call(SVC_NETWORK, bad_method, &[]), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    }
    let valid_snapshot = nativeview_network::NetworkStatus {
        online: true, link: nativeview_network::InterfaceType::Wifi, metered: false, constrained: false, expensive: false,
    }.encode_to_vec().unwrap();
    let net_ev = nativeview_network::NV_MOD_NETWORK_EVENT_CHANGED;
    assert_eq!(
        proxy.filter_event(HostServiceId(SVC_NETWORK), net_ev, NV_DIRECT_EVENT_FLAG_RETAINED, &valid_snapshot).as_deref(),
        Some(valid_snapshot.as_slice())
    );
    assert!(proxy.filter_event(HostServiceId(SVC_NETWORK), net_ev, 0, &valid_snapshot).is_none());
    assert!(proxy.filter_event(HostServiceId(SVC_NETWORK), net_ev, NV_DIRECT_EVENT_FLAG_RETAINED | 2, &valid_snapshot).is_none());
    assert!(proxy.filter_event(HostServiceId(SVC_NETWORK), net_ev + 1, NV_DIRECT_EVENT_FLAG_RETAINED, &valid_snapshot).is_none());
    let mut trailing = valid_snapshot.clone();
    trailing.push(0);
    let bad_payloads: [&[u8]; 4] = [&valid_snapshot[..4], &trailing, &[2, 1, 0, 0, 0], &[1, 6, 0, 0, 0]];
    for bad_payload in bad_payloads {
        assert!(proxy.filter_event(HostServiceId(SVC_NETWORK), net_ev, NV_DIRECT_EVENT_FLAG_RETAINED, bad_payload).is_none());
    }

    // Lottie & SVG: only their 4 stateless compile/inspect/validate methods pass; all else denied.
    for method in [
        nativeview_lottie::spec::NV_MOD_LOTTIE_METHOD_PARSE_JSON, nativeview_lottie::spec::NV_MOD_LOTTIE_METHOD_PARSE_JSON_BYTES,
        nativeview_lottie::spec::NV_MOD_LOTTIE_METHOD_INSPECT_ASSET, nativeview_lottie::spec::NV_MOD_LOTTIE_METHOD_VALIDATE_ASSET,
    ] {
        assert_eq!(proxy.admit(InterfaceId(SVC_LOTTIE), method, &[]), Ok(()));
        assert!(matches!(proxy.evaluate_call(SVC_LOTTIE, method, &[]), ProxyAction::Forward { .. }));
    }
    for bad in [0, 99] {
        assert_eq!(proxy.admit(InterfaceId(SVC_LOTTIE), bad, &[]), Err(NvModStatus::PermissionDenied));
        assert!(matches!(proxy.evaluate_call(SVC_LOTTIE, bad, &[]), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    }
    assert!(proxy.filter_event(HostServiceId(SVC_LOTTIE), 1, 0, &[]).is_none());

    for method in [
        nativeview_svg::spec::NV_MOD_SVG_METHOD_PARSE_MARKUP,
        nativeview_svg::spec::NV_MOD_SVG_METHOD_PARSE_MARKUP_BYTES,
        nativeview_svg::spec::NV_MOD_SVG_METHOD_INSPECT_PICTURE,
        nativeview_svg::spec::NV_MOD_SVG_METHOD_VALIDATE_PICTURE,
    ] {
        assert_eq!(proxy.admit(InterfaceId(SVC_SVG), method, &[]), Ok(()));
        assert!(matches!(proxy.evaluate_call(SVC_SVG, method, &[]), ProxyAction::Forward { .. }));
    }
    for bad in [0, 99] {
        assert_eq!(proxy.admit(InterfaceId(SVC_SVG), bad, &[]), Err(NvModStatus::PermissionDenied));
        assert!(matches!(proxy.evaluate_call(SVC_SVG, bad, &[]), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    }
    assert!(proxy.filter_event(HostServiceId(SVC_SVG), 1, 0, &[]).is_none());
}
