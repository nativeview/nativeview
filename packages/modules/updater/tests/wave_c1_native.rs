//! Wave C1 native hardening tests:
//! - P0-1: `PayloadFormat`, `materialize_native_payload` (`TarZst`, `Zip`, `RawBinary`,
//!   `AppImage`, archive magic rejection, path/symlink traversal rejection, installer-only
//!   rejection), `resolve_installed_target_with`, Linux ELF preflight, and `encode_nvdelta`.
//! - P0-3: Full recovery lifecycle in `DesktopSwapApplier` (unresolved pending swap rejection,
//!   `ApplyMode::Immediate` watchdog/launch/exit rollback) + independent OTA & native
//!   `mark_healthy_sync`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use nativeview_updater::crypto::sha256_hex_bytes;
use nativeview_updater::error::UpdaterError;
use nativeview_updater::factory::resolve_installed_target_with;
use nativeview_updater::native::delta::{MAX_DELTA_TARGET_BYTES, apply_delta, encode_nvdelta};
use nativeview_updater::native::materialize::{
    detect_archive_magic, materialize_native_payload, validate_raw_executable_file,
};
use nativeview_updater::native::swap::{
    DesktopSwapper, NoopSwapVerifier, OsSwapVerifier, SwapTargetKind, SwapVerifier,
};
use nativeview_updater::native::verify::verify_linux_executable_file;
use nativeview_updater::ota::slots::{OtaSlotManager, SlotId};
use nativeview_updater::{
    ApplyMode, DesktopSwapApplier, DirectUpdaterEngine, OtaSlotApplier, PayloadFormat,
    StagedPayload, UpdateApplier, UpdateKind, UpdatePhase, UpdaterRouter,
};

fn valid_wasm(tag: u8) -> Vec<u8> {
    vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, tag]
}

fn build_tar_bytes(entries: &[(&str, u8, &[u8], &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    for &(name, typeflag, data, linkname) in entries {
        let mut hdr = [0u8; 512];
        hdr[..name.len()].copy_from_slice(name.as_bytes());
        hdr[100..108].copy_from_slice(b"0000755\0");
        hdr[108..116].copy_from_slice(b"0000000\0");
        hdr[116..124].copy_from_slice(b"0000000\0");
        let size_oct = format!("{:011o}\0", data.len());
        hdr[124..136].copy_from_slice(size_oct.as_bytes());
        hdr[136..148].copy_from_slice(b"00000000000\0");
        hdr[148..156].fill(b' ');
        hdr[156] = typeflag;
        hdr[157..157 + linkname.len()].copy_from_slice(linkname.as_bytes());
        hdr[257..263].copy_from_slice(b"ustar\0");
        hdr[263..265].copy_from_slice(b"00");
        let sum: u32 = hdr.iter().map(|&b| u32::from(b)).sum();
        let sum_oct = format!("{sum:06o}\0 ");
        hdr[148..156].copy_from_slice(sum_oct.as_bytes());
        out.extend_from_slice(&hdr);
        out.extend_from_slice(data);
        let pad = (512 - (data.len() % 512)) % 512;
        out.resize(out.len() + pad, 0);
    }
    out.resize(out.len() + 1024, 0);
    out
}

fn build_tar_zst(entries: &[(&str, u8, &[u8], &str)]) -> Vec<u8> {
    let tar = build_tar_bytes(entries);
    zstd::stream::encode_all(tar.as_slice(), 3).expect("zstd encode tar")
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn build_stored_zip(entries: &[(&str, &[u8], u16)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut cd = Vec::new();
    for &(name, data, unix_mode) in entries {
        let off = out.len() as u32;
        let c = crc32(data);
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&c.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        cd.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        cd.extend_from_slice(&((3u16 << 8) | 20u16).to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&c.to_le_bytes());
        cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&(u32::from(unix_mode) << 16).to_le_bytes());
        cd.extend_from_slice(&off.to_le_bytes());
        cd.extend_from_slice(name.as_bytes());
    }
    let cd_off = out.len() as u32;
    let cd_size = cd.len() as u32;
    out.extend_from_slice(&cd);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[test]
fn p0_1_materialize_extracts_tar_zst_and_zip_rejects_archives_as_raw_and_blocks_traversal() {
    let tmp = tempfile::tempdir().unwrap();

    let tar_zst_app = build_tar_zst(&[
        ("Demo.app/Contents/Info.plist", b'0', b"<plist/>", ""),
        ("Demo.app/Contents/MacOS/Demo", b'0', &[0xCF, 0xFA, 0xED, 0xFE, 0, 0, 0, 0], ""),
    ]);
    let tz_path = tmp.path().join("demo.tar.zst");
    fs::write(&tz_path, &tar_zst_app).unwrap();
    let mat_app = materialize_native_payload(
        &tz_path,
        PayloadFormat::TarZst,
        &tmp.path().join("w1"),
        Some(SwapTargetKind::MacOsAppBundle),
    )
    .unwrap();
    assert_eq!(mat_app.path.file_name().unwrap(), "Demo.app");
    assert!(mat_app.path.join("Contents/MacOS/Demo").is_file());

    assert_eq!(detect_archive_magic(&tar_zst_app), Some("zstd archive"));
    assert!(materialize_native_payload(&tz_path, PayloadFormat::RawBinary, &tmp.path().join("w2"), None).is_err());
    assert!(materialize_native_payload(&tz_path, PayloadFormat::AppImage, &tmp.path().join("w3"), None).is_err());

    let gz_path = tmp.path().join("bad.gz");
    fs::write(&gz_path, [0x1F, 0x8B, 0x08, 0x00, 0x00]).unwrap();
    assert!(validate_raw_executable_file(&gz_path).is_err());
    assert!(verify_linux_executable_file(&gz_path).is_err());

    let elf_path = tmp.path().join("good_elf");
    fs::write(&elf_path, b"\x7fELF\x02\x01\x01\x00payload").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&elf_path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert!(validate_raw_executable_file(&elf_path).is_ok());
    assert!(verify_linux_executable_file(&elf_path).is_ok());

    let sh_path = tmp.path().join("good_script");
    fs::write(&sh_path, b"#!/bin/sh\necho hi\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&sh_path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert!(verify_linux_executable_file(&sh_path).is_ok());
    assert!(OsSwapVerifier.verify_bundle(&sh_path, SwapTargetKind::LinuxAppImage).is_ok());
    assert!(OsSwapVerifier.verify_bundle(&tz_path, SwapTargetKind::LinuxAppImage).is_err());

    let evil_tar_path = tmp.path().join("evil_traversal.tar.zst");
    fs::write(&evil_tar_path, build_tar_zst(&[("../escape.bin", b'0', b"pwn", "")])).unwrap();
    assert!(materialize_native_payload(&evil_tar_path, PayloadFormat::TarZst, &tmp.path().join("w4"), None).is_err());

    let evil_sym_path = tmp.path().join("evil_sym.tar.zst");
    fs::write(&evil_sym_path, build_tar_zst(&[("dir/link", b'2', b"", "../../etc/passwd")])).unwrap();
    assert!(materialize_native_payload(&evil_sym_path, PayloadFormat::TarZst, &tmp.path().join("w5"), None).is_err());

    let good_zip = build_stored_zip(&[
        ("App/demo.exe", b"MZ\x90\x00windows-pe", 0o100755),
        ("App/helper.dll", b"MZ\x90\x00dll", 0o100644),
    ]);
    let zip_path = tmp.path().join("win.zip");
    fs::write(&zip_path, &good_zip).unwrap();
    let mat_zip = materialize_native_payload(
        &zip_path,
        PayloadFormat::Zip,
        &tmp.path().join("w6"),
        Some(SwapTargetKind::WindowsStagedDir),
    )
    .unwrap();
    assert!(mat_zip.path.join("demo.exe").is_file());
    assert!(mat_zip.path.join("helper.dll").is_file());

    let evil_zip = tmp.path().join("evil.zip");
    fs::write(&evil_zip, build_stored_zip(&[("../evil.exe", b"MZ", 0o100755)])).unwrap();
    assert!(materialize_native_payload(&evil_zip, PayloadFormat::Zip, &tmp.path().join("w7"), None).is_err());

    let sym_zip = tmp.path().join("sym.zip");
    fs::write(&sym_zip, build_stored_zip(&[("link", b"/etc/passwd", 0o120777)])).unwrap();
    assert!(materialize_native_payload(&sym_zip, PayloadFormat::Zip, &tmp.path().join("w8"), None).is_err());

    for fmt in [
        PayloadFormat::Dmg,
        PayloadFormat::Pkg,
        PayloadFormat::Msix,
        PayloadFormat::Deb,
        PayloadFormat::Rpm,
        PayloadFormat::ExeInstaller,
    ] {
        assert!(fmt.is_installer_only());
        assert!(matches!(
            materialize_native_payload(&elf_path, fmt, &tmp.path().join("w9"), None),
            Err(UpdaterError::Unsupported(_))
        ));
    }

    let (mac_p, mac_k) = resolve_installed_target_with(
        None,
        Some(Path::new("/Applications/Studio.app/Contents/MacOS/Studio")),
        None,
    )
    .unwrap();
    assert_eq!(mac_p, PathBuf::from("/Applications/Studio.app"));
    assert_eq!(mac_k, SwapTargetKind::MacOsAppBundle);

    let (bin_p, bin_k) = resolve_installed_target_with(
        None,
        Some(Path::new("/usr/local/bin/studio")),
        None,
    )
    .unwrap();
    assert_eq!(bin_p, PathBuf::from("/usr/local/bin/studio"));
    assert_eq!(bin_k, SwapTargetKind::SingleBinary);

    let d = encode_nvdelta(b"base-bytes-0001", b"target-bytes-0002", 3).unwrap();
    assert_eq!(apply_delta(b"base-bytes-0001", &d).unwrap(), b"target-bytes-0002");
    assert_eq!(MAX_DELTA_TARGET_BYTES, 512 * 1024 * 1024);
}

#[test]
fn p0_3_desktop_swap_applier_recovery_lifecycle_and_independent_ota_plus_native_mark_healthy() {
    let tmp = tempfile::tempdir().unwrap();
    let live_bin = tmp.path().join("app.bin");
    let stage_v2 = tmp.path().join("app_v2.bin");
    let stage_v3 = tmp.path().join("app_v3.bin");
    let mut v1 = b"\x7fELF-v1".to_vec();
    v1.resize(64, 1);
    let mut v2 = b"\x7fELF-v2".to_vec();
    v2.resize(64, 2);
    let mut v3 = b"\x7fELF-v3".to_vec();
    v3.resize(64, 3);
    fs::write(&live_bin, &v1).unwrap();
    fs::write(&stage_v2, &v2).unwrap();
    fs::write(&stage_v3, &v3).unwrap();

    let swapper = DesktopSwapper::new(tmp.path().join("swap"), Box::new(NoopSwapVerifier));
    let applier_fail = DesktopSwapApplier::new(
        swapper,
        &live_bin,
        SwapTargetKind::SingleBinary,
        "1.0.0",
    )
    .with_launcher(Arc::new(|_, _, _| Ok(99)));

    let staged2 = StagedPayload {
        update_id: "nat-2".into(),
        kind: UpdateKind::NativeFull,
        format: PayloadFormat::RawBinary,
        version: "2.0.0".into(),
        sequence: 2,
        staged_path: stage_v2.clone(),
        sha256_hex: sha256_hex_bytes(&v2),
        used_delta: false,
        metadata_json: None,
    };
    let out_rb = applier_fail.apply(&staged2, ApplyMode::Immediate).unwrap();
    assert_eq!(out_rb.phase, UpdatePhase::RolledBack);
    assert_eq!(fs::read(&live_bin).unwrap(), v1);

    fs::write(&stage_v2, &v2).unwrap();
    let out_restart = applier_fail.apply(&staged2, ApplyMode::OnNextRestart).unwrap();
    assert_eq!(out_restart.phase, UpdatePhase::RestartRequired);
    let staged3 = StagedPayload {
        update_id: "nat-3".into(),
        kind: UpdateKind::NativeFull,
        format: PayloadFormat::RawBinary,
        version: "3.0.0".into(),
        sequence: 3,
        staged_path: stage_v3,
        sha256_hex: sha256_hex_bytes(&v3),
        used_delta: false,
        metadata_json: None,
    };
    assert!(matches!(
        applier_fail.apply(&staged3, ApplyMode::OnNextRestart),
        Err(UpdaterError::StateError(_))
    ));
    assert!(PathBuf::from(format!("{}.nv_backup", live_bin.display())).is_file());

    let mut ota_mgr = OtaSlotManager::open(tmp.path().join("ota"), "1.0.0", "fp-both").unwrap();
    let wasm = valid_wasm(7);
    let wsha = sha256_hex_bytes(&wasm);
    ota_mgr
        .stage_and_activate("ota-both", "1.1.0", 1, &wasm, &wsha, &[])
        .unwrap();
    ota_mgr.resolve_boot_and_bind_process().unwrap();
    let shared_ota = Arc::new(Mutex::new(ota_mgr));

    let swapper_confirm = DesktopSwapper::new(tmp.path().join("swap"), Box::new(NoopSwapVerifier));
    let desktop_applier = Arc::new(DesktopSwapApplier::new(
        swapper_confirm,
        &live_bin,
        SwapTargetKind::SingleBinary,
        "2.0.0",
    ));
    // Old v1 process (not yet reconciled as booted replacement) MUST NOT confirm v2!
    assert!(matches!(
        desktop_applier.confirm_healthy(),
        Err(UpdaterError::StateError(_))
    ));
    // Simulate newly booted v2 process reconciling startup: transitions to AwaitingHealth (NO rollback!).
    let rec = desktop_applier.reconcile_startup_for_exe(Some(&live_bin)).unwrap();
    assert!(matches!(
        rec,
        nativeview_updater::native::SwapReconcileResult::AwaitingHealth { .. }
    ));

    let router = Arc::new(
        UpdaterRouter::builder()
            .with_applier(Arc::new(OtaSlotApplier::new(Arc::clone(&shared_ota))))
            .with_applier(Arc::clone(&desktop_applier) as Arc<dyn UpdateApplier>)
            .build(),
    );
    let engine = DirectUpdaterEngine::new(router, tmp.path().join("stage"), "2.0.0")
        .with_shared_ota_slot_manager(Arc::clone(&shared_ota));

    let confirmed = engine.mark_healthy_sync().unwrap();
    assert!(confirmed.healthy);
    assert_eq!(shared_ota.lock().unwrap().state().active_slot, Some(SlotId::A));
    assert_eq!(shared_ota.lock().unwrap().state().pending_slot, None);
    assert!(desktop_applier.swapper().read_pending().unwrap().is_none());
    assert!(!PathBuf::from(format!("{}.nv_backup", live_bin.display())).exists());
}
