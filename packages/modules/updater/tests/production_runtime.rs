//! End-to-end production runtime integration tests covering:
//! - P0-1 & P1-2: Embedded `nv_updater_config.json`, `build_production_engine*`, real `HostAbiInfo`
//!   (`NV_ABI_VERSION`, `NV_GUEST_ABI_VERSION`, `core_tables_schema_hash() != 0`), persisted
//!   random UUID v4 `install_id`, `InvalidConfig` on empty endpoints/pubkeys, loopback HTTP
//!   `HttpFeedFetcher`, `DefaultPayloadStager` (OTA `NVAM0001` + native `.nvdelta` + corrupt
//!   delta fallback + cancel), `OtaSlotApplier`, and `DesktopSwapApplier`.
//! - P1-1: Independent native vs OTA release identity & sequence floor.
//! - P1-7: Real non-blocking off-thread `UpdaterHybrid` execution, duplicate download rejection,
//!   and deadlock-free `mark_healthy_sync` / `apply_sync`.
//! - P1-19: `HttpFeedFetcher` scheme + redirect downgrade rejection.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, mpsc};
use std::thread;
use std::time::Duration;

use nativeview_abi::{NV_ABI_VERSION, NV_GUEST_ABI_VERSION};
use nativeview_assets::{ASSET_FLAG_BUNDLED, AssetManifest, AssetManifestEntry};
use nativeview_codec::base64;
use nativeview_codec::json::push_string;
use nativeview_hash::sha256_bytes;
use nativeview_tables::tables::core_tables_schema_hash;
use nativeview_updater::crypto::{
    NATIVE_MANIFEST_DOMAIN, OTA_MANIFEST_DOMAIN, TrustedPublicKey, sha256_hex_bytes,
    sign_ed25519_domain_from_seed,
};
use nativeview_updater::native::delta::create_delta;
use nativeview_updater::native::stager::DefaultPayloadStager;
use nativeview_updater::ota::slots::OtaSlotManager;
use nativeview_updater::providers::{NvManifestMode, NvManifestProvider};
use nativeview_updater::{
    ActiveSlotInfo, ApplyMode, ApplyOutcome, CheckContext, DirectUpdaterEngine, FeedFetcher,
    HttpFeedFetcher, InstallOrigin, NativeReleaseIdentity, PayloadFormat, PayloadStager,
    ProviderCapabilities, StageProgressFn, StagedPayload, UpdateApplier, UpdateCheckOptions,
    UpdateInfo, UpdateKind, UpdatePhase, UpdateProvider, UpdaterError, UpdaterHybrid,
    UpdaterRouter, UpdaterRuntimeConfig, build_production_engine_from_config,
    build_production_engine_or_failed, default_target_platform,
};

type RouteResponse = (u16, Vec<(String, String)>, Vec<u8>);
type RouteMap = HashMap<String, RouteResponse>;

struct LoopbackHttpServer {
    base_url: String,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl LoopbackHttpServer {
    fn start(routes: RouteMap) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener.set_nonblocking(true).expect("set nonblocking");
        let addr = listener.local_addr().expect("local addr");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            while !stop_bg.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut req_buf = [0u8; 4096];
                        let n = stream.read(&mut req_buf).unwrap_or(0);
                        let req_str = String::from_utf8_lossy(&req_buf[..n]);
                        let path = req_str
                            .lines()
                            .next()
                            .and_then(|line| line.split_whitespace().nth(1))
                            .unwrap_or("/");
                        if let Some((status, hdrs, body)) = routes.get(path) {
                            let reason = match *status {
                                200 => "OK",
                                302 => "Found",
                                404 => "Not Found",
                                _ => "Error",
                            };
                            let mut resp = format!(
                                "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n",
                                body.len()
                            );
                            for (k, v) in hdrs {
                                resp.push_str(&format!("{k}: {v}\r\n"));
                            }
                            resp.push_str("\r\n");
                            let _ = stream.write_all(resp.as_bytes());
                            let _ = stream.write_all(body);
                        } else {
                            let _ = stream.write_all(
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                        }
                        let _ = stream.flush();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            base_url: format!("http://127.0.0.1:{}", addr.port()),
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for LoopbackHttpServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn sign_env(seed: &[u8; 32], key_id: &str, domain: &[u8], payload: &str) -> (Vec<u8>, [u8; 32]) {
    let (sig_b64, pub_bytes) =
        sign_ed25519_domain_from_seed(seed, domain, payload.as_bytes()).expect("sign envelope");
    let mut env = String::from("{\"key_id\":");
    push_string(&mut env, key_id);
    env.push_str(",\"signature\":");
    push_string(&mut env, &sig_b64);
    env.push_str(",\"payload\":");
    push_string(&mut env, payload);
    env.push('}');
    (env.into_bytes(), pub_bytes)
}

#[test]
fn production_engine_from_embedded_config_loopback_ota_and_install_id_persistence() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("app_data");
    let seed = [33u8; 32];

    let wasm = vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x42];
    let wasm_sha = sha256_hex_bytes(&wasm);
    let asset_bytes = b"{\"theme\":\"dark\"}";
    let asset_entry = AssetManifestEntry::new(
        "ui/theme.json",
        sha256_bytes(asset_bytes),
        asset_bytes.len() as u64,
        ASSET_FLAG_BUNDLED,
    )
    .unwrap();

    // Start a real loopback HTTP server serving artifacts, then sign ota-manifest pointing to it.
    let mut routes: RouteMap = HashMap::new();
    let manifest_no_base = AssetManifest::new("", vec![asset_entry]).unwrap().encode().unwrap();
    let manifest_sha = sha256_hex_bytes(&manifest_no_base);

    routes.insert("/app.wasm".into(), (200, vec![], wasm.clone()));
    routes.insert("/assets.nvmanifest".into(), (200, vec![], manifest_no_base.clone()));
    let asset_sha = sha256_hex_bytes(asset_bytes);
    routes.insert(
        format!("/assets/{asset_sha}/ui/theme.json"),
        (200, vec![], asset_bytes.to_vec()),
    );
    routes.insert(
        "/redirect-to-insecure".into(),
        (302, vec![("Location".into(), "http://example.com/evil.bin".into())], vec![]),
    );
    let artifact_srv = LoopbackHttpServer::start(routes);

    let ota_payload = format!(
        r#"{{"version":"1.2.0","sequence":5,"expires_at":2500000000,"channel":"stable","nv_abi_version":{},"guest_abi_version":{},"table_schema_hash":"0x{:016x}","min_native_version":"1.0.0","required_modules":["updater"],"wasm_url":"{}/app.wasm","wasm_sha256":"{wasm_sha}","wasm_size_bytes":{},"assets_url":"{}/assets.nvmanifest","assets_sha256":"{manifest_sha}","assets_size_bytes":{}}}"#,
        NV_ABI_VERSION,
        NV_GUEST_ABI_VERSION,
        core_tables_schema_hash(),
        artifact_srv.base_url,
        wasm.len(),
        artifact_srv.base_url,
        asset_bytes.len(),
    );
    let (ota_env, pub_bytes) = sign_env(&seed, "prod-1", OTA_MANIFEST_DOMAIN, &ota_payload);
    let mut feed_routes = HashMap::new();
    feed_routes.insert("/ota.json".into(), (200, vec![], ota_env));
    let feed_srv = LoopbackHttpServer::start(feed_routes);

    let mut pub_b64 = String::new();
    base64::encode_into(&pub_bytes, &mut pub_b64);

    // Write embedded nv_updater_config.json to disk and parse it.
    let cfg_path = tmp.path().join("nv_updater_config.json");
    let cfg_json = format!(
        r#"{{
            "enabled": true,
            "app_id": "com.acme.studio",
            "native_version": "1.0.0",
            "native_sequence": 1,
            "channel": "stable",
            "ota_endpoints": ["{}/ota.json"],
            "pubkeys": {{"prod-1": "{pub_b64}"}},
            "data_dir": "{}",
            "delta": true,
            "sparkle": {{"enabled": false}},
            "auto_check": true,
            "installed_modules": ["updater", "http", "assets"]
        }}"#,
        feed_srv.base_url,
        data_dir.to_string_lossy().replace('\\', "\\\\")
    );
    fs::write(&cfg_path, cfg_json).unwrap();

    let parsed = UpdaterRuntimeConfig::from_file(&cfg_path).unwrap();
    let engine = build_production_engine_from_config(parsed.clone()).unwrap();

    // Verify real HostAbiInfo (NEVER table_schema_hash == 0!).
    let abi = engine.router().abi_info();
    assert_eq!(abi.nv_abi_version, NV_ABI_VERSION);
    assert_eq!(abi.guest_abi_version, NV_GUEST_ABI_VERSION);
    assert_eq!(abi.table_schema_hash, core_tables_schema_hash());
    assert_ne!(abi.table_schema_hash, 0);

    // Verify persisted random UUID install_id (NEVER "default-install"!).
    let install_id_1 = engine.router().install_id().to_owned();
    assert_ne!(install_id_1, "default-install");
    assert_eq!(install_id_1.len(), 36);
    assert!(data_dir.join("install_id").is_file());
    let engine_reloaded = build_production_engine_from_config(parsed).unwrap();
    assert_eq!(engine_reloaded.router().install_id(), install_id_1);

    let opts = UpdateCheckOptions {
        channel: Some("stable".into()),
        force: true,
        include_ota: true,
        include_native: true,
        allow_prerelease: false,
    };
    let info = engine.check_sync(&opts).unwrap().expect("OTA candidate");
    assert_eq!((info.kind, info.version.as_str()), (UpdateKind::Ota, "1.2.0"));

    let staged_dir = engine.download_sync(&info.update_id).unwrap();
    for rel in ["app.wasm", "assets.nvmanifest", "assets/ui/theme.json"] {
        assert!(Path::new(&staged_dir).join(rel).is_file());
    }
    let applied = engine.apply_sync(&info.update_id, ApplyMode::OnNextRestart).unwrap();
    assert_eq!(applied.phase, UpdatePhase::RestartRequired);

    let fetcher = HttpFeedFetcher::new();
    let redir_url = format!("{}/redirect-to-insecure", artifact_srv.base_url);
    assert!(fetcher.fetch_bytes(&redir_url, 4096).is_err());
    assert!(fetcher.fetch_bytes("http://example.com/feed.json", 4096).is_err());
    assert!(fetcher.fetch_bytes("file:///etc/passwd", 4096).is_err());
}

#[test]
fn production_config_fails_loudly_on_empty_endpoints_or_pubkeys() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg_no_endpoints = UpdaterRuntimeConfig {
        app_id: "com.acme.test".into(),
        data_dir: Some(tmp.path().join("d1")),
        pubkeys: vec![TrustedPublicKey { key_id: "k1".into(), public_key: [1u8; 32].into() }],
        ..UpdaterRuntimeConfig::default()
    };
    assert!(matches!(
        build_production_engine_from_config(cfg_no_endpoints.clone()),
        Err(UpdaterError::InvalidConfig(_))
    ));
    cfg_no_endpoints.data_dir = Some(tmp.path().join("d2"));
    cfg_no_endpoints.pubkeys.clear();
    cfg_no_endpoints.endpoints = vec!["https://updates.example.com/latest.json".into()];
    assert!(matches!(
        build_production_engine_from_config(cfg_no_endpoints),
        Err(UpdaterError::InvalidConfig(_))
    ));

    let failed_engine = build_production_engine_or_failed();
    assert_eq!(failed_engine.current_phase(), UpdatePhase::Failed);
    let opts = UpdateCheckOptions { channel: None, force: true, include_ota: true, include_native: true, allow_prerelease: false };
    assert!(matches!(failed_engine.check_sync(&opts), Err(UpdaterError::InvalidConfig(_))));
}

#[test]
fn default_payload_stager_delta_reconstruction_corrupt_fallback_and_cancel_over_loopback() {
    let tmp = tempfile::tempdir().unwrap();
    let mut base_bytes = vec![0x42u8; 16 * 1024];
    base_bytes[0..4].copy_from_slice(b"\x7fELF");
    let mut target_bytes = base_bytes.clone();
    target_bytes[100..200].fill(0x99);
    let target_sha = sha256_hex_bytes(&target_bytes);

    let good_delta = create_delta(&base_bytes, &target_bytes, 3).unwrap();
    let good_delta_sha = sha256_hex_bytes(&good_delta);
    let mut bad_delta = good_delta.clone();
    let last = bad_delta.len() - 1;
    bad_delta[last] ^= 0xFF;

    let mut routes = HashMap::new();
    routes.insert("/full.bin".into(), (200, vec![], target_bytes.clone()));
    routes.insert("/good.nvdelta".into(), (200, vec![], good_delta));
    routes.insert("/bad.nvdelta".into(), (200, vec![], bad_delta));
    let srv = LoopbackHttpServer::start(routes);

    let base_path = tmp.path().join("installed.bin");
    fs::write(&base_path, &base_bytes).unwrap();

    let stager = DefaultPayloadStager::new(Arc::new(HttpFeedFetcher::new()), vec![])
        .with_current_artifact_path(Some(base_path));

    let info_good = UpdateInfo {
        update_id: "nat-2.0.0".into(),
        kind: UpdateKind::NativeDelta,
        version: "2.0.0".into(),
        sequence: 2,
        release_notes: None,
        published_at_unix_s: None,
        download_size_bytes: target_bytes.len() as u64,
        delta_size_bytes: None,
        mandatory: false,
        sha256_hex: target_sha.clone(),
        download_url: format!("{}/full.bin", srv.base_url),
        delta_url: Some(format!("{}/good.nvdelta", srv.base_url)),
        delta_sha256_hex: Some(good_delta_sha),
        signature: None,
        delta_signature: None,
        assets_url: None,
        assets_sha256_hex: None,
        provider_id: "nv".into(),
        format: PayloadFormat::RawBinary,
    };

    let cancel = AtomicBool::new(false);
    let progress_calls = AtomicUsize::new(0);
    let staged_delta = stager
        .stage(&info_good, &tmp.path().join("s1"), &cancel, &|_, _, _| {
            progress_calls.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();
    assert!(staged_delta.used_delta);
    assert_eq!(fs::read(&staged_delta.staged_path).unwrap(), target_bytes);
    assert!(progress_calls.load(Ordering::Relaxed) >= 1);

    // Corrupt delta falls back cleanly to full download!
    let mut info_bad_delta = info_good.clone();
    info_bad_delta.delta_url = Some(format!("{}/bad.nvdelta", srv.base_url));
    info_bad_delta.delta_sha256_hex = None;
    let staged_fallback = stager
        .stage(&info_bad_delta, &tmp.path().join("s2"), &cancel, &|_, _, _| {})
        .unwrap();
    assert!(!staged_fallback.used_delta);
    assert_eq!(fs::read(&staged_fallback.staged_path).unwrap(), target_bytes);

    // Pre-cancelled download returns Cancelled immediately without falling back!
    cancel.store(true, Ordering::Release);
    assert!(matches!(
        stager.stage(&info_good, &tmp.path().join("s3"), &cancel, &|_, _, _| {}),
        Err(UpdaterError::Cancelled)
    ));
}

#[test]
fn independent_native_vs_ota_release_identity_and_delta_selection() {
    let tmp = tempfile::tempdir().unwrap();
    let seed = [55u8; 32];
    let target_plat = default_target_platform();

    // App has native 1.0.0 (seq 1) running promoted OTA 2.0.0 (seq 100).
    let mut mgr = OtaSlotManager::open_scoped(
        tmp.path().join("state"),
        "com.acme.dual",
        "stable",
        "1.0.0",
        1,
        None,
        "fp-dual",
    )
    .unwrap();
    let ota_wasm = vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x99];
    let ota_sha = sha256_hex_bytes(&ota_wasm);
    mgr.stage_and_activate("ota-2.0.0-100", "2.0.0", 100, &ota_wasm, &ota_sha, &[])
        .unwrap();
    let boot = mgr.resolve_boot_slot().unwrap();
    mgr.mark_healthy_with_token(&boot.boot_token).unwrap();

    // Native feed advertises native 1.1.0 (seq 2) with a delta FROM native "1.0.0" (NOT OTA "2.0.0")!
    let full_sha = sha256_hex_bytes(b"native-1.1.0");
    let delta_sha = sha256_hex_bytes(b"delta-1.0.0-to-1.1.0");
    let native_payload = format!(
        r#"{{"version":"1.1.0","sequence":2,"expires_at":2500000000,"channel":"stable","platforms":{{"{target_plat}":{{"url":"https://cdn.example.invalid/app-1.1.0.bin","sha256":"{full_sha}","size_bytes":4096,"deltas":{{"1.0.0":{{"url":"https://cdn.example.invalid/1.0.0-1.1.0.nvdelta","sha256":"{delta_sha}","size_bytes":256}}}}}}}}}}"#
    );
    let (native_env, pub_bytes) = sign_env(&seed, "k1", NATIVE_MANIFEST_DOMAIN, &native_payload);

    struct MemFetcher(Vec<u8>);
    impl FeedFetcher for MemFetcher {
        fn fetch_bytes(&self, _: &str, _: usize) -> Result<Vec<u8>, UpdaterError> {
            Ok(self.0.clone())
        }
    }

    let router = Arc::new(
        UpdaterRouter::builder()
            .with_target_platform(target_plat)
            .with_provider(Arc::new(NvManifestProvider::new(
                "nv-native",
                NvManifestMode::Native,
                "https://updates.example.invalid/latest.json",
                vec![TrustedPublicKey {
                    key_id: "k1".into(),
                    public_key: pub_bytes.into(),
                }],
                Arc::new(MemFetcher(native_env)),
            )))
            .build(),
    );

    let engine = DirectUpdaterEngine::new(router, tmp.path().join("stage"), "1.0.0")
        .with_ota_slot_manager(mgr);
    assert_eq!(engine.current_state_snapshot().active_slot.version, "2.0.0");
    assert_eq!(engine.current_state_snapshot().active_slot.sequence, 100);
    assert_eq!(
        engine.native_identity(),
        NativeReleaseIdentity {
            app_id: "com.acme.dual".into(),
            channel: "stable".into(),
            ota_channel: Some("stable".into()),
            native_version: "1.0.0".into(),
            native_sequence: 1,
            native_artifact_sha256: None,
        }
    );

    let opts = UpdateCheckOptions {
        channel: Some("stable".into()),
        force: true,
        include_ota: true,
        include_native: true,
        allow_prerelease: false,
    };
    let candidate = engine
        .check_sync(&opts)
        .expect("native 1.1.0 (seq 2) must NOT be rejected as downgrade behind OTA 2.0.0 (seq 100)")
        .expect("native candidate discovered");
    assert_eq!(candidate.version, "1.1.0");
    assert_eq!(candidate.sequence, 2);
    assert_eq!(candidate.kind, UpdateKind::NativeDelta);
    assert_eq!(
        candidate.delta_url.as_deref(),
        Some("https://cdn.example.invalid/1.0.0-1.1.0.nvdelta")
    );
}

#[test]
fn async_hybrid_is_non_blocking_rejects_duplicate_downloads_and_mark_healthy_never_deadlocks() {
    let tmp = tempfile::tempdir().unwrap();
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let caller_thread_id = thread::current().id();
    let worker_thread_differs = Arc::new(AtomicBool::new(false));

    struct BlockingProvider {
        entered: Arc<Barrier>,
        release: Arc<Barrier>,
        caller_id: thread::ThreadId,
        differs: Arc<AtomicBool>,
    }
    impl UpdateProvider for BlockingProvider {
        fn id(&self) -> &str {
            "blocking-provider"
        }
        fn supported_kinds(&self) -> &[UpdateKind] {
            &[UpdateKind::NativeFull]
        }
        fn capabilities(&self) -> ProviderCapabilities {
            ProviderCapabilities::default()
        }
        fn check(&self, _: &CheckContext) -> Result<Option<UpdateInfo>, UpdaterError> {
            self.differs
                .store(thread::current().id() != self.caller_id, Ordering::Release);
            self.entered.wait();
            self.release.wait();
            Ok(Some(UpdateInfo {
                update_id: "async-1".into(),
                kind: UpdateKind::NativeFull,
                version: "2.0.0".into(),
                sequence: 2,
                release_notes: None,
                published_at_unix_s: None,
                download_size_bytes: 10,
                delta_size_bytes: None,
                mandatory: false,
                sha256_hex: sha256_hex_bytes(b"0123456789"),
                download_url: "https://cdn.example.invalid/a.bin".into(),
                delta_url: None,
                delta_sha256_hex: None,
                signature: None,
                delta_signature: None,
                assets_url: None,
                assets_sha256_hex: None,
                provider_id: "blocking-provider".into(),
                format: PayloadFormat::RawBinary,
            }))
        }
    }

    let dl_entered = Arc::new(Barrier::new(2));
    let dl_release = Arc::new(Barrier::new(2));
    struct SlowStager {
        entered: Arc<Barrier>,
        release: Arc<Barrier>,
    }
    impl PayloadStager for SlowStager {
        fn id(&self) -> &str {
            "slow-stager"
        }
        fn stage(
            &self,
            info: &UpdateInfo,
            staging_dir: &Path,
            cancel: &AtomicBool,
            _: &StageProgressFn<'_>,
        ) -> Result<StagedPayload, UpdaterError> {
            self.entered.wait();
            self.release.wait();
            if cancel.load(Ordering::Acquire) {
                return Err(UpdaterError::Cancelled);
            }
            fs::create_dir_all(staging_dir)?;
            let p = staging_dir.join("out.bin");
            fs::write(&p, b"0123456789")?;
            Ok(StagedPayload {
                update_id: info.update_id.clone(),
                kind: info.kind,
                format: info.format,
                version: info.version.clone(),
                sequence: info.sequence,
                staged_path: p,
                sha256_hex: info.sha256_hex.clone(),
                used_delta: false,
                metadata_json: None,
            })
        }
    }

    let reentrant_engine_slot: Arc<std::sync::Mutex<Option<DirectUpdaterEngine>>> =
        Arc::new(std::sync::Mutex::new(None));
    struct ReentrantApplier {
        engine_slot: Arc<std::sync::Mutex<Option<DirectUpdaterEngine>>>,
    }
    impl UpdateApplier for ReentrantApplier {
        fn id(&self) -> &str {
            "reentrant-applier"
        }
        fn can_apply(&self, kind: UpdateKind, _: InstallOrigin) -> bool {
            kind == UpdateKind::NativeFull
        }
        fn preflight_verify(&self, _: &StagedPayload) -> Result<(), UpdaterError> {
            Ok(())
        }
        fn apply(&self, _: &StagedPayload, _: ApplyMode) -> Result<ApplyOutcome, UpdaterError> {
            // Re-entering current_state_snapshot inside apply MUST NOT deadlock!
            if let Some(ref eng) = *self.engine_slot.lock().unwrap() {
                let _ = eng.current_state_snapshot();
            }
            Ok(ApplyOutcome {
                phase: UpdatePhase::RestartRequired,
                active_slot: None,
                message: None,
            })
        }
        fn confirm_healthy(&self) -> Result<ActiveSlotInfo, UpdaterError> {
            // Re-entering current_state_snapshot inside confirm_healthy MUST NOT deadlock!
            if let Some(ref eng) = *self.engine_slot.lock().unwrap() {
                let snap = eng.current_state_snapshot();
                return Ok(snap.active_slot);
            }
            Err(UpdaterError::Unsupported("missing engine".into()))
        }
        fn reconcile_on_boot(&self) -> Result<Option<ActiveSlotInfo>, UpdaterError> {
            Ok(None)
        }
    }

    let router = Arc::new(
        UpdaterRouter::builder()
            .with_provider(Arc::new(BlockingProvider {
                entered: Arc::clone(&entered),
                release: Arc::clone(&release),
                caller_id: caller_thread_id,
                differs: Arc::clone(&worker_thread_differs),
            }))
            .with_stager(Arc::new(SlowStager {
                entered: Arc::clone(&dl_entered),
                release: Arc::clone(&dl_release),
            }))
            .with_applier(Arc::new(ReentrantApplier {
                engine_slot: Arc::clone(&reentrant_engine_slot),
            }))
            .build(),
    );
    let mut engine = DirectUpdaterEngine::new(router, tmp.path().join("stage"), "1.0.0");
    *reentrant_engine_slot.lock().unwrap() = Some(engine.clone());

    // 1. Async check returns immediately on calling thread while work runs on worker thread!
    let (tx, rx) = mpsc::channel();
    engine.check(
        1,
        UpdateCheckOptions {
            channel: None,
            force: true,
            include_ota: true,
            include_native: true,
            allow_prerelease: false,
        },
        move |res| {
            let _ = tx.send(res);
        },
    );
    // If check blocked the calling thread, we would never reach entered.wait()!
    entered.wait();
    release.wait();
    let info = rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap().unwrap();
    assert!(worker_thread_differs.load(Ordering::Acquire));
    assert_eq!(info.update_id, "async-1");

    // 2. Duplicate in-flight download for the same update_id is rejected cleanly!
    let (dl_tx, dl_rx) = mpsc::channel();
    engine.download(2, "async-1", move |res| {
        let _ = dl_tx.send(res);
    });
    dl_entered.wait();
    assert!(matches!(
        engine.download_sync("async-1"),
        Err(UpdaterError::StateError(_))
    ));
    dl_release.wait();
    let staged_path = dl_rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
    assert!(PathBuf::from(staged_path).is_file());

    // 3. Re-entrant apply & mark_healthy MUST NOT deadlock!
    let (app_tx, app_rx) = mpsc::channel();
    engine.apply(3, "async-1", ApplyMode::OnNextRestart, move |res| {
        let _ = app_tx.send(res);
    });
    let applied = app_rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
    assert_eq!(applied.phase, UpdatePhase::RestartRequired);

    let healthy = engine.mark_healthy_sync().unwrap();
    assert_eq!(healthy.native_version, "1.0.0");
}
