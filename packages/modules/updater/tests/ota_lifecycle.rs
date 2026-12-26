//! Integration tests for the signed WASM + asset OTA engine:
//! - A/B slot lifecycle, promotion, and explicit rollback
//! - Power-loss `state.json` corruption recovery via `state.json.bak`
//! - Automatic crash rollback after `MAX_BOOT_ATTEMPTS = 2` + bounded 16-entry blacklist ring
//! - Native build upgrade invalidation
//! - Store-compliance extension & binary magic-byte rejection
//! - Live `OtaHotSwapCoordinator` state snapshot/restore, `AssetSourceChain` swap, and trap rollback
//! - C boot API (`nv_updater_boot_resolve_slot`, `nv_updater_mark_healthy`)

use std::fs;
use std::sync::Arc;

use nativeview_abi::{NvHostStatus, NvModStatus};
use nativeview_resources::AssetSourceChain;
use nativeview_updater::crypto::sha256_hex_bytes;
use nativeview_updater::error::UpdaterError;
use nativeview_updater::ota::boot_c_api::{
    NV_UPDATER_BOOT_FLAG_OTA_SLOT, NV_UPDATER_BOOT_FLAG_ROLLED_BACK, nv_updater_boot_resolve_slot,
    nv_updater_mark_healthy,
};
use nativeview_updater::ota::compliance::{
    BANNED_NATIVE_EXTENSIONS, detect_native_binary_magic, validate_ota_asset,
    validate_ota_rel_path, validate_ota_wasm,
};
use nativeview_updater::ota::hot_swap::{HotSwapGuestHooks, OtaHotSwapCoordinator};
use nativeview_updater::ota::slots::{OtaSlotManager, SlotId};
use nativeview_updater::policy::{MAX_BLACKLIST_ENTRIES, MAX_BOOT_ATTEMPTS};

fn valid_wasm(tag: u8) -> Vec<u8> {
    // Minimal valid WebAssembly v1 header + custom section bytes.
    vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, tag]
}

#[test]
fn ab_slot_lifecycle_power_loss_bak_recovery_and_native_invalidation() {
    let tmp = tempfile::tempdir().unwrap();
    let app_data = tmp.path();

    // 1. Fresh open starts on embedded bundle.
    let mut mgr = OtaSlotManager::open(app_data, "1.0.0", "fp-native-1").unwrap();
    assert!(!mgr.invalidated_on_open());
    let boot0 = mgr.resolve_boot_slot().unwrap();
    assert_eq!(boot0.slot, None);
    assert_eq!(boot0.slot_info.slot_name, "embedded");

    // 2. Stage v1.1.0 into slot A -> resolve_boot_slot increments boot_attempts to 1 -> mark_healthy promotes A.
    let wasm_v1 = valid_wasm(1);
    let sha_v1 = sha256_hex_bytes(&wasm_v1);
    let slot_a = mgr
        .stage_and_activate(
            "ota-1.1.0-1",
            "1.1.0",
            1,
            &wasm_v1,
            &sha_v1,
            &[("ui/theme.json", b"{\"v\":1}")],
        )
        .unwrap();
    assert_eq!(slot_a, SlotId::A);
    assert_eq!(mgr.state().pending_slot, Some(SlotId::A));
    assert_eq!(mgr.state().active_slot, None);

    let boot1 = mgr.resolve_boot_slot().unwrap();
    assert_eq!(boot1.slot, Some(SlotId::A));
    assert_eq!(mgr.state().boot_attempts, 1);

    let promoted = mgr.mark_healthy().unwrap();
    assert_eq!(promoted.slot_name, "a");
    assert!(promoted.healthy);
    assert_eq!(promoted.boot_attempts, 0);
    assert_eq!(mgr.state().active_slot, Some(SlotId::A));
    assert_eq!(mgr.state().pending_slot, None);

    // 3. Stage v1.2.0 into inactive slot B (leaving healthy A intact!).
    let wasm_v2 = valid_wasm(2);
    let sha_v2 = sha256_hex_bytes(&wasm_v2);
    let slot_b = mgr
        .stage_and_activate("ota-1.2.0-2", "1.2.0", 2, &wasm_v2, &sha_v2, &[])
        .unwrap();
    assert_eq!(slot_b, SlotId::B);
    assert_eq!(mgr.state().active_slot, Some(SlotId::A));
    assert_eq!(mgr.state().pending_slot, Some(SlotId::B));

    // 4. Simulate power-loss truncation/corruption of state.json -> recovers from state.json.bak.
    let state_path = mgr.root_dir().join("state.json");
    let bak_path = mgr.root_dir().join("state.json.bak");
    assert!(bak_path.is_file());
    fs::write(&state_path, b"{truncated-corrupt-json").unwrap();
    let recovered = OtaSlotManager::open(app_data, "1.0.0", "fp-native-1").unwrap();
    assert_eq!(recovered.state().active_slot, Some(SlotId::A));

    // 5. Simulate native app upgrade (new build fingerprint) -> invalidates OTA slots & resets to embedded.
    let upgraded = OtaSlotManager::open(app_data, "2.0.0", "fp-native-2").unwrap();
    assert!(upgraded.invalidated_on_open());
    assert_eq!(upgraded.state().active_slot, None);
    assert_eq!(upgraded.state().pending_slot, None);
    assert_eq!(upgraded.active_slot_info().slot_name, "embedded");
    assert!(!upgraded.slot_wasm_path(SlotId::A).exists());
}

#[test]
fn crash_rollback_after_max_boot_attempts_and_blacklist_ring_overflow() {
    let tmp = tempfile::tempdir().unwrap();
    let mut mgr = OtaSlotManager::open(tmp.path(), "1.0.0", "fp-1").unwrap();

    // Establish healthy slot A (v1.1.0).
    let wasm_good = valid_wasm(10);
    let sha_good = sha256_hex_bytes(&wasm_good);
    mgr.stage_and_activate("ota-good-1", "1.1.0", 1, &wasm_good, &sha_good, &[])
        .unwrap();
    assert_eq!(mgr.resolve_boot_slot().unwrap().slot, Some(SlotId::A));
    mgr.mark_healthy().unwrap();

    // Stage crashing release into slot B (v1.2.0).
    let wasm_bad = valid_wasm(99);
    let sha_bad = sha256_hex_bytes(&wasm_bad);
    mgr.stage_and_activate("ota-bad-2", "1.2.0", 2, &wasm_bad, &sha_bad, &[])
        .unwrap();

    // Simulate MAX_BOOT_ATTEMPTS (2) failed boots without calling mark_healthy().
    for attempt in 1..=MAX_BOOT_ATTEMPTS {
        let mut reopened = OtaSlotManager::open(tmp.path(), "1.0.0", "fp-1").unwrap();
        let res = reopened.resolve_boot_slot().unwrap();
        assert_eq!(res.slot, Some(SlotId::B));
        assert_eq!(reopened.state().boot_attempts, attempt);
        assert!(res.rolled_back_reason.is_none());
    }

    // Boot #3 exceeds MAX_BOOT_ATTEMPTS -> automatic rollback to slot A + blacklist ota-bad-2!
    let mut mgr_after = OtaSlotManager::open(tmp.path(), "1.0.0", "fp-1").unwrap();
    let rolled = mgr_after.resolve_boot_slot().unwrap();
    assert_eq!(rolled.slot, Some(SlotId::A));
    assert!(rolled.rolled_back_reason.is_some());
    assert!(mgr_after.state().is_blacklisted("ota-bad-2"));
    assert_eq!(mgr_after.state().pending_slot, None);
    assert_eq!(mgr_after.state().boot_attempts, 0);

    // Attempting to re-stage the blacklisted release is rejected.
    let err = mgr_after
        .stage_and_activate("ota-bad-2", "1.2.0", 2, &wasm_bad, &sha_bad, &[])
        .unwrap_err();
    assert!(matches!(err, UpdaterError::Blacklisted(_)));

    // Verify bounded 16-entry blacklist ring overflow (FIFO eviction of oldest).
    let mut state = mgr_after.state().clone();
    state.blacklisted_releases.clear();
    for i in 0..(MAX_BLACKLIST_ENTRIES + 4) {
        state.record_blacklist(&format!("bad-{i}"));
    }
    assert_eq!(state.blacklisted_releases.len(), MAX_BLACKLIST_ENTRIES as usize);
    assert!(!state.is_blacklisted("bad-0"));
    assert!(!state.is_blacklisted("bad-3"));
    assert!(state.is_blacklisted("bad-4"));
    assert!(state.is_blacklisted(&format!("bad-{}", MAX_BLACKLIST_ENTRIES + 3)));
}

#[test]
fn corrupt_pending_slot_rolls_back_immediately() {
    let tmp = tempfile::tempdir().unwrap();
    let mut mgr = OtaSlotManager::open(tmp.path(), "1.0.0", "fp-1").unwrap();
    let wasm = valid_wasm(7);
    let sha = sha256_hex_bytes(&wasm);
    mgr.stage_and_activate("ota-corrupt-1", "1.1.0", 1, &wasm, &sha, &[])
        .unwrap();

    // Tamper app.wasm on disk after staging.
    fs::write(mgr.slot_wasm_path(SlotId::A), valid_wasm(8)).unwrap();

    let resolved = mgr.resolve_boot_slot().unwrap();
    assert_eq!(resolved.slot, None); // Fell back to embedded
    assert!(resolved.rolled_back_reason.is_some());
    assert!(mgr.state().is_blacklisted("ota-corrupt-1"));
}

#[test]
fn store_compliance_rejects_native_extensions_magic_bytes_and_traversal() {
    for &ext in BANNED_NATIVE_EXTENSIONS {
        let path = format!("plugins/payload{ext}");
        let err = validate_ota_rel_path(&path).unwrap_err();
        assert!(
            matches!(err, UpdaterError::ComplianceViolation(_)),
            "expected compliance violation for `{path}`"
        );
    }
    assert!(validate_ota_rel_path("MyKit.framework/MyKit").is_err());
    assert!(validate_ota_rel_path("libnative.so.1.2").is_err());
    assert!(validate_ota_rel_path("../escape.txt").is_err());
    assert!(validate_ota_rel_path("/abs/path.png").is_err());
    assert!(validate_ota_rel_path("C:drive_rel.png").is_err());
    assert!(validate_ota_rel_path("C:/abs_drive.png").is_err());
    assert!(validate_ota_rel_path("icon.png:evil.exe").is_err());
    assert!(validate_ota_rel_path("assets/icons/logo.png").is_ok());

    // Native executable magic bytes disguised with safe `.png` / `.bin` extension.
    let magic_samples: &[(&str, &[u8])] = &[
        ("Mach-O 64 LE", &[0xCF, 0xFA, 0xED, 0xFE, 0, 0, 0, 0]),
        ("Mach-O 32 BE", &[0xFE, 0xED, 0xFA, 0xCE, 0, 0, 0, 0]),
        ("Mach-O Fat", &[0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 0]),
        ("ELF", b"\x7fELF\x02\x01\x01\x00"),
        ("PE MZ stub", &[b'M', b'Z', 0x90, 0x00, 0x03, 0x00]),
        ("DEX", b"dex\n039\0"),
    ];
    for &(label, bytes) in magic_samples {
        assert!(
            detect_native_binary_magic(bytes).is_some(),
            "failed to detect {label}"
        );
        let err = validate_ota_asset("images/icon.png", bytes).unwrap_err();
        assert!(
            matches!(err, UpdaterError::ComplianceViolation(_)),
            "expected compliance rejection for {label}"
        );
        assert!(validate_ota_wasm(bytes).is_err());
    }

    // Valid WASM + static JSON asset pass cleanly.
    assert!(validate_ota_wasm(&valid_wasm(1)).is_ok());
    assert!(validate_ota_asset("config/strings.json", b"{\"ok\":true}").is_ok());
}

struct MockGuest {
    loaded_wasm: Vec<u8>,
    state: Vec<u8>,
    trap_on_tag: Option<u8>,
}

impl HotSwapGuestHooks for MockGuest {
    fn snapshot_state(&mut self) -> Result<Vec<u8>, UpdaterError> {
        Ok(self.state.clone())
    }

    fn load_wasm(&mut self, wasm_bytes: &[u8]) -> Result<(), UpdaterError> {
        if let Some(bad_tag) = self.trap_on_tag
            && wasm_bytes.last().copied() == Some(bad_tag)
        {
            return Err(UpdaterError::StateError("simulated WASM trap on init".into()));
        }
        self.loaded_wasm = wasm_bytes.to_vec();
        Ok(())
    }

    fn restore_state(&mut self, snapshot: &[u8]) -> Result<(), UpdaterError> {
        self.state = snapshot.to_vec();
        Ok(())
    }
}

#[test]
fn hot_swap_coordinator_swaps_assets_and_rolls_back_on_trap() {
    let tmp = tempfile::tempdir().unwrap();
    let chain = Arc::new(AssetSourceChain::new());
    let mut mgr = OtaSlotManager::open(tmp.path(), "1.0.0", "fp-1").unwrap();

    // 1. Stage v1.1.0 with an asset and hot-swap cleanly.
    let wasm_v1 = valid_wasm(11);
    let sha_v1 = sha256_hex_bytes(&wasm_v1);
    mgr.stage_and_activate(
        "ota-1.1.0-1",
        "1.1.0",
        1,
        &wasm_v1,
        &sha_v1,
        &[("copy/banner.txt", b"hello-v1")],
    )
    .unwrap();

    let mut guest = MockGuest {
        loaded_wasm: valid_wasm(0),
        state: b"user-scroll=42".to_vec(),
        trap_on_tag: None,
    };
    let embedded = valid_wasm(0);
    {
        let mut coord =
            OtaHotSwapCoordinator::new(&mut mgr, &chain).with_embedded_wasm_fallback(&embedded);
        let res = coord.perform_hot_swap(&mut guest).unwrap();
        assert_eq!(res.slot, SlotId::A);
        assert_eq!(res.restored_state_bytes, b"user-scroll=42".len());
    }
    assert_eq!(guest.loaded_wasm, wasm_v1);
    assert_eq!(guest.state, b"user-scroll=42");
    assert_eq!(
        &*chain.load("asset://copy/banner.txt").unwrap().unwrap().bytes,
        b"hello-v1"
    );
    mgr.mark_healthy().unwrap();

    // 2. Stage v1.2.0 that traps during load_wasm -> coordinator automatically restores v1.1.0 WASM,
    //    restores v1.1.0 AssetSourceChain, rolls back pending slot B, and blacklists v1.2.0!
    let wasm_trap = valid_wasm(77);
    let sha_trap = sha256_hex_bytes(&wasm_trap);
    mgr.stage_and_activate(
        "ota-1.2.0-trap",
        "1.2.0",
        2,
        &wasm_trap,
        &sha_trap,
        &[("copy/banner.txt", b"broken-v2")],
    )
    .unwrap();
    guest.trap_on_tag = Some(77);

    {
        let mut coord = OtaHotSwapCoordinator::new(&mut mgr, &chain);
        let err = coord.perform_hot_swap(&mut guest).unwrap_err();
        assert!(matches!(err, UpdaterError::StateError(_)));
    }
    assert_eq!(guest.loaded_wasm, wasm_v1);
    assert_eq!(guest.state, b"user-scroll=42");
    assert_eq!(
        &*chain.load("asset://copy/banner.txt").unwrap().unwrap().bytes,
        b"hello-v1"
    );
    assert_eq!(mgr.state().active_slot, Some(SlotId::A));
    assert_eq!(mgr.state().pending_slot, None);
    assert!(mgr.state().is_blacklisted("ota-1.2.0-trap"));
}

#[test]
fn c_boot_api_resolves_slot_and_marks_healthy() {
    let tmp = tempfile::tempdir().unwrap();
    let app_dir = tmp.path().to_string_lossy().into_owned();
    let ver = "1.0.0";
    let fp = "fp-c-api";

    let mut mgr = OtaSlotManager::open(&app_dir, ver, fp).unwrap();
    let wasm = valid_wasm(3);
    let sha = sha256_hex_bytes(&wasm);
    mgr.stage_and_activate("ota-c-1", "1.1.0", 1, &wasm, &sha, &[("a.txt", b"ok")])
        .unwrap();

    let mut wasm_buf = [0u8; 512];
    let mut wasm_len = 0usize;
    let mut assets_buf = [0u8; 512];
    let mut assets_len = 0usize;
    let mut flags = 0u32;

    // P0-11: Buffer-size probe (cap=0) must return BufferTooSmall + required lengths WITHOUT
    // incrementing `boot_attempts`!
    // SAFETY: All non-null pointers reference valid string/stack outputs; null buffers have cap 0.
    let probe_rc = unsafe {
        nv_updater_boot_resolve_slot(
            app_dir.as_ptr(),
            app_dir.len(),
            ver.as_ptr(),
            ver.len(),
            fp.as_ptr(),
            fp.len(),
            core::ptr::null_mut(),
            0,
            &mut wasm_len,
            core::ptr::null_mut(),
            0,
            &mut assets_len,
            &mut flags,
        )
    };
    assert_eq!(probe_rc, NvHostStatus::BufferTooSmall as i32);
    assert!(wasm_len > 0);
    assert!(assets_len > 0);
    let after_probe = OtaSlotManager::open(&app_dir, ver, fp).unwrap();
    assert_eq!(
        after_probe.state().boot_attempts,
        0,
        "buffer probe must not increment boot_attempts"
    );

    // SAFETY: All pointers reference valid stack/string buffers with matching lengths.
    let rc = unsafe {
        nv_updater_boot_resolve_slot(
            app_dir.as_ptr(),
            app_dir.len(),
            ver.as_ptr(),
            ver.len(),
            fp.as_ptr(),
            fp.len(),
            wasm_buf.as_mut_ptr(),
            wasm_buf.len(),
            &mut wasm_len,
            assets_buf.as_mut_ptr(),
            assets_buf.len(),
            &mut assets_len,
            &mut flags,
        )
    };
    assert_eq!(rc, NvModStatus::Ok as i32);
    assert_ne!(flags & NV_UPDATER_BOOT_FLAG_OTA_SLOT, 0);
    assert_eq!(flags & NV_UPDATER_BOOT_FLAG_ROLLED_BACK, 0);
    let after_commit = OtaSlotManager::open(&app_dir, ver, fp).unwrap();
    assert_eq!(after_commit.state().boot_attempts, 1);
    let wasm_path = std::str::from_utf8(&wasm_buf[..wasm_len]).unwrap();
    assert!(wasm_path.ends_with("app.wasm"), "got {wasm_path}");
    let assets_path = std::str::from_utf8(&assets_buf[..assets_len]).unwrap();
    assert!(assets_path.ends_with("assets"), "got {assets_path}");

    // SAFETY: Valid UTF-8 input slices.
    let healthy_rc = unsafe {
        nv_updater_mark_healthy(
            app_dir.as_ptr(),
            app_dir.len(),
            ver.as_ptr(),
            ver.len(),
            fp.as_ptr(),
            fp.len(),
        )
    };
    assert_eq!(healthy_rc, NvModStatus::Ok as i32);

    let after = OtaSlotManager::open(&app_dir, ver, fp).unwrap();
    assert_eq!(after.state().active_slot, Some(SlotId::A));
    assert_eq!(after.state().pending_slot, None);
    assert_eq!(after.state().boot_attempts, 0);
}

#[test]
fn slot_integrity_verifies_staged_asset_sha256_and_rollback_skips_blacklisted_fallback() {
    let tmp = tempfile::tempdir().unwrap();
    let mut mgr = OtaSlotManager::open(tmp.path(), "1.0.0", "fp-assets").unwrap();

    // P1-3: Stage slot A with a REAL authenticated NVAM0001 assets.nvmanifest + expected sha256.
    let wasm1 = valid_wasm(21);
    let sha1 = sha256_hex_bytes(&wasm1);
    let hello_bytes = b"hi";
    let manifest_entry = nativeview_assets::AssetManifestEntry::new(
        "copy/hello.txt",
        nativeview_hash::sha256_bytes(hello_bytes),
        hello_bytes.len() as u64,
        nativeview_assets::ASSET_FLAG_BUNDLED,
    )
    .unwrap();
    let asset_manifest = nativeview_assets::AssetManifest::new("", vec![manifest_entry])
        .unwrap()
        .encode()
        .unwrap();
    let asset_sha = sha256_hex_bytes(&asset_manifest);

    // Fake/corrupt non-NVAM0001 manifest bytes are rejected even when sha256 matches.
    let fake_manifest = b"NVAM0001-payload";
    let fake_sha = sha256_hex_bytes(fake_manifest);
    assert!(matches!(
        mgr.stage_and_activate_with_assets_digest(
            "ota-1.1.0-1",
            "1.1.0",
            1,
            &wasm1,
            &sha1,
            &[("assets.nvmanifest", fake_manifest)],
            Some(&fake_sha),
        ),
        Err(UpdaterError::InvalidArg(_))
    ));

    // Wrong assets_sha256 is rejected at stage time.
    assert!(matches!(
        mgr.stage_and_activate_with_assets_digest(
            "ota-1.1.0-1",
            "1.1.0",
            1,
            &wasm1,
            &sha1,
            &[("assets.nvmanifest", &asset_manifest), ("copy/hello.txt", hello_bytes)],
            Some(&"0".repeat(64)),
        ),
        Err(UpdaterError::HashMismatch { .. })
    ));

    mgr.stage_and_activate_with_assets_digest(
        "ota-1.1.0-1",
        "1.1.0",
        1,
        &wasm1,
        &sha1,
        &[("assets.nvmanifest", &asset_manifest), ("copy/hello.txt", hello_bytes)],
        Some(&asset_sha),
    )
    .unwrap();
    assert!(mgr.verify_slot_integrity(SlotId::A).is_ok());

    // Tampering with a staged asset file on disk fails verify_slot_integrity.
    let tampered_asset = mgr.slot_assets_dir(SlotId::A).join("copy/hello.txt");
    fs::write(&tampered_asset, b"tampered").unwrap();
    assert!(mgr.verify_slot_integrity(SlotId::A).is_err());

    // Restore valid asset, promote A, then stage & promote B.
    fs::write(&tampered_asset, hello_bytes).unwrap();
    assert!(mgr.resolve_boot_slot().unwrap().slot == Some(SlotId::A));
    mgr.mark_healthy().unwrap();

    let wasm2 = valid_wasm(22);
    let sha2 = sha256_hex_bytes(&wasm2);
    mgr.stage_and_activate("ota-1.2.0-2", "1.2.0", 2, &wasm2, &sha2, &[])
        .unwrap();
    assert!(mgr.resolve_boot_slot().unwrap().slot == Some(SlotId::B));
    mgr.mark_healthy().unwrap();

    // Roll back from B -> A (blacklists B), then roll back from A -> must NOT return to
    // blacklisted B, must fall back to embedded (`None`)!
    let info1 = mgr.rollback(Some("bad-b")).unwrap();
    assert_eq!(info1.slot_name, "a");
    assert!(mgr.state().is_blacklisted("ota-1.2.0-2"));

    let info2 = mgr.rollback(Some("bad-a")).unwrap();
    assert_eq!(info2.slot_name, "embedded");
    assert_eq!(mgr.state().active_slot, None);
    assert!(mgr.state().is_blacklisted("ota-1.1.0-1"));
}
