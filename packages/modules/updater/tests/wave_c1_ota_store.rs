//! Wave C1 OTA, boot scope, store discovery, and config hardening tests:
//! - P0-2 & P1-5 & P2-5: Single-sourced `resolve_canonical_ota_scope` +
//!   `nv_updater_boot_resolve_from_config`, preflighting ALL output buffers before mutating
//!   `boot_attempts`, mandatory process-bound `BootToken` health confirmation, and embedded
//!   config JSON C ABI (`nv_updater_set_embedded_config_json`).
//! - P1: `PlatformStoreProvider`, embedded config fields (`ota_channel`, `host_modules`,
//!   `app_store_id`, `msix_appinstaller_uri`), independent native vs OTA ordering (`ota_version`
//!   `None` before first OTA, kind-aware `spi.rs`), authenticated `assets.nvmanifest` enforcement,
//!   and hot-swap ordering & fallback fail-closed.

use std::fs;
use std::sync::{Arc, Mutex};

use nativeview_abi::{NvHostStatus, NvModStatus};
use nativeview_assets::{ASSET_FLAG_BUNDLED, AssetManifest, AssetManifestEntry};
use nativeview_codec::base64;
use nativeview_codec::json::push_string;
use nativeview_hash::sha256_bytes;
use nativeview_resources::AssetSourceChain;
use nativeview_updater::config::{
    UpdaterRuntimeConfig, nv_updater_get_app_store_id, nv_updater_get_msix_appinstaller_uri,
    nv_updater_set_embedded_config_json, resolve_canonical_ota_scope,
};
use nativeview_updater::crypto::{
    NATIVE_MANIFEST_DOMAIN, OTA_MANIFEST_DOMAIN, TrustedPublicKey, sha256_hex_bytes,
    sign_ed25519_domain_from_seed,
};
use nativeview_updater::error::UpdaterError;
use nativeview_updater::ota::boot_c_api::{
    NV_UPDATER_BOOT_FLAG_OTA_SLOT, nv_updater_boot_mark_healthy,
    nv_updater_boot_resolve_from_config, nv_updater_boot_resolve_slot_token,
    nv_updater_mark_healthy,
};
use nativeview_updater::ota::hot_swap::{HotSwapGuestHooks, OtaHotSwapCoordinator};
use nativeview_updater::ota::slots::{OtaSlotManager, SlotId};
use nativeview_updater::providers::{
    NvManifestMode, NvManifestProvider, PlatformStoreProvider,
};
use nativeview_updater::{
    ApplyMode, CheckContext, FeedFetcher, HostAbiInfo, InstallOrigin, OtaSlotApplier,
    PayloadFormat, StagedPayload, UpdateApplier, UpdateCheckOptions, UpdateKind, UpdateProvider,
    UpdaterRouter, build_production_engine_from_config_with_fetcher, clear_process_boot_tokens,
};

fn valid_wasm(tag: u8) -> Vec<u8> {
    vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, tag]
}

#[test]
fn p0_2_and_p1_5_and_p2_5_canonical_config_boot_preflight_and_mandatory_boot_token() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("nv_updater");
    let seed = [11u8; 32];
    let (_, pub_bytes) = sign_ed25519_domain_from_seed(&seed, OTA_MANIFEST_DOMAIN, b"x").unwrap();
    let mut pub_b64 = String::new();
    base64::encode_into(&pub_bytes, &mut pub_b64);

    let cfg_json = format!(
        r#"{{
            "enabled": true,
            "app_id": "com.acme.canonical",
            "native_version": "1.0.0",
            "native_sequence": 1,
            "native_build_fingerprint": "fp-canon-1",
            "channel": "stable",
            "ota_channel": "canary",
            "ota_endpoints": ["https://updates.example.com/ota.json"],
            "pubkeys": {{"k1": "{pub_b64}"}},
            "data_dir": "{}",
            "host_modules": ["updater", "http", "camera"],
            "app_store_id": "987654321",
            "msix_appinstaller_uri": "https://cdn.example.com/app.appinstaller"
        }}"#,
        data_dir.to_string_lossy().replace('\\', "\\\\")
    );

    assert_eq!(
        // SAFETY: `cfg_json` is a valid UTF-8 byte slice for this synchronous FFI call.
        unsafe { nv_updater_set_embedded_config_json(cfg_json.as_ptr(), cfg_json.len()) },
        NvModStatus::Ok as i32
    );

    let discovered = UpdaterRuntimeConfig::discover().unwrap().expect("embedded config");
    assert_eq!(discovered.effective_ota_channel(), "canary");
    assert_eq!(discovered.effective_host_modules(), vec!["updater", "http", "camera"]);
    assert_eq!(discovered.app_store_id.as_deref(), Some("987654321"));
    assert_eq!(
        discovered.msix_appinstaller_uri.as_deref(),
        Some("https://cdn.example.com/app.appinstaller")
    );

    let mut id_buf = [0u8; 64];
    let mut id_len = 0usize;
    assert_eq!(
        // SAFETY: `id_buf` and `id_len` are valid stack-allocated output pointers.
        unsafe { nv_updater_get_app_store_id(id_buf.as_mut_ptr(), id_buf.len(), &mut id_len) },
        NvModStatus::Ok as i32
    );
    assert_eq!(&id_buf[..id_len], b"987654321");

    let mut uri_buf = [0u8; 256];
    let mut uri_len = 0usize;
    assert_eq!(
        // SAFETY: `uri_buf` and `uri_len` are valid stack-allocated output pointers.
        unsafe {
            nv_updater_get_msix_appinstaller_uri(uri_buf.as_mut_ptr(), uri_buf.len(), &mut uri_len)
        },
        NvModStatus::Ok as i32
    );
    assert_eq!(&uri_buf[..uri_len], b"https://cdn.example.com/app.appinstaller");

    let scope = resolve_canonical_ota_scope(&discovered).unwrap();
    let mut mgr = OtaSlotManager::open_scoped(
        &scope.data_dir,
        &scope.app_id,
        &scope.ota_channel,
        &scope.native_version,
        scope.native_sequence,
        scope.native_artifact_sha256.clone(),
        &scope.native_fingerprint,
    )
    .unwrap();
    let wasm = valid_wasm(44);
    let sha = sha256_hex_bytes(&wasm);
    mgr.stage_and_activate("ota-canon-1", "1.1.0", 5, &wasm, &sha, &[])
        .unwrap();

    clear_process_boot_tokens();

    let mut other_mgr = OtaSlotManager::open_scoped(
        &scope.data_dir,
        &scope.app_id,
        &scope.ota_channel,
        &scope.native_version,
        scope.native_sequence,
        None,
        &scope.native_fingerprint,
    )
    .unwrap();
    assert!(matches!(other_mgr.mark_healthy(), Err(UpdaterError::StateError(_))));
    let dir_s = scope.data_dir.to_string_lossy().into_owned();
    assert_ne!(
        // SAFETY: All slices point to valid live UTF-8 buffers for the duration of the call.
        unsafe {
            nv_updater_mark_healthy(
                dir_s.as_ptr(),
                dir_s.len(),
                scope.native_version.as_ptr(),
                scope.native_version.len(),
                scope.native_fingerprint.as_ptr(),
                scope.native_fingerprint.len(),
            )
        },
        NvModStatus::Ok as i32
    );

    let mut wb = [0u8; 512];
    let mut wl = 0usize;
    let mut ab = [0u8; 512];
    let mut al = 0usize;
    let mut tb = [0u8; 256];
    let mut tl = 0usize;
    let mut sb = [0u8; 16];
    let mut sl = 0usize;
    let mut tiny_uid = [0u8; 2];
    let mut ul = 0usize;
    let mut boot_gen = 0u64;
    let mut flags = 0u32;

    // SAFETY: All output buffers and length pointers are valid stack-allocated regions.
    let rc_tiny = unsafe {
        nv_updater_boot_resolve_from_config(
            wb.as_mut_ptr(), wb.len(), &mut wl,
            ab.as_mut_ptr(), ab.len(), &mut al,
            tb.as_mut_ptr(), tb.len(), &mut tl,
            sb.as_mut_ptr(), sb.len(), &mut sl,
            tiny_uid.as_mut_ptr(), tiny_uid.len(), &mut ul,
            &mut boot_gen, &mut flags,
        )
    };
    assert_eq!(rc_tiny, NvHostStatus::BufferTooSmall as i32);
    assert_eq!(ul, "ota-canon-1".len());
    let check_unmutated = OtaSlotManager::open_scoped(
        &scope.data_dir,
        &scope.app_id,
        &scope.ota_channel,
        &scope.native_version,
        scope.native_sequence,
        None,
        &scope.native_fingerprint,
    )
    .unwrap();
    assert_eq!(check_unmutated.state().boot_attempts, 0);

    // SAFETY: All input slices and output buffers are valid stack-allocated regions.
    let rc_tiny_2 = unsafe {
        nv_updater_boot_resolve_slot_token(
            dir_s.as_ptr(), dir_s.len(),
            scope.native_version.as_ptr(), scope.native_version.len(),
            scope.native_fingerprint.as_ptr(), scope.native_fingerprint.len(),
            wb.as_mut_ptr(), wb.len(), &mut wl,
            ab.as_mut_ptr(), ab.len(), &mut al,
            &mut flags,
            sb.as_mut_ptr(), sb.len(), &mut sl,
            tiny_uid.as_mut_ptr(), tiny_uid.len(), &mut ul,
            &mut boot_gen,
        )
    };
    assert_eq!(rc_tiny_2, NvHostStatus::BufferTooSmall as i32);

    let mut ub = [0u8; 128];
    // SAFETY: All output buffers and length pointers are valid stack-allocated regions.
    let rc_ok = unsafe {
        nv_updater_boot_resolve_from_config(
            wb.as_mut_ptr(), wb.len(), &mut wl,
            ab.as_mut_ptr(), ab.len(), &mut al,
            tb.as_mut_ptr(), tb.len(), &mut tl,
            sb.as_mut_ptr(), sb.len(), &mut sl,
            ub.as_mut_ptr(), ub.len(), &mut ul,
            &mut boot_gen, &mut flags,
        )
    };
    assert_eq!(rc_ok, NvModStatus::Ok as i32);
    assert_ne!(flags & NV_UPDATER_BOOT_FLAG_OTA_SLOT, 0);
    assert_eq!(&sb[..sl], b"a");
    assert_eq!(&ub[..ul], b"ota-canon-1");
    assert_eq!(&tb[..tl], b"a:ota-canon-1:5");

    assert_eq!(nv_updater_boot_mark_healthy(), NvModStatus::Ok as i32);
    let after = OtaSlotManager::open_scoped(
        &scope.data_dir,
        &scope.app_id,
        &scope.ota_channel,
        &scope.native_version,
        scope.native_sequence,
        None,
        &scope.native_fingerprint,
    )
    .unwrap();
    assert_eq!(after.state().active_slot, Some(SlotId::A));
    assert_eq!(after.state().pending_slot, None);

    // SAFETY: Null pointer with zero length clears the embedded config override.
    unsafe {
        nv_updater_set_embedded_config_json(core::ptr::null(), 0);
    }
}

#[test]
fn p1_store_provider_independent_ota_version_and_authenticated_assets_and_hotswap_guards() {
    let tmp = tempfile::tempdir().unwrap();
    let seed = [88u8; 32];

    let store_provider = PlatformStoreProvider::new(Some("123456".into()), None)
        .with_probe(Arc::new(|| Ok(true)));
    let mut ctx = CheckContext {
        current_version: "1.0.0".into(),
        current_sequence: 1,
        native_version: "1.0.0".into(),
        target_platform: "ios-arm64".into(),
        channel: "stable".into(),
        install_id: "id-1".into(),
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
    let store_info = store_provider.check(&ctx).unwrap().expect("store update");
    assert_eq!(store_info.kind, UpdateKind::StoreNative);
    assert_eq!(store_info.download_url, "itms-apps://itunes.apple.com/app/id123456");

    ctx.origin = InstallOrigin::Standalone;
    assert!(store_provider.check(&ctx).unwrap().is_none());

    let wasm = valid_wasm(12);
    let wsha = sha256_hex_bytes(&wasm);
    let abi = HostAbiInfo::default();
    let ota_payload = format!(
        r#"{{"version":"0.1.0","sequence":1,"expires_at":2500000000,"channel":"ota-beta","nv_abi_version":{},"guest_abi_version":{},"min_native_version":"1.0.0","wasm_url":"https://cdn.example.com/app.wasm","wasm_sha256":"{wsha}","wasm_size_bytes":{}}}"#,
        abi.nv_abi_version,
        abi.guest_abi_version,
        wasm.len()
    );
    let (sig_b64, pub_bytes) =
        sign_ed25519_domain_from_seed(&seed, OTA_MANIFEST_DOMAIN, ota_payload.as_bytes()).unwrap();
    let mut ota_env = String::from("{\"key_id\":\"k1\",\"signature\":");
    push_string(&mut ota_env, &sig_b64);
    ota_env.push_str(",\"payload\":");
    push_string(&mut ota_env, &ota_payload);
    ota_env.push('}');

    struct StaticBytes(Vec<u8>);
    impl FeedFetcher for StaticBytes {
        fn fetch_bytes(&self, _: &str, _: usize) -> Result<Vec<u8>, UpdaterError> {
            Ok(self.0.clone())
        }
    }
    let cfg = UpdaterRuntimeConfig {
        enabled: true,
        app_id: "com.acme.ota01".into(),
        native_version: "2.0.0".into(),
        channel: "stable".into(),
        ota_channel: Some("ota-beta".into()),
        ota_endpoints: vec!["https://updates.example.com/ota.json".into()],
        pubkeys: vec![TrustedPublicKey {
            key_id: "k1".into(),
            public_key: pub_bytes.into(),
        }],
        data_dir: Some(tmp.path().join("ota01")),
        ..UpdaterRuntimeConfig::default()
    };
    let engine = build_production_engine_from_config_with_fetcher(
        cfg,
        Arc::new(StaticBytes(ota_env.into_bytes())),
    )
    .unwrap();
    let found = engine
        .check_sync(&UpdateCheckOptions {
            channel: None,
            force: true,
            include_ota: true,
            include_native: false,
            allow_prerelease: false,
        })
        .unwrap()
        .expect("first OTA 0.1.0 must succeed on native 2.0.0");
    assert_eq!(found.version, "0.1.0");
    assert_eq!(found.kind, UpdateKind::Ota);

    let native_payload = format!(
        r#"{{"version":"1.5.0","sequence":2,"expires_at":2500000000,"channel":"stable","mandatory":false,"platforms":{{"macos-arm64":{{"url":"https://cdn.example.com/app.tar.zst","sha256":"{}","size_bytes":100}}}}}}"#,
        sha256_hex_bytes(b"nat")
    );
    let (nsig, npub) =
        sign_ed25519_domain_from_seed(&seed, NATIVE_MANIFEST_DOMAIN, native_payload.as_bytes())
            .unwrap();
    let mut nenv = String::from("{\"key_id\":\"k1\",\"signature\":");
    push_string(&mut nenv, &nsig);
    nenv.push_str(",\"payload\":");
    push_string(&mut nenv, &native_payload);
    nenv.push('}');
    let ota_high_payload = format!(
        r#"{{"version":"99.0.0","sequence":999,"expires_at":2500000000,"channel":"stable","mandatory":false,"nv_abi_version":{},"guest_abi_version":{},"min_native_version":"1.0.0","wasm_url":"https://cdn.example.com/a.wasm","wasm_sha256":"{wsha}","wasm_size_bytes":{}}}"#,
        abi.nv_abi_version,
        abi.guest_abi_version,
        wasm.len()
    );
    let (osig, _) =
        sign_ed25519_domain_from_seed(&seed, OTA_MANIFEST_DOMAIN, ota_high_payload.as_bytes())
            .unwrap();
    let mut oenv = String::from("{\"key_id\":\"k1\",\"signature\":");
    push_string(&mut oenv, &osig);
    oenv.push_str(",\"payload\":");
    push_string(&mut oenv, &ota_high_payload);
    oenv.push('}');
    let key = TrustedPublicKey {
        key_id: "k1".into(),
        public_key: npub.into(),
    };
    let router = UpdaterRouter::builder()
        .with_target_platform("macos-arm64")
        .with_provider(Arc::new(NvManifestProvider::new(
            "ota",
            NvManifestMode::Ota,
            "https://updates.example.com/ota.json",
            vec![key.clone()],
            Arc::new(StaticBytes(oenv.into_bytes())),
        )))
        .with_provider(Arc::new(NvManifestProvider::new(
            "nat",
            NvManifestMode::Native,
            "https://updates.example.com/nat.json",
            vec![key],
            Arc::new(StaticBytes(nenv.into_bytes())),
        )))
        .build();
    let native_ctx = CheckContext {
        current_version: "1.0.0".into(),
        current_sequence: 1,
        native_version: "1.0.0".into(),
        target_platform: "macos-arm64".into(),
        channel: "stable".into(),
        install_id: "id".into(),
        origin: InstallOrigin::Standalone,
        now_unix_s: 1_750_000_000,
        abi_info: abi,
        options: UpdateCheckOptions {
            channel: None,
            force: true,
            include_ota: true,
            include_native: true,
            allow_prerelease: false,
        },
        blacklisted_ids: Vec::new(),
    };
    let mut ota_ctx = native_ctx.clone();
    ota_ctx.current_version = String::new();
    ota_ctx.current_sequence = 0;
    let picked = router.check_with_native(&ota_ctx, &native_ctx).unwrap().unwrap();
    assert_eq!(picked.kind, UpdateKind::NativeFull);

    let mut slot_mgr = OtaSlotManager::open(tmp.path().join("auth"), "1.0.0", "fp-auth").unwrap();
    let unauth_dir = tmp.path().join("unauth_stage");
    fs::create_dir_all(unauth_dir.join("assets")).unwrap();
    fs::write(unauth_dir.join("app.wasm"), &wasm).unwrap();
    fs::write(unauth_dir.join("assets/rogue.txt"), b"unauth").unwrap();
    let shared_auth = Arc::new(Mutex::new(slot_mgr));
    let applier = OtaSlotApplier::new(Arc::clone(&shared_auth));
    let unauth_staged = StagedPayload {
        update_id: "ota-unauth".into(),
        kind: UpdateKind::Ota,
        format: PayloadFormat::RawBinary,
        version: "1.1.0".into(),
        sequence: 1,
        staged_path: unauth_dir,
        sha256_hex: wsha.clone(),
        used_delta: false,
        metadata_json: None,
    };
    assert!(applier.preflight_verify(&unauth_staged).is_err());
    assert!(applier.apply(&unauth_staged, ApplyMode::OnNextRestart).is_err());

    let entry = AssetManifestEntry::new("ok.txt", sha256_bytes(b"ok"), 2, ASSET_FLAG_BUNDLED).unwrap();
    let manifest = AssetManifest::new("", vec![entry]).unwrap().encode().unwrap();
    let msha = sha256_hex_bytes(&manifest);
    {
        let mut guard = shared_auth.lock().unwrap();
        guard
            .stage_and_activate_with_assets_manifest(
                "ota-auth-ok",
                "1.1.0",
                1,
                &wasm,
                &wsha,
                Some(&manifest),
                Some(&msha),
                &[("ok.txt", b"ok")],
            )
            .unwrap();
        guard.verify_slot_integrity(SlotId::A).unwrap();
        fs::write(guard.slot_assets_dir(SlotId::A).join("rogue.txt"), b"extra").unwrap();
        assert!(guard.verify_slot_integrity(SlotId::A).is_err());
        fs::remove_file(guard.slot_assets_dir(SlotId::A).join("rogue.txt")).unwrap();
    }

    slot_mgr = OtaSlotManager::open(tmp.path().join("nofb"), "1.0.0", "fp-nofb").unwrap();
    slot_mgr
        .stage_and_activate("ota-nofb", "1.1.0", 1, &wasm, &wsha, &[])
        .unwrap();
    struct LegacyNoFallbackHooks {
        load_called: bool,
    }
    impl HotSwapGuestHooks for LegacyNoFallbackHooks {
        fn snapshot_state(&mut self) -> Result<Vec<u8>, UpdaterError> {
            Ok(Vec::new())
        }
        fn load_wasm(&mut self, _: &[u8]) -> Result<(), UpdaterError> {
            self.load_called = true;
            Ok(())
        }
        fn restore_state(&mut self, _: &[u8]) -> Result<(), UpdaterError> {
            Ok(())
        }
    }
    let chain = AssetSourceChain::new();
    let mut hooks = LegacyNoFallbackHooks { load_called: false };
    assert!(matches!(
        OtaHotSwapCoordinator::new(&mut slot_mgr, &chain).perform_hot_swap(&mut hooks),
        Err(UpdaterError::StateError(_))
    ));
    assert!(!hooks.load_called, "must fail closed before touching guest");
}
