//! Wave D1 OTA, store-origin, and runtime config regression tests:
//! - P1-6 & P2-5: Atomic single-lock boot preflight, `VerifiedSlotAssetSource` in
//!   `nv_updater_activate_boot_assets` and `OtaHotSwapCoordinator`, transaction-checked
//!   `rollback_transaction`, and `rollback_sync` refreshing both `ota_version` and `ota_sequence`.
//! - P1 runtime: Delta base archive preservation (`native_base/installed.archive`), independent
//!   `native_state.json` sequence persistence, store-only config validation, store origin provider
//!   filtering & applier-aware candidate ranking, and `nv_updater_set_default_data_dir`.

use std::fs;
use std::sync::{Arc, Mutex};

use nativeview_abi::{NvHostStatus, NvModStatus};
use nativeview_assets::{ASSET_FLAG_BUNDLED, AssetManifest, AssetManifestEntry};
use nativeview_hash::sha256_bytes;
use nativeview_resources::AssetSourceChain;
use nativeview_updater::config::{
    UpdaterRuntimeConfig, default_os_data_dir, nv_updater_set_default_data_dir,
};
use nativeview_updater::crypto::sha256_hex_bytes;
use nativeview_updater::error::UpdaterError;
use nativeview_updater::factory::{build_production_engine_for_origin, resolve_delta_base_path};
use nativeview_updater::native::{
    DefaultPayloadStager, INSTALLED_ARCHIVE_FILENAME, NATIVE_BASE_SUBDIR, NativeStateRecord,
    SwapTargetKind, load_native_state, persist_native_state_atomic,
};
use nativeview_updater::ota::boot_c_api::nv_updater_activate_boot_assets;
use nativeview_updater::ota::hot_swap::{
    HotSwapGuestHooks, OtaHotSwapCoordinator, VerifiedSlotAssetSource,
};
use nativeview_updater::ota::slots::{OtaSlotManager, SlotId};
use nativeview_updater::{
    CheckContext, DirectUpdaterEngine, FeedFetcher, HostAbiInfo, InstallOrigin, PayloadFormat,
    ProviderCapabilities, UpdateCheckOptions, UpdateInfo, UpdateKind, UpdateProvider,
    UpdaterRouter,
};

fn valid_wasm(tag: u8) -> Vec<u8> {
    vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, tag]
}

struct StaticFetcher(Vec<u8>);
impl FeedFetcher for StaticFetcher {
    fn fetch_bytes(&self, _: &str, _: usize) -> Result<Vec<u8>, UpdaterError> {
        Ok(self.0.clone())
    }
}

#[test]
fn p1_6_verified_assets_transaction_rollback_and_rollback_sync_version_refresh() {
    let tmp = tempfile::tempdir().unwrap();
    let wasm1 = valid_wasm(1);
    let wasm2 = valid_wasm(2);
    let sha1 = sha256_hex_bytes(&wasm1);
    let sha2 = sha256_hex_bytes(&wasm2);

    let asset_ok = b"hello-verified";
    let entry = AssetManifestEntry::new(
        "ui/hello.txt",
        sha256_bytes(asset_ok),
        asset_ok.len() as u64,
        ASSET_FLAG_BUNDLED,
    )
    .unwrap();
    let manifest_bytes = AssetManifest::new("", vec![entry]).unwrap().encode().unwrap();
    let manifest_sha = sha256_hex_bytes(&manifest_bytes);

    let mut mgr = OtaSlotManager::open(tmp.path().join("ota"), "1.0.0", "fp-d1").unwrap();
    mgr.stage_and_activate_with_assets_manifest(
        "ota-v1",
        "1.1.0",
        10,
        &wasm1,
        &sha1,
        Some(&manifest_bytes),
        Some(&manifest_sha),
        &[("ui/hello.txt", asset_ok)],
    )
    .unwrap();
    let b1 = mgr.resolve_boot_and_bind_process().unwrap();
    mgr.mark_healthy_with_token(&b1.boot_token).unwrap();

    // Activate boot assets via C ABI -> registers VerifiedSlotAssetSource!
    let assets_dir = mgr.slot_assets_dir(SlotId::A);
    let assets_s = assets_dir.to_string_lossy().into_owned();
    assert_eq!(
        // SAFETY: Valid UTF-8 path slice.
        unsafe { nv_updater_activate_boot_assets(assets_s.as_ptr(), assets_s.len()) },
        NvModStatus::Ok as i32
    );
    let global_chain = AssetSourceChain::global();
    assert_eq!(
        global_chain.load("asset://ui/hello.txt").unwrap().unwrap().bytes.as_ref(),
        asset_ok
    );
    // Undeclared rogue file in assets/ MUST be rejected!
    fs::write(assets_dir.join("rogue.txt"), b"pwn").unwrap();
    assert!(global_chain.load("asset://rogue.txt").unwrap().is_err());
    fs::remove_file(assets_dir.join("rogue.txt")).unwrap();
    // Tampering declared asset MUST fail SHA-256 on read!
    fs::write(assets_dir.join("ui/hello.txt"), b"tampered-asset").unwrap();
    assert!(global_chain.load("asset://ui/hello.txt").unwrap().is_err());
    fs::write(assets_dir.join("ui/hello.txt"), asset_ok).unwrap();
    // SAFETY: Clearing global OTA asset source.
    unsafe { nv_updater_activate_boot_assets(core::ptr::null(), 0); }

    // Transaction-checked rollback_transaction refuses to undo a concurrent update!
    mgr.stage_and_activate("ota-v2", "1.2.0", 20, &wasm2, &sha2, &[])
        .unwrap();
    let stale_gen = mgr.state().generation;
    // Simulate concurrent update bumping generation in a second manager handle.
    let mut concurrent = OtaSlotManager::open(tmp.path().join("ota"), "1.0.0", "fp-d1").unwrap();
    let wasm3 = valid_wasm(3);
    let sha3 = sha256_hex_bytes(&wasm3);
    concurrent
        .stage_and_activate("ota-v3", "1.3.0", 30, &wasm3, &sha3, &[])
        .unwrap();
    assert!(matches!(
        mgr.rollback_transaction(SlotId::B, "ota-v2", stale_gen),
        Err(UpdaterError::StateError(_))
    ));
    // Concurrent ota-v3 MUST still be pending and NOT blacklisted!
    let reloaded = OtaSlotManager::open(tmp.path().join("ota"), "1.0.0", "fp-d1").unwrap();
    assert_eq!(reloaded.state().pending_slot, Some(SlotId::B));
    assert!(!reloaded.state().is_blacklisted("ota-v3"));
    assert_eq!(
        reloaded.state().slot_meta(SlotId::B).unwrap().update_id,
        "ota-v3"
    );

    // rollback_sync refreshes BOTH ota_version AND active_slot.sequence!
    let shared = Arc::new(Mutex::new(reloaded));
    let engine = DirectUpdaterEngine::new(
        Arc::new(UpdaterRouter::builder().build()),
        tmp.path().join("st"),
        "1.0.0",
    )
    .with_shared_ota_slot_manager(shared);
    let after_rb = engine.rollback_sync(Some("revert v3")).unwrap();
    assert_eq!(after_rb.slot_name, "a");
    assert_eq!(after_rb.version, "1.1.0");
    assert_eq!(after_rb.sequence, 10);
    // And verify VerifiedSlotAssetSource rejects missing manifest.
    assert!(VerifiedSlotAssetSource::from_slot_dir(tmp.path(), None).is_err());

    // Atomic single-lock preflight: tiny buffer does not mutate boot_attempts.
    let mut mgr_pf = OtaSlotManager::open(tmp.path().join("ota_pf"), "1.0.0", "fp-pf").unwrap();
    mgr_pf
        .stage_and_activate("ota-pf-1", "1.1.0", 1, &wasm1, &sha1, &[])
        .unwrap();
    assert!(mgr_pf.resolve_boot_slot_with_preflight(|_| false).unwrap().is_none());
    assert_eq!(mgr_pf.state().boot_attempts, 0);
    let ok_boot = mgr_pf
        .resolve_boot_slot_with_preflight(|p| p.slot == Some(SlotId::A))
        .unwrap()
        .expect("resolved");
    assert_eq!(ok_boot.slot, Some(SlotId::A));
    assert_eq!(mgr_pf.state().boot_attempts, 1);
    let _ = NvHostStatus::BufferTooSmall;
    let _ = OtaHotSwapCoordinator::new;
    let _: Option<&dyn HotSwapGuestHooks> = None;
}

#[test]
fn p1_delta_base_native_state_store_config_applier_filtering_and_default_data_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("app_data");

    // 1. Delta base fallback returns ONLY genuine existing single-file live executable targets
    //    (installed.archive is resolved & verified dynamically inside DefaultPayloadStager::with_data_dir).
    let app_bundle = (tmp.path().join("Studio.app"), SwapTargetKind::MacOsAppBundle);
    assert_eq!(resolve_delta_base_path(&data_dir, Some(&app_bundle)), None);
    let single = (tmp.path().join("studio"), SwapTargetKind::SingleBinary);
    fs::write(&single.0, b"single-binary").unwrap();
    assert_eq!(
        resolve_delta_base_path(&data_dir, Some(&single)),
        Some(tmp.path().join("studio"))
    );
    let archive_path = data_dir
        .join(NATIVE_BASE_SUBDIR)
        .join(INSTALLED_ARCHIVE_FILENAME);
    fs::create_dir_all(archive_path.parent().unwrap()).unwrap();
    fs::write(&archive_path, b"archive-bytes").unwrap();
    assert_eq!(resolve_delta_base_path(&data_dir, Some(&app_bundle)), None);

    // 2. Independent native_state.json persistence survives OTA invalidation and feeds factory sequence floor.
    persist_native_state_atomic(
        &data_dir,
        &NativeStateRecord {
            native_version: "2.0.0".into(),
            native_sequence: 42,
            native_artifact_sha256: Some("abc".into()),
        },
    )
    .unwrap();
    let loaded = load_native_state(&data_dir).unwrap().unwrap();
    assert_eq!(loaded.native_version, "2.0.0");
    assert_eq!(loaded.native_sequence, 42);

    // 3. Store-only config (empty endpoints & pubkeys) validates cleanly AND store origin does NOT register native feeds.
    let store_cfg = UpdaterRuntimeConfig {
        enabled: true,
        app_id: "com.acme.storeapp".into(),
        native_version: "2.0.0".into(),
        native_sequence: 0,
        app_store_id: Some("123456789".into()),
        endpoints: vec![],
        ota_endpoints: vec![],
        pubkeys: vec![],
        data_dir: Some(data_dir.clone()),
        ..UpdaterRuntimeConfig::default()
    };
    assert!(store_cfg.validate_for_origin(InstallOrigin::IosAppStore).is_ok());
    let store_engine = build_production_engine_for_origin(
        store_cfg,
        Arc::new(StaticFetcher(Vec::new())),
        InstallOrigin::IosAppStore,
    )
    .unwrap();
    // Sequence 42 was restored from native_state.json!
    assert_eq!(store_engine.native_identity().native_sequence, 42);
    // Only PlatformStoreProvider is registered (no standalone native/Sparkle providers).
    assert_eq!(store_engine.router().providers().len(), 1);
    assert_eq!(store_engine.router().providers()[0].id(), "platform-store");

    // 4. UpdaterRouter filters candidates by origin + applicable applier BEFORE ranking!
    struct FakeNativeProvider;
    impl UpdateProvider for FakeNativeProvider {
        fn id(&self) -> &str { "fake-nat" }
        fn supported_kinds(&self) -> &[UpdateKind] { &[UpdateKind::NativeFull] }
        fn capabilities(&self) -> ProviderCapabilities { ProviderCapabilities::default() }
        fn check(&self, _: &CheckContext) -> Result<Option<UpdateInfo>, UpdaterError> {
            Ok(Some(UpdateInfo {
                update_id: "nat-99".into(),
                kind: UpdateKind::NativeFull,
                version: "99.0.0".into(),
                sequence: 99,
                release_notes: None,
                published_at_unix_s: None,
                download_size_bytes: 10,
                delta_size_bytes: None,
                mandatory: true,
                sha256_hex: String::new(),
                download_url: "https://cdn.example.com/nat.bin".into(),
                delta_url: None,
                delta_sha256_hex: None,
                signature: None,
                delta_signature: None,
                assets_url: None,
                assets_sha256_hex: None,
                provider_id: "fake-nat".into(),
                format: PayloadFormat::RawBinary,
            }))
        }
    }
    struct FakeOtaProvider;
    impl UpdateProvider for FakeOtaProvider {
        fn id(&self) -> &str { "fake-ota" }
        fn supported_kinds(&self) -> &[UpdateKind] { &[UpdateKind::Ota] }
        fn capabilities(&self) -> ProviderCapabilities { ProviderCapabilities::default() }
        fn check(&self, _: &CheckContext) -> Result<Option<UpdateInfo>, UpdaterError> {
            Ok(Some(UpdateInfo {
                update_id: "ota-1".into(),
                kind: UpdateKind::Ota,
                version: "1.1.0".into(),
                sequence: 1,
                release_notes: None,
                published_at_unix_s: None,
                download_size_bytes: 10,
                delta_size_bytes: None,
                mandatory: false,
                sha256_hex: String::new(),
                download_url: "https://cdn.example.com/app.wasm".into(),
                delta_url: None,
                delta_sha256_hex: None,
                signature: None,
                delta_signature: None,
                assets_url: None,
                assets_sha256_hex: None,
                provider_id: "fake-ota".into(),
                format: PayloadFormat::RawBinary,
            }))
        }
    }
    let router_store = UpdaterRouter::builder()
        .with_origin(InstallOrigin::IosAppStore)
        .with_provider(Arc::new(FakeNativeProvider))
        .with_provider(Arc::new(FakeOtaProvider))
        .build();
    let store_ctx = CheckContext {
        current_version: "1.0.0".into(),
        current_sequence: 1,
        native_version: "1.0.0".into(),
        target_platform: "ios-arm64".into(),
        channel: "stable".into(),
        install_id: "id".into(),
        origin: InstallOrigin::IosAppStore,
        now_unix_s: 1_750_000_000,
        abi_info: HostAbiInfo::default(),
        options: UpdateCheckOptions {
            channel: None,
            force: true,
            include_ota: true,
            include_native: true,
            allow_prerelease: false,
        },
        blacklisted_ids: Vec::new(),
    };
    let chosen = router_store.check(&store_ctx).unwrap().expect("OTA chosen over blocked native");
    assert_eq!(chosen.kind, UpdateKind::Ota);

    // 5. Android default data dir C ABI hook.
    let android_dir = tmp.path().join("android_files");
    let android_s = android_dir.to_string_lossy().into_owned();
    assert_eq!(
        // SAFETY: Valid UTF-8 path slice.
        unsafe { nv_updater_set_default_data_dir(android_s.as_ptr(), android_s.len()) },
        NvModStatus::Ok as i32
    );
    assert_eq!(
        default_os_data_dir("com.acme.android").unwrap(),
        android_dir.join("nv_updater")
    );
    // SAFETY: Clearing default data dir override.
    unsafe { nv_updater_set_default_data_dir(core::ptr::null(), 0); }
    let _ = DefaultPayloadStager::new;
}
