//! Unix unit tests for [`super::StagedDylib`], [`super::InPlaceClaim`], and private staging dirs.

use super::super::in_place::{
    ContentCheck, INLINE_HASH_MAX_BYTES, InPlaceClaim, hash_sampled_file,
    is_macos_app_bundle_frameworks_path,
};
use super::{
    LoaderError, StagedDylib, open_private_dir, stage_private_copy, stage_private_copy_io_fallback,
    staging_dir_in,
};
use std::os::unix::fs::{MetadataExt, PermissionsExt};

#[test]
fn copies_stage_in_a_per_user_private_dir_with_0600_mode() {
    let root = scratch("root");
    std::fs::create_dir(&root).expect("test fs op");
    let src = root.join("libapp.so");
    std::fs::write(&src, b"code").expect("test fs op");
    let copy = stage_private_copy(&root, &src, "mods", "g1").expect("stage");
    let dir = staging_dir_in(&root, "mods");
    // SAFETY: `geteuid` has no preconditions.
    assert_eq!(dir, root.join(format!("mods-{}", unsafe { libc::geteuid() })));
    assert_eq!(copy.parent(), Some(dir.as_path()));
    assert_eq!(std::fs::read(&copy).expect("test fs op"), b"code");
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&copy), 0o600, "staged copy created 0o600 via openat");
    std::fs::remove_dir_all(&root).expect("test fs op");
}

#[test]
fn in_place_claim_allows_unchanged_reopens_and_rejects_modified_reloads() {
    let dir = scratch("claim");
    std::fs::create_dir(&dir).expect("test fs op");
    let (file, alias, atomic_tmp, replacement) = (
        dir.join("libapp.so"),
        dir.join("libapp-alias.so"),
        dir.join("libapp.so.tmp"),
        dir.join("libapp-v2.so"),
    );
    std::fs::write(&file, b"bundle-v1").expect("test fs op");
    std::fs::hard_link(&file, &alias).expect("test fs op");

    // (a) Unchanged bundle re-opens succeed both concurrently (multi-surface) and after drop
    //     (Activity recreation / detachApp -> attachApp), including through hard-link aliases.
    let mut first = InPlaceClaim::new(&file).expect("initial in-place claim");
    let mut concurrent = InPlaceClaim::new(&file).expect("concurrent unchanged claim");
    first.seal();
    let mut concurrent_alias = InPlaceClaim::new(&alias).expect("unchanged hard-link alias");
    concurrent.seal();
    concurrent_alias.seal();
    drop(first);
    drop(concurrent);
    drop(concurrent_alias);

    let mut after_drop = InPlaceClaim::new(&file).expect("re-open unchanged file after drop");
    after_drop.seal();
    drop(after_drop);

    // (b) Modifying the in-place file on disk (same inode, changed bytes — even same length)
    //     fails with `AlreadyLoadedInPlace` on both the original path and its hard-link alias.
    std::fs::write(&file, b"bundle-v2").expect("test fs op");
    for again in [&file, &alias] {
        assert!(
            matches!(InPlaceClaim::new(again), Err(LoaderError::AlreadyLoadedInPlace(_))),
            "modified inode must be rejected after sealed load"
        );
    }

    // Atomic rename replacement at the same canonical path (new inode, changed bytes) is also
    // rejected because `dlopen` caches mapped images by path / install name.
    std::fs::write(&atomic_tmp, b"bundle-v3-longer").expect("test fs op");
    std::fs::rename(&atomic_tmp, &file).expect("test fs op");
    assert!(
        matches!(InPlaceClaim::new(&file), Err(LoaderError::AlreadyLoadedInPlace(_))),
        "atomic replacement with changed bytes at same canonical path must be rejected"
    );

    // A freshly created versioned file (distinct inode & canonical path) still loads cleanly.
    std::fs::write(&replacement, b"bundle-v3-longer").expect("test fs op");
    let mut fresh = InPlaceClaim::new(&replacement).expect("distinct versioned file loads");
    fresh.seal();
    drop(fresh);
    std::fs::remove_dir_all(&dir).expect("test fs op");
}

#[test]
fn in_place_claim_rolls_back_on_failed_library_load() {
    let dir = scratch("claim-rollback");
    std::fs::create_dir(&dir).expect("test fs op");
    let file = dir.join("libbroken.so");
    std::fs::write(&file, b"not-a-valid-dylib-v1").expect("test fs op");

    // Unsealed claim rolls back on drop so modified bytes can subsequently be claimed.
    let unsealed = InPlaceClaim::new(&file).expect("unsealed claim");
    drop(unsealed);
    std::fs::write(&file, b"not-a-valid-dylib-v2").expect("test fs op");
    let unsealed2 = InPlaceClaim::new(&file).expect("retry after unsealed rollback");
    drop(unsealed2);

    // Real `StagedDylib::load_with_root(..., None, ...)` failing inside `Library::new` must
    // roll back its `InPlaceClaim` cleanly so a subsequent load of new bytes at the same path
    // is NOT rejected with `AlreadyLoadedInPlace`.
    assert!(matches!(
        StagedDylib::load_with_root(&file, None, "mods", "g1"),
        Err(LoaderError::Load(_))
    ));
    std::fs::write(&file, b"still-not-a-dylib-but-different-bytes").expect("test fs op");
    let mut retry = InPlaceClaim::new(&file).expect("failed Library::new rolled back claim");
    retry.seal();
    drop(retry);
    std::fs::remove_dir_all(&dir).expect("test fs op");
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("nv-loader-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&dir);
    dir
}

fn mode(path: &std::path::Path) -> u32 {
    std::fs::symlink_metadata(path).expect("test fs op").permissions().mode() & 0o777
}

#[test]
fn staging_dir_is_created_private() {
    let dir = scratch("fresh");
    drop(open_private_dir(&dir).expect("create"));
    assert_eq!(mode(&dir), 0o700);
    drop(open_private_dir(&dir).expect("reuse"));
    std::fs::remove_dir_all(&dir).expect("test fs op");
}

#[test]
fn an_own_shared_staging_dir_is_tightened_via_fchmod() {
    let dir = scratch("loose");
    std::fs::create_dir(&dir).expect("test fs op");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).expect("test fs op");
    drop(open_private_dir(&dir).expect("own dir"));
    assert_eq!(mode(&dir), 0o700, "group / other access removed via fchmod");
    std::fs::remove_dir_all(&dir).expect("test fs op");
}

#[test]
fn symlinked_or_file_staging_paths_are_rejected() {
    let target = scratch("target");
    std::fs::create_dir(&target).expect("test fs op");
    let link = scratch("link");
    std::os::unix::fs::symlink(&target, &link).expect("test fs op");
    assert!(open_private_dir(&link).is_err(), "a symlink is never followed");
    std::fs::remove_file(&link).expect("test fs op");
    std::fs::write(&link, b"x").expect("test fs op");
    assert!(open_private_dir(&link).is_err(), "a file is not a directory");
    std::fs::remove_file(&link).expect("test fs op");
    std::fs::remove_dir_all(&target).expect("test fs op");
}

#[test]
fn in_place_symlink_repoint_loads_new_target_via_canonical_path() {
    let dir = scratch("symlink");
    std::fs::create_dir(&dir).expect("test fs op");
    let build = |name: &str, tag: usize| {
        let (src, out) = (
            dir.join(format!("{name}.rs")),
            dir.join(format!("lib{name}.{}", std::env::consts::DLL_EXTENSION)),
        );
        let code = format!(
            "#[unsafe(no_mangle)] pub extern \"C\" fn nv_get_interface(_: u32) -> *const core::ffi::c_void {{ {tag} as *const _ }}"
        );
        std::fs::write(&src, code).expect("test fs op");
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
        let args = ["--crate-type=cdylib", "--edition=2024", "-C", "opt-level=0", "-o"];
        assert!(
            std::process::Command::new(rustc)
                .args(args)
                .arg(&out)
                .arg(&src)
                .status()
                .expect("rustc")
                .success()
        );
        out
    };
    let (v1, v2, link) = (build("sym_v1", 1), build("sym_v2", 2), dir.join("current.so"));
    std::os::unix::fs::symlink(&v1, &link).expect("test fs op");
    let d1 = StagedDylib::load_with_root(&link, None, "mods", "g1").expect("load v1 via symlink");
    assert_eq!(d1.loaded_copy_path(), std::fs::canonicalize(&v1).expect("canon v1"));
    // SAFETY: Test fixture returns its integer tag without dereferencing.
    assert_eq!(unsafe { (d1.get_interface())(nativeview_abi::InterfaceId(0)) as usize }, 1);
    std::fs::remove_file(&link).expect("test fs op");
    std::os::unix::fs::symlink(&v2, &link).expect("test fs op");
    let d2 = StagedDylib::load_with_root(&link, None, "mods", "g2")
        .expect("load v2 via repointed symlink");
    assert_eq!(d2.loaded_copy_path(), std::fs::canonicalize(&v2).expect("canon v2"));
    // SAFETY: Test fixture returns its integer tag without dereferencing.
    assert_eq!(unsafe { (d2.get_interface())(nativeview_abi::InterfaceId(0)) as usize }, 2);
    drop((d1, d2));
    std::fs::write(&v1, b"overwritten-v1").expect("test fs op");
    assert!(matches!(
        StagedDylib::load_with_root(&v1, None, "mods", "g3"),
        Err(LoaderError::AlreadyLoadedInPlace(_))
    ));
    std::fs::remove_dir_all(&dir).expect("test fs op");
}

#[test]
fn detects_macos_app_bundle_frameworks_dylib_paths() {
    use std::path::Path;

    assert!(is_macos_app_bundle_frameworks_path(Path::new(
        "/Applications/MyApp.app/Contents/Frameworks/libnv_app.dylib"
    )));
    assert!(is_macos_app_bundle_frameworks_path(Path::new(
        "/Applications/MyApp.app/Contents/MacOS/../Frameworks/libnv_app.dylib"
    )));
    assert!(is_macos_app_bundle_frameworks_path(Path::new(
        "/tmp/Demo.APP/Contents/Frameworks/nested/libnv_app.dylib"
    )));

    assert!(!is_macos_app_bundle_frameworks_path(Path::new(
        "target/debug/libfoo.dylib"
    )));
    assert!(!is_macos_app_bundle_frameworks_path(Path::new(
        "/Applications/.app/Contents/Frameworks/libnv_app.dylib"
    )));
    assert!(!is_macos_app_bundle_frameworks_path(Path::new(
        "/Applications/MyApp.app/Contents/MacOS/libnv_app.dylib"
    )));
    assert!(!is_macos_app_bundle_frameworks_path(Path::new(
        "/Applications/MyApp.app/Contents/Frameworks"
    )));
    assert!(!is_macos_app_bundle_frameworks_path(Path::new(
        "/Applications/MyApp.app/Contents/Frameworks/../MacOS/libnv_app.dylib"
    )));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_app_bundle_frameworks_dylib_loads_in_place_while_dev_dylib_stages_copy() {
    let dir = scratch("app-bundle");
    let fw_dir = dir.join("Demo.app").join("Contents").join("Frameworks");
    let dev_dir = dir.join("target").join("debug");
    std::fs::create_dir_all(&fw_dir).expect("test fs op");
    std::fs::create_dir_all(&dev_dir).expect("test fs op");

    let build = |out_dir: &std::path::Path, name: &str, tag: usize| {
        let src = dir.join(format!("{name}.rs"));
        let out = out_dir.join(format!("lib{name}.dylib"));
        let code = format!(
            "#[unsafe(no_mangle)] pub extern \"C\" fn nv_get_interface(_: u32) -> *const core::ffi::c_void {{ {tag} as *const _ }}"
        );
        std::fs::write(&src, code).expect("test fs op");
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
        assert!(
            std::process::Command::new(rustc)
                .args(["--crate-type=cdylib", "--edition=2024", "-C", "opt-level=0", "-o"])
                .arg(&out)
                .arg(&src)
                .status()
                .expect("rustc")
                .success()
        );
        out
    };

    let bundled = build(&fw_dir, "nv_app", 77);
    let dev = build(&dev_dir, "dev_app", 88);

    let d_bundled = StagedDylib::load(&bundled, "mods", "g1").expect("load bundled in-place");
    assert_eq!(d_bundled.loaded_copy_path(), std::fs::canonicalize(&bundled).expect("canon"));
    // SAFETY: Test fixture returns its integer tag without dereferencing.
    assert_eq!(unsafe { (d_bundled.get_interface())(nativeview_abi::InterfaceId(0)) as usize }, 77);

    let d_dev = StagedDylib::load(&dev, "mods", "g1").expect("load dev staged copy");
    assert_ne!(d_dev.loaded_copy_path(), std::fs::canonicalize(&dev).expect("canon"));
    // SAFETY: Test fixture returns its integer tag without dereferencing.
    assert_eq!(unsafe { (d_dev.get_interface())(nativeview_abi::InterfaceId(0)) as usize }, 88);

    // Symlink inside `.app/Contents/Frameworks/` pointing outside to a dev dylib must still stage
    // a private copy (canonical target is outside the bundle).
    let link_in_bundle = fw_dir.join("libdev_link.dylib");
    std::os::unix::fs::symlink(&dev, &link_in_bundle).expect("test fs op");
    let d_link = StagedDylib::load(&link_in_bundle, "mods", "g1").expect("load symlinked dev");
    assert_ne!(d_link.loaded_copy_path(), std::fs::canonicalize(&dev).expect("canon"));
    // SAFETY: Test fixture returns its integer tag without dereferencing.
    assert_eq!(unsafe { (d_link.get_interface())(nativeview_abi::InterfaceId(0)) as usize }, 88);

    // Explicit `NV_MODULE_STAGE_DIR` override forces private-copy staging even for a bundled dylib.
    let custom_stage = dir.join("custom-stage");
    std::fs::create_dir_all(&custom_stage).expect("test fs op");
    let strategy = super::resolve_load_strategy(&bundled, Some(custom_stage.as_os_str()));
    let d_override = StagedDylib::load_with_strategy(&bundled, "nv_get_interface", strategy, "mods", "g2")
        .expect("load bundled with stage-dir override");
    assert!(
        d_override.loaded_copy_path().starts_with(&custom_stage),
        "expected staged copy under {}, got {}",
        custom_stage.display(),
        d_override.loaded_copy_path().display()
    );
    // SAFETY: Test fixture returns its integer tag without dereferencing.
    assert_eq!(unsafe { (d_override.get_interface())(nativeview_abi::InterfaceId(0)) as usize }, 77);

    drop((d_bundled, d_dev, d_link, d_override));
    std::fs::remove_dir_all(&dir).expect("test fs op");
}

#[test]
fn valid_nv_interface_symbol_rejects_arbitrary_and_nul_names() {
    assert!(super::is_valid_nv_interface_symbol("nv_get_interface"));
    assert!(super::is_valid_nv_interface_symbol("nv_get_interface_demo"));
    assert!(super::is_valid_nv_interface_symbol("nv_get_interface_Card_2"));
    assert!(!super::is_valid_nv_interface_symbol(""));
    assert!(!super::is_valid_nv_interface_symbol("nv_get_interface_"));
    assert!(!super::is_valid_nv_interface_symbol("exit"));
    assert!(!super::is_valid_nv_interface_symbol("nv_get_interface-demo"));
    assert!(!super::is_valid_nv_interface_symbol("nv_get_interface_a\0b"));
    assert!(!super::is_valid_nv_interface_symbol("nv_get_interface\0"));
}

#[cfg(target_os = "macos")]
#[test]
fn in_place_claim_immutable_bundle_skips_hashing_and_detects_modifications() {
    let dir = scratch("bundle-claim");
    let fw_dir = dir.join("ColdStart.app").join("Contents").join("Frameworks");
    std::fs::create_dir_all(&fw_dir).expect("test fs op");
    let bundled = fw_dir.join("libnv_app.dylib");
    let atomic_tmp = fw_dir.join("libnv_app.dylib.tmp");
    std::fs::write(&bundled, vec![0x42u8; 128 * 1024]).expect("test fs op");

    // Cold-start claim on a macOS `.app/Contents/Frameworks/` dylib skips file reading/hashing.
    let mut first = InPlaceClaim::new(&bundled).expect("cold bundle claim");
    assert_eq!(first.content_check(), ContentCheck::MetadataOnly);
    let mut concurrent = InPlaceClaim::new(&bundled).expect("concurrent unchanged bundle claim");
    assert_eq!(concurrent.content_check(), ContentCheck::MetadataOnly);
    first.seal();
    concurrent.seal();
    drop((first, concurrent));

    // Unchanged reopen after drop succeeds with zero file reads.
    let mut reopen = InPlaceClaim::new(&bundled).expect("unchanged bundle reopen");
    assert_eq!(reopen.content_check(), ContentCheck::MetadataOnly);
    reopen.seal();
    drop(reopen);

    // In-place overwrite (same inode, same length) updates APFS nanosecond mtime/ctime and fails.
    std::fs::write(&bundled, vec![0x99u8; 128 * 1024]).expect("test fs op");
    assert!(
        matches!(InPlaceClaim::new(&bundled), Err(LoaderError::AlreadyLoadedInPlace(_))),
        "modified bundle inode must be rejected"
    );

    // Atomic rename replacement (new inode at same canonical path) is also rejected.
    std::fs::write(&atomic_tmp, vec![0x42u8; 128 * 1024]).expect("test fs op");
    std::fs::rename(&atomic_tmp, &bundled).expect("test fs op");
    assert!(
        matches!(InPlaceClaim::new(&bundled), Err(LoaderError::AlreadyLoadedInPlace(_))),
        "new inode replacing sealed bundle path must be rejected"
    );

    std::fs::remove_dir_all(&dir).expect("test fs op");
}

#[test]
fn in_place_claim_large_non_bundle_uses_sampled_check_and_detects_head_mid_tail_edits() {
    let dir = scratch("sampled-claim");
    std::fs::create_dir(&dir).expect("test fs op");
    let file = dir.join("liblarge.so");
    let alias = dir.join("liblarge-alias.so");
    let atomic_tmp = dir.join("liblarge.so.tmp");

    let size = (INLINE_HASH_MAX_BYTES as usize) * 2; // 128 KiB (> 64 KiB threshold)
    let mut bytes = vec![0x11u8; size];
    std::fs::write(&file, &bytes).expect("test fs op");
    std::fs::hard_link(&file, &alias).expect("test fs op");

    let mut first = InPlaceClaim::new(&file).expect("initial sampled claim");
    assert!(
        matches!(first.content_check(), ContentCheck::Sampled { len, .. } if len == size as u64),
        "large non-bundle file must use sampled content check"
    );
    let mut alias_claim = InPlaceClaim::new(&alias).expect("unchanged hard-link alias");
    assert_eq!(first.content_check(), alias_claim.content_check());
    first.seal();
    alias_claim.seal();
    drop((first, alias_claim));

    // Verify sampled hash directly detects 1-byte edits in head, middle, and tail windows.
    let base_hash = {
        let mut f = std::fs::File::open(&file).expect("open");
        hash_sampled_file(&mut f, size as u64).expect("base sample")
    };
    for edit_offset in [0usize, size / 2, size - 1] {
        let probe = dir.join(format!("probe_{edit_offset}.so"));
        let mut edited = bytes.clone();
        edited[edit_offset] ^= 0xFF;
        std::fs::write(&probe, &edited).expect("write probe");
        let mut f = std::fs::File::open(&probe).expect("open probe");
        let h = hash_sampled_file(&mut f, size as u64).expect("sample probe");
        assert_ne!(h, base_hash, "sampled hash must detect edit at offset {edit_offset}");
    }

    // In-place same-length edit on sealed large file must fail on both path and hard-link alias.
    bytes[size / 2] ^= 0x55;
    std::fs::write(&file, &bytes).expect("overwrite");
    for again in [&file, &alias] {
        assert!(
            matches!(InPlaceClaim::new(again), Err(LoaderError::AlreadyLoadedInPlace(_))),
            "modified large inode must be rejected"
        );
    }

    // Atomic replacement (new inode) at the same path must be rejected even with identical length.
    std::fs::write(&atomic_tmp, vec![0x11u8; size]).expect("write tmp");
    std::fs::rename(&atomic_tmp, &file).expect("rename");
    assert!(
        matches!(InPlaceClaim::new(&file), Err(LoaderError::AlreadyLoadedInPlace(_))),
        "atomic replacement of large file with new inode must be rejected"
    );

    std::fs::remove_dir_all(&dir).expect("test fs op");
}

#[test]
fn stage_private_copy_io_fallback_produces_0600_private_copy() {
    let root = scratch("io-fallback");
    std::fs::create_dir(&root).expect("test fs op");
    let src = root.join("libfallback.dylib");
    let payload = vec![0xABu8; 256 * 1024];
    std::fs::write(&src, &payload).expect("test fs op");

    let copy = stage_private_copy_io_fallback(&root, &src, "mods", "fb").expect("fallback stage");
    assert_eq!(mode(&copy), 0o600);
    assert_ne!(
        std::fs::metadata(&copy).expect("copy meta").ino(),
        std::fs::metadata(&src).expect("src meta").ino(),
        "staged copy must have a distinct inode"
    );
    assert_eq!(std::fs::read(&copy).expect("read copy"), payload);
    std::fs::remove_dir_all(&root).expect("test fs op");
}

#[cfg(target_os = "macos")]
#[test]
fn macos_stage_private_copy_uses_cow_clonefile_with_0600_distinct_inode_and_real_dlopen() {
    use super::{CloneOutcome, try_clonefile_into_dir_with_seq};

    let root = scratch("macos-clonefile");
    std::fs::create_dir(&root).expect("test fs op");

    let build_cdylib = |out: &std::path::Path, tag: usize| {
        let src = root.join(format!("mod_{tag}.rs"));
        let code = format!(
            "#[unsafe(no_mangle)] pub extern \"C\" fn nv_get_interface(_: u32) -> *const core::ffi::c_void {{ {tag} as *const _ }}"
        );
        std::fs::write(&src, code).expect("write src");
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
        assert!(
            std::process::Command::new(rustc)
                .args(["--crate-type=cdylib", "--edition=2024", "-C", "opt-level=0", "-o"])
                .arg(out)
                .arg(&src)
                .status()
                .expect("rustc")
                .success()
        );
    };

    let dylib = root.join("libcow_app.dylib");
    build_cdylib(&dylib, 101);
    // Give source looser permissions (`0o755`) to verify `fchmodat` tightens the clone to `0o600`.
    std::fs::set_permissions(&dylib, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let src_bytes = std::fs::read(&dylib).expect("read v1");
    let src_ino = std::fs::metadata(&dylib).expect("src meta").ino();

    // Direct check that `fclonefileat` takes the APFS CoW path on macOS `$TMPDIR`.
    let stage_dir = staging_dir_in(&root, "cow");
    let dir_fd = open_private_dir(&stage_dir).expect("open private dir");
    let src_file = std::fs::File::open(&dylib).expect("open dylib");
    let mut seq = 1u64;
    let outcome = try_clonefile_into_dir_with_seq(
        &src_file,
        &dir_fd,
        &stage_dir,
        "libcow_app",
        "direct",
        "dylib",
        || {
            let s = seq;
            seq += 1;
            s
        },
    )
    .expect("clonefile");
    let cloned = match outcome {
        CloneOutcome::Cloned(path) => path,
        CloneOutcome::Fallback => panic!("expected APFS fclonefileat to succeed on macOS TMPDIR"),
    };
    assert_eq!(mode(&cloned), 0o600, "cloned copy must be tightened from 0o755 to 0o600");
    assert_ne!(
        std::fs::metadata(&cloned).expect("cloned meta").ino(),
        src_ino,
        "APFS clone must have a distinct inode"
    );
    assert_eq!(std::fs::read(&cloned).expect("read cloned"), src_bytes);

    // Load v1 via `StagedDylib::load_with_root` (staged copy), then overwrite `dylib` with v2
    // and verify: (a) the staged clone is isolated by CoW, and (b) loading v2 runs v2 code.
    let d1 = StagedDylib::load_with_root(&dylib, Some(&root), "cow", "g1").expect("load v1");
    assert_eq!(mode(d1.loaded_copy_path()), 0o600);
    // SAFETY: Test fixture returns its integer tag without dereferencing.
    assert_eq!(unsafe { (d1.get_interface())(nativeview_abi::InterfaceId(0)) as usize }, 101);

    build_cdylib(&dylib, 202);
    assert_eq!(
        std::fs::read(&cloned).expect("cow isolation"),
        src_bytes,
        "overwriting source must not mutate APFS CoW clone"
    );
    let d2 = StagedDylib::load_with_root(&dylib, Some(&root), "cow", "g2").expect("load v2");
    // SAFETY: Test fixture returns its integer tag without dereferencing.
    assert_eq!(unsafe { (d2.get_interface())(nativeview_abi::InterfaceId(0)) as usize }, 202);

    drop((d1, d2));
    std::fs::remove_dir_all(&root).expect("test fs op");
}

#[cfg(target_os = "macos")]
#[test]
fn macos_stage_private_copy_handles_symlinks_eexist_retries_and_rejects_directories() {
    use super::{CloneOutcome, try_clonefile_into_dir_with_seq};

    let root = scratch("macos-clone-edge");
    std::fs::create_dir(&root).expect("test fs op");
    let target = root.join("real.dylib");
    std::fs::write(&target, b"real-dylib-bytes").expect("write target");
    let link = root.join("link.dylib");
    std::os::unix::fs::symlink(&target, &link).expect("symlink");

    // Staging a symlinked source must produce a regular `0o600` file, never a cloned symlink.
    let copy = stage_private_copy(&root, &link, "edge", "sym").expect("stage symlink");
    let copy_lstat = std::fs::symlink_metadata(&copy).expect("lstat copy");
    assert!(copy_lstat.file_type().is_file(), "staged copy must be a regular file");
    assert!(!copy_lstat.file_type().is_symlink(), "staged copy must never be a symlink");
    assert_eq!(mode(&copy), 0o600);
    assert_eq!(std::fs::read(&copy).expect("read"), b"real-dylib-bytes");

    // EEXIST collision retry: pre-create seq 500, verify retry succeeds on seq 501 without
    // clobbering the pre-existing file.
    let stage_dir = staging_dir_in(&root, "edge");
    let dir_fd = open_private_dir(&stage_dir).expect("open dir");
    let colliding = stage_dir.join(format!("real_col_{}_500.dylib", std::process::id()));
    std::fs::write(&colliding, b"existing-do-not-clobber").expect("write colliding");
    let src_file = std::fs::File::open(&target).expect("open target");
    let mut next = 500u64;
    let outcome = try_clonefile_into_dir_with_seq(
        &src_file,
        &dir_fd,
        &stage_dir,
        "real",
        "col",
        "dylib",
        || {
            let s = next;
            next += 1;
            s
        },
    )
    .expect("clone retry");
    let retried = match outcome {
        CloneOutcome::Cloned(path) => path,
        CloneOutcome::Fallback => panic!("expected clonefile retry to succeed on APFS"),
    };
    assert_ne!(retried, colliding);
    assert_eq!(mode(&retried), 0o600);
    assert_eq!(std::fs::read(&colliding).expect("read colliding"), b"existing-do-not-clobber");
    assert_eq!(std::fs::read(&retried).expect("read retried"), b"real-dylib-bytes");

    // Passing a directory as `dylib_path` must NOT clone the directory and must return `Io`.
    let src_dir = root.join("not_a_file.dylib");
    std::fs::create_dir(&src_dir).expect("mkdir src_dir");
    let err = stage_private_copy(&root, &src_dir, "edge-dir", "g1");
    assert!(matches!(err, Err(LoaderError::Io(_))), "directory source must fail cleanly");
    let edge_dir = staging_dir_in(&root, "edge-dir");
    let leftover = std::fs::read_dir(&edge_dir).expect("read_dir").count();
    assert_eq!(leftover, 0, "failed directory stage must leave zero cloned entries behind");

    std::fs::remove_dir_all(&root).expect("test fs op");
}
