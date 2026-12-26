//! Advanced OTA tests covering:
//! - P1-3: Authenticated `NVAM0001` (`AssetManifest`) verification (exact entries, sizes,
//!   SHA-256 digests, missing/extra rejection, aggregate `MAX_OTA_ASSET_BYTES` cap).
//! - P1-4: Bounded O(1) `state.json` (~1 KiB even for 1,000 staged assets) + pre-mutation size
//!   validation + boot-time verification of every asset against `slots/{a,b}/assets.nvmanifest`.
//! - P1-5: `BootToken { slot, update_id, generation }`, `state.lock` serialization, zero-boot
//!   `mark_healthy()` rejection, and C ABI `nv_updater_boot_resolve_slot_token` +
//!   `nv_updater_mark_healthy_token`.
//! - P1-6: Transactional hot-swap (`prepare_replacement` / `commit_replacement` /
//!   `abort_replacement` keeping original guest & `AssetSourceChain` intact on failure, plus
//!   explicit surfacing of restore errors).

use std::fs;
use std::sync::Arc;

use nativeview_abi::NvModStatus;
use nativeview_assets::{ASSET_FLAG_BUNDLED, AssetManifest, AssetManifestEntry};
use nativeview_hash::sha256_bytes;
use nativeview_resources::AssetSourceChain;
use nativeview_updater::crypto::sha256_hex_bytes;
use nativeview_updater::error::UpdaterError;
use nativeview_updater::ota::boot_c_api::{
    nv_updater_activate_boot_assets, nv_updater_boot_resolve_slot_token,
    nv_updater_mark_healthy_token,
};
use nativeview_updater::ota::hot_swap::{HotSwapGuestHooks, OtaHotSwapCoordinator};
use nativeview_updater::ota::slots::{BootToken, OtaSlotManager, SlotId};
use nativeview_updater::policy::MAX_OTA_ASSET_BYTES;

fn valid_wasm(tag: u8) -> Vec<u8> {
    vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, tag]
}

fn build_manifest(assets: &[(&str, &[u8])]) -> Vec<u8> {
    let entries: Vec<AssetManifestEntry> = assets
        .iter()
        .map(|&(path, bytes)| {
            AssetManifestEntry::new(path, sha256_bytes(bytes), bytes.len() as u64, ASSET_FLAG_BUNDLED)
                .expect("valid manifest entry")
        })
        .collect();
    AssetManifest::new("", entries)
        .expect("valid manifest")
        .encode()
        .expect("encode manifest")
}

#[test]
fn ota_1000_assets_keeps_state_json_o1_and_verifies_every_asset_against_nvmanifest() {
    let tmp = tempfile::tempdir().unwrap();
    let mut mgr = OtaSlotManager::open(tmp.path(), "1.0.0", "fp-1k").unwrap();

    // Build 1,000 real assets + NVAM0001 manifest.
    let owned: Vec<(String, Vec<u8>)> = (0..1000)
        .map(|i| {
            (
                format!("pack/dir_{:02}/asset_{:04}.txt", i / 100, i),
                format!("payload-{i:04}").into_bytes(),
            )
        })
        .collect();
    let refs: Vec<(&str, &[u8])> = owned
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_slice()))
        .collect();
    let manifest_bytes = build_manifest(&refs);
    let manifest_sha = sha256_hex_bytes(&manifest_bytes);

    let wasm = valid_wasm(1);
    let wasm_sha = sha256_hex_bytes(&wasm);
    let slot = mgr
        .stage_and_activate_with_assets_manifest(
            "ota-1000",
            "1.1.0",
            1,
            &wasm,
            &wasm_sha,
            Some(&manifest_bytes),
            Some(&manifest_sha),
            &refs,
        )
        .unwrap();
    assert_eq!(slot, SlotId::A);

    // P1-4: state.json MUST remain O(1) (< 2 KiB) even with 1,000 staged assets!
    let state_json_len = fs::metadata(mgr.root_dir().join("state.json")).unwrap().len();
    assert!(
        state_json_len < 2048,
        "expected O(1) state.json < 2 KiB for 1,000 assets, got {state_json_len} bytes"
    );
    assert!(mgr.slot_assets_manifest_path(SlotId::A).is_file());
    mgr.verify_slot_integrity(SlotId::A).unwrap();

    // Tampering with asset #777 on disk MUST be detected by verify_slot_integrity!
    let target_file = mgr.slot_assets_dir(SlotId::A).join("pack/dir_07/asset_0777.txt");
    fs::write(&target_file, b"tampered-777").unwrap();
    assert!(mgr.verify_slot_integrity(SlotId::A).is_err());

    // Tampering with assets.nvmanifest itself MUST also be detected!
    fs::write(&target_file, b"payload-0777").unwrap();
    mgr.verify_slot_integrity(SlotId::A).unwrap();
    fs::write(mgr.slot_assets_manifest_path(SlotId::A), b"corrupt").unwrap();
    assert!(mgr.verify_slot_integrity(SlotId::A).is_err());
}

#[test]
fn ota_nvam0001_rejects_missing_extra_mismatched_and_oversized_assets() {
    let tmp = tempfile::tempdir().unwrap();
    let mut mgr = OtaSlotManager::open(tmp.path(), "1.0.0", "fp-nvam").unwrap();
    let wasm = valid_wasm(2);
    let wasm_sha = sha256_hex_bytes(&wasm);

    let a1 = ("ui/a.txt", b"alpha".as_slice());
    let a2 = ("ui/b.txt", b"beta".as_slice());
    let manifest_bytes = build_manifest(&[a1, a2]);
    let manifest_sha = sha256_hex_bytes(&manifest_bytes);

    // 1. Missing declared asset rejected.
    assert!(matches!(
        mgr.stage_and_activate_with_assets_manifest(
            "ota-m1",
            "1.1.0",
            1,
            &wasm,
            &wasm_sha,
            Some(&manifest_bytes),
            Some(&manifest_sha),
            &[a1],
        ),
        Err(UpdaterError::NotFound(_))
    ));

    // 2. Extra undeclared asset rejected.
    assert!(matches!(
        mgr.stage_and_activate_with_assets_manifest(
            "ota-m2",
            "1.1.0",
            1,
            &wasm,
            &wasm_sha,
            Some(&manifest_bytes),
            Some(&manifest_sha),
            &[a1, a2, ("ui/extra.txt", b"sneaky")],
        ),
        Err(UpdaterError::InvalidArg(_))
    ));

    // 3. Wrong content (same size, different SHA-256) rejected.
    assert!(matches!(
        mgr.stage_and_activate_with_assets_manifest(
            "ota-m3",
            "1.1.0",
            1,
            &wasm,
            &wasm_sha,
            Some(&manifest_bytes),
            Some(&manifest_sha),
            &[a1, ("ui/b.txt", b"BETA")],
        ),
        Err(UpdaterError::HashMismatch { .. })
    ));

    // 4. Aggregate size exceeding MAX_OTA_ASSET_BYTES rejected!
    let huge_entry1 = AssetManifestEntry::new(
        "big/1.bin",
        [0xAAu8; 32],
        u64::from(MAX_OTA_ASSET_BYTES) / 2 + 1024,
        ASSET_FLAG_BUNDLED,
    )
    .unwrap();
    let huge_entry2 = AssetManifestEntry::new(
        "big/2.bin",
        [0xBBu8; 32],
        u64::from(MAX_OTA_ASSET_BYTES) / 2 + 1024,
        ASSET_FLAG_BUNDLED,
    )
    .unwrap();
    let huge_manifest = AssetManifest::new("", vec![huge_entry1, huge_entry2])
        .unwrap()
        .encode()
        .unwrap();
    // Note: even before reading/allocating 64 MiB, mismatched size or cap check rejects cleanly.
    assert!(
        mgr.stage_and_activate_with_assets_manifest(
            "ota-huge",
            "1.1.0",
            1,
            &wasm,
            &wasm_sha,
            Some(&huge_manifest),
            None,
            &[("big/1.bin", b"small"), ("big/2.bin", b"small")],
        )
        .is_err()
    );
}

#[test]
fn boot_token_zero_boot_guard_and_c_api_token_verification() {
    let tmp = tempfile::tempdir().unwrap();
    let app_dir = tmp.path().to_string_lossy().into_owned();
    let ver = "1.0.0";
    let fp = "fp-tok";

    let mut mgr = OtaSlotManager::open(&app_dir, ver, fp).unwrap();
    let wasm = valid_wasm(5);
    let sha = sha256_hex_bytes(&wasm);
    mgr.stage_and_activate("ota-tok-1", "1.1.0", 1, &wasm, &sha, &[])
        .unwrap();

    // P1-5: Freshly staged pending slot with boot_attempts == 0 MUST NOT be promotable!
    assert!(matches!(mgr.mark_healthy(), Err(UpdaterError::StateError(_))));
    let fake_token = BootToken {
        slot: Some(SlotId::A),
        update_id: "ota-tok-1".into(),
        generation: mgr.state().generation,
    };
    assert!(matches!(
        mgr.mark_healthy_with_token(&fake_token),
        Err(UpdaterError::StateError(_))
    ));

    // Resolve via C ABI token endpoint -> increments boot_attempts to 1 and returns BootToken.
    let mut wasm_buf = [0u8; 512];
    let mut wasm_len = 0usize;
    let mut assets_buf = [0u8; 512];
    let mut assets_len = 0usize;
    let mut flags = 0u32;
    let mut slot_buf = [0u8; 16];
    let mut slot_len = 0usize;
    let mut uid_buf = [0u8; 128];
    let mut uid_len = 0usize;
    let mut generation = 0u64;

    // SAFETY: All pointers reference valid stack/string buffers with matching lengths.
    let rc = unsafe {
        nv_updater_boot_resolve_slot_token(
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
            slot_buf.as_mut_ptr(),
            slot_buf.len(),
            &mut slot_len,
            uid_buf.as_mut_ptr(),
            uid_buf.len(),
            &mut uid_len,
            &mut generation,
        )
    };
    assert_eq!(rc, NvModStatus::Ok as i32);
    let slot_str = std::str::from_utf8(&slot_buf[..slot_len]).unwrap();
    let uid_str = std::str::from_utf8(&uid_buf[..uid_len]).unwrap();
    assert_eq!(slot_str, "a");
    assert_eq!(uid_str, "ota-tok-1");
    assert!(generation >= 2);

    // Stale generation is rejected!
    // SAFETY: All pointers reference valid UTF-8 string slices with matching lengths.
    let stale_rc = unsafe {
        nv_updater_mark_healthy_token(
            app_dir.as_ptr(),
            app_dir.len(),
            ver.as_ptr(),
            ver.len(),
            fp.as_ptr(),
            fp.len(),
            slot_str.as_ptr(),
            slot_str.len(),
            uid_str.as_ptr(),
            uid_str.len(),
            generation - 1,
        )
    };
    assert_ne!(stale_rc, NvModStatus::Ok as i32);

    // Mismatched update_id is rejected!
    let bad_uid = "ota-other";
    // SAFETY: All pointers reference valid UTF-8 string slices with matching lengths.
    let bad_uid_rc = unsafe {
        nv_updater_mark_healthy_token(
            app_dir.as_ptr(),
            app_dir.len(),
            ver.as_ptr(),
            ver.len(),
            fp.as_ptr(),
            fp.len(),
            slot_str.as_ptr(),
            slot_str.len(),
            bad_uid.as_ptr(),
            bad_uid.len(),
            generation,
        )
    };
    assert_ne!(bad_uid_rc, NvModStatus::Ok as i32);

    // Exact token succeeds!
    // SAFETY: All pointers reference valid UTF-8 string slices with matching lengths.
    let ok_rc = unsafe {
        nv_updater_mark_healthy_token(
            app_dir.as_ptr(),
            app_dir.len(),
            ver.as_ptr(),
            ver.len(),
            fp.as_ptr(),
            fp.len(),
            slot_str.as_ptr(),
            slot_str.len(),
            uid_str.as_ptr(),
            uid_str.len(),
            generation,
        )
    };
    assert_eq!(ok_rc, NvModStatus::Ok as i32);

    // Replaying the now-consumed token is rejected (generation advanced!).
    // SAFETY: All pointers reference valid UTF-8 string slices with matching lengths.
    let replay_rc = unsafe {
        nv_updater_mark_healthy_token(
            app_dir.as_ptr(),
            app_dir.len(),
            ver.as_ptr(),
            ver.len(),
            fp.as_ptr(),
            fp.len(),
            slot_str.as_ptr(),
            slot_str.len(),
            uid_str.as_ptr(),
            uid_str.len(),
            generation,
        )
    };
    assert_ne!(replay_rc, NvModStatus::Ok as i32);
}

#[test]
fn transactional_hot_swap_keeps_live_guest_and_assets_intact_on_prepare_failure_and_surfaces_restore_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let chain = Arc::new(AssetSourceChain::new());
    let mut mgr = OtaSlotManager::open(tmp.path(), "1.0.0", "fp-tx").unwrap();

    struct TransactionalGuest {
        live_wasm: Vec<u8>,
        live_state: Vec<u8>,
        staged: Option<(Vec<u8>, Vec<u8>)>,
        fail_prepare: bool,
        aborted: usize,
    }
    impl HotSwapGuestHooks for TransactionalGuest {
        fn snapshot_state(&mut self) -> Result<Vec<u8>, UpdaterError> {
            Ok(self.live_state.clone())
        }
        fn load_wasm(&mut self, _: &[u8]) -> Result<(), UpdaterError> {
            Err(UpdaterError::StateError("should use transactional path".into()))
        }
        fn restore_state(&mut self, _: &[u8]) -> Result<(), UpdaterError> {
            Err(UpdaterError::StateError("should use transactional path".into()))
        }
        fn supports_transactional_prepare(&self) -> bool {
            true
        }
        fn prepare_replacement(&mut self, wasm: &[u8], snap: &[u8]) -> Result<(), UpdaterError> {
            if self.fail_prepare {
                return Err(UpdaterError::StateError("replacement init trap".into()));
            }
            self.staged = Some((wasm.to_vec(), snap.to_vec()));
            Ok(())
        }
        fn commit_replacement(&mut self) -> Result<(), UpdaterError> {
            let (w, s) = self
                .staged
                .take()
                .ok_or_else(|| UpdaterError::StateError("nothing prepared".into()))?;
            self.live_wasm = w;
            self.live_state = s;
            Ok(())
        }
        fn abort_replacement(&mut self) -> Result<(), UpdaterError> {
            self.staged = None;
            self.aborted += 1;
            Ok(())
        }
    }

    // 1. Stage v1.1.0 and commit transactionally.
    let wasm1 = valid_wasm(11);
    let sha1 = sha256_hex_bytes(&wasm1);
    mgr.stage_and_activate(
        "ota-tx-1",
        "1.1.0",
        1,
        &wasm1,
        &sha1,
        &[("copy/title.txt", b"v1")],
    )
    .unwrap();
    let mut tx_guest = TransactionalGuest {
        live_wasm: valid_wasm(0),
        live_state: b"state-1".to_vec(),
        staged: None,
        fail_prepare: false,
        aborted: 0,
    };
    let res1 = OtaHotSwapCoordinator::new(&mut mgr, &chain)
        .perform_hot_swap(&mut tx_guest)
        .unwrap();
    assert_eq!(res1.slot, SlotId::A);
    assert_eq!(tx_guest.live_wasm, wasm1);
    assert_eq!(&*chain.load("asset://copy/title.txt").unwrap().unwrap().bytes, b"v1");
    mgr.mark_healthy_with_token(&res1.boot_token).unwrap();

    // 2. Stage v1.2.0 that traps during prepare_replacement -> live guest AND AssetSourceChain
    //    are NEVER mutated!
    let wasm2 = valid_wasm(22);
    let sha2 = sha256_hex_bytes(&wasm2);
    mgr.stage_and_activate(
        "ota-tx-2",
        "1.2.0",
        2,
        &wasm2,
        &sha2,
        &[("copy/title.txt", b"v2-broken")],
    )
    .unwrap();
    tx_guest.fail_prepare = true;
    assert!(
        OtaHotSwapCoordinator::new(&mut mgr, &chain)
            .perform_hot_swap(&mut tx_guest)
            .is_err()
    );
    assert_eq!(tx_guest.aborted, 1);
    assert_eq!(tx_guest.live_wasm, wasm1);
    assert_eq!(&*chain.load("asset://copy/title.txt").unwrap().unwrap().bytes, b"v1");
    assert!(mgr.state().is_blacklisted("ota-tx-2"));

    // 3. Legacy non-transactional guest where restore_state fails during rollback MUST surface
    //    the rollback/restore error explicitly (never swallow it!).
    struct FailingRestoreGuest;
    impl HotSwapGuestHooks for FailingRestoreGuest {
        fn snapshot_state(&mut self) -> Result<Vec<u8>, UpdaterError> {
            Ok(b"snap".to_vec())
        }
        fn load_wasm(&mut self, _: &[u8]) -> Result<(), UpdaterError> {
            Err(UpdaterError::StateError("load failed".into()))
        }
        fn restore_state(&mut self, _: &[u8]) -> Result<(), UpdaterError> {
            Ok(())
        }
    }
    let wasm3 = valid_wasm(33);
    let sha3 = sha256_hex_bytes(&wasm3);
    mgr.stage_and_activate("ota-tx-3", "1.3.0", 3, &wasm3, &sha3, &[])
        .unwrap();
    let err = OtaHotSwapCoordinator::new(&mut mgr, &chain)
        .perform_hot_swap(&mut FailingRestoreGuest)
        .unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("recovery errors") && msg.contains("restore previous wasm failed"),
        "expected explicit recovery error surfacing, got: {msg}"
    );
}

#[test]
fn boot_c_api_normalizes_nv_updater_root_and_activates_global_asset_chain() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("nv_updater");
    let root_str = root.to_string_lossy().into_owned();
    let ver = "1.0.0";
    let fp = "fp-root-act";

    // Stage via `open_root` (matching `factory.rs` / `default_os_data_dir`) directly at `.../nv_updater`.
    let mut mgr = OtaSlotManager::open_root(&root, ver, fp).unwrap();
    let wasm = valid_wasm(77);
    let sha = sha256_hex_bytes(&wasm);
    mgr.stage_and_activate(
        "ota-root-1",
        "1.2.0",
        1,
        &wasm,
        &sha,
        &[("boot/hello.txt", b"ota-boot-asset")],
    )
    .unwrap();

    let mut wasm_buf = [0u8; 512];
    let mut wasm_len = 0usize;
    let mut assets_buf = [0u8; 512];
    let mut assets_len = 0usize;
    let mut flags = 0u32;
    let mut slot_buf = [0u8; 16];
    let mut slot_len = 0usize;
    let mut uid_buf = [0u8; 128];
    let mut uid_len = 0usize;
    let mut generation = 0u64;

    // Passing `.../nv_updater` directly MUST NOT double-nest `nv_updater/nv_updater`!
    // SAFETY: All pointers reference valid stack/string buffers with matching lengths.
    let rc = unsafe {
        nv_updater_boot_resolve_slot_token(
            root_str.as_ptr(),
            root_str.len(),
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
            slot_buf.as_mut_ptr(),
            slot_buf.len(),
            &mut slot_len,
            uid_buf.as_mut_ptr(),
            uid_buf.len(),
            &mut uid_len,
            &mut generation,
        )
    };
    assert_eq!(rc, NvModStatus::Ok as i32);
    assert!(wasm_len > 0);
    assert!(assets_len > 0);
    let assets_dir = std::str::from_utf8(&assets_buf[..assets_len]).unwrap();

    // Activate resolved assets directory into `AssetSourceChain::global()`.
    // SAFETY: Valid UTF-8 pointer/length.
    let act_rc = unsafe { nv_updater_activate_boot_assets(assets_dir.as_ptr(), assets_dir.len()) };
    assert_eq!(act_rc, NvModStatus::Ok as i32);
    let loaded = AssetSourceChain::global()
        .load("asset://boot/hello.txt")
        .expect("OTA boot asset registered in global chain")
        .expect("asset readable");
    assert_eq!(&*loaded.bytes, b"ota-boot-asset");

    // Non-existent assets dir returns NotFound.
    let bogus = "/nonexistent/nv_updater_missing_assets_dir";
    // SAFETY: Valid UTF-8 pointer/length.
    let missing_rc = unsafe { nv_updater_activate_boot_assets(bogus.as_ptr(), bogus.len()) };
    assert_eq!(missing_rc, NvModStatus::NotFound as i32);

    // Empty slice unregisters the OTA boot asset source cleanly.
    // SAFETY: Zero length with null pointer is valid per C-ABI contract.
    let clear_rc = unsafe { nv_updater_activate_boot_assets(core::ptr::null(), 0) };
    assert_eq!(clear_rc, NvModStatus::Ok as i32);
    assert!(AssetSourceChain::global().load("asset://boot/hello.txt").is_none());
}
