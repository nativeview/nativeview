use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::archive::{
    extract_archive_filename, fetch_and_extract_verified_with_policy, swap_dir_atomic,
    validate_relative_sdk_path, validate_relative_symlink_target,
};
use super::sha256::{parse_sha256sums_for_file, sha256_bytes_hex, sha256_file_hex};

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_test_dir(label: &str) -> PathBuf {
    let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nv-sdk-sec-test-{label}-{}-{seq}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

/// Builds a minimal POSIX ustar `.tar` archive in memory so tests can craft exact
/// tar-slip / escaping-symlink headers deterministically across platforms.
fn build_ustar_archive(entries: &[(&str, u8, &[u8], &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    for &(name, typeflag, data, linkname) in entries {
        let mut header = [0u8; 512];
        let name_b = name.as_bytes();
        header[..name_b.len()].copy_from_slice(name_b);
        header[100..107].copy_from_slice(b"0000644");
        header[108..115].copy_from_slice(b"0000000");
        header[116..123].copy_from_slice(b"0000000");
        let size_str = format!("{:011o}", data.len());
        header[124..135].copy_from_slice(size_str.as_bytes());
        header[136..147].copy_from_slice(b"00000000000");
        header[148..156].fill(b' ');
        header[156] = typeflag;
        let link_b = linkname.as_bytes();
        header[157..157 + link_b.len()].copy_from_slice(link_b);
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        let checksum: u32 = header.iter().map(|&b| u32::from(b)).sum();
        let chk_str = format!("{checksum:06o}\0 ");
        header[148..156].copy_from_slice(chk_str.as_bytes());
        out.extend_from_slice(&header);
        out.extend_from_slice(data);
        let rem = data.len() % 512;
        if rem != 0 {
            out.resize(out.len() + (512 - rem), 0);
        }
    }
    // Two zero 512-byte EOF blocks.
    out.resize(out.len() + 1024, 0);
    out
}

#[test]
fn sha256_matches_nist_fips_180_4_vectors() {
    assert_eq!(
        sha256_bytes_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_bytes_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_bytes_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );

    let tmp = temp_test_dir("sha256-file");
    let f = tmp.join("sample.bin");
    fs::write(&f, b"abc").unwrap();
    assert_eq!(
        sha256_file_hex(&f).unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn strips_url_query_string_and_fragment_for_archive_filename() {
    assert_eq!(
        extract_archive_filename(
            "https://example.com/releases/nativeview-sdk-v0.1.0.tar.gz?sig=abc123&exp=999#top"
        ),
        "nativeview-sdk-v0.1.0.tar.gz"
    );
    assert_eq!(
        extract_archive_filename("https://example.com/sdk.zip#checksum"),
        "sdk.zip"
    );
    assert_eq!(
        extract_archive_filename("https://example.com/..?foo=bar"),
        "artifact.tar.gz"
    );
}

#[test]
fn rejects_unsafe_relative_paths_and_escaping_symlinks() {
    assert!(validate_relative_sdk_path("packages/core/abi.h").is_ok());
    assert!(validate_relative_sdk_path("/etc/passwd").is_err());
    assert!(validate_relative_sdk_path("\\windows\\system32").is_err());
    assert!(validate_relative_sdk_path("../escape.txt").is_err());
    assert!(validate_relative_sdk_path("a/b/../../../escape.txt").is_err());
    assert!(validate_relative_sdk_path("C:\\evil.txt").is_err());
    assert!(validate_relative_sdk_path("c:/evil.txt").is_err());
    assert!(validate_relative_sdk_path("").is_err());

    assert!(validate_relative_symlink_target(Path::new("a/b/link"), "../c").is_ok());
    assert!(validate_relative_symlink_target(Path::new("a/link"), "../../escape").is_err());
    assert!(validate_relative_symlink_target(Path::new("link"), "/etc/passwd").is_err());
}

#[test]
fn rejects_tar_slip_and_escaping_symlink_archives() {
    let tmp = temp_test_dir("tar-slip");
    let dest = tmp.join("sdk-dest");

    // 1. Path traversal entry `../pwned.txt`.
    let slip_tar = tmp.join("slip.tar");
    let slip_bytes = build_ustar_archive(&[("../pwned.txt", b'0', b"owned", "")]);
    fs::write(&slip_tar, &slip_bytes).unwrap();
    let slip_sha = sha256_file_hex(&slip_tar).unwrap();
    let err = fetch_and_extract_verified_with_policy(
        slip_tar.to_str().unwrap(),
        Some(&slip_sha),
        false,
        &dest,
    )
    .expect_err("tar-slip archive must be rejected");
    assert!(err.contains(".."), "unexpected error: {err}");
    assert!(!tmp.join("pwned.txt").exists(), "tar-slip file must never be created");
    assert!(!dest.exists());

    // 2. Escaping symlink entry `sdk/link -> ../../etc/passwd`.
    let sym_tar = tmp.join("sym.tar");
    let sym_bytes = build_ustar_archive(&[("sdk/link", b'2', b"", "../../etc/passwd")]);
    fs::write(&sym_tar, &sym_bytes).unwrap();
    let sym_sha = sha256_file_hex(&sym_tar).unwrap();
    let err = fetch_and_extract_verified_with_policy(
        sym_tar.to_str().unwrap(),
        Some(&sym_sha),
        false,
        &dest,
    )
    .expect_err("escaping symlink archive must be rejected");
    assert!(err.contains("symlink"), "unexpected error: {err}");
    assert!(!dest.exists());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn requires_sha256_unless_allow_unverified_or_sibling_sums_present() {
    let tmp = temp_test_dir("sha256-required");
    let archive = tmp.join("good-sdk.tar");
    let tar_bytes = build_ustar_archive(&[("sdk/hello.txt", b'0', b"hello-nv", "")]);
    fs::write(&archive, &tar_bytes).unwrap();
    let expected_sha = sha256_file_hex(&archive).unwrap();

    // 1. Missing SHA-256 + allow_unverified=false -> rejected.
    let dest1 = tmp.join("dest1");
    let err = fetch_and_extract_verified_with_policy(
        archive.to_str().unwrap(),
        None,
        false,
        &dest1,
    )
    .expect_err("missing sha256 without --allow-unverified must fail");
    assert!(err.contains("--allow-unverified"), "unexpected error: {err}");
    assert!(!dest1.exists());

    // 2. Explicit --allow-unverified -> succeeds.
    let dest2 = tmp.join("dest2");
    fetch_and_extract_verified_with_policy(archive.to_str().unwrap(), None, true, &dest2)
        .expect("allow_unverified should succeed");
    assert_eq!(fs::read_to_string(dest2.join("hello.txt")).unwrap(), "hello-nv");

    // 3. Sibling SHA256SUMS.txt -> automatically verified with allow_unverified=false.
    fs::write(
        tmp.join("SHA256SUMS.txt"),
        format!("{expected_sha}  good-sdk.tar\n"),
    )
    .unwrap();
    let dest3 = tmp.join("dest3");
    fetch_and_extract_verified_with_policy(archive.to_str().unwrap(), None, false, &dest3)
        .expect("sibling SHA256SUMS.txt should satisfy verification");
    assert_eq!(fs::read_to_string(dest3.join("hello.txt")).unwrap(), "hello-nv");

    // 4. Parses both `*filename` and bare `.sha256` formats.
    assert_eq!(
        parse_sha256sums_for_file(&format!("{expected_sha} *good-sdk.tar\n"), "good-sdk.tar", false),
        Some(expected_sha.clone())
    );
    assert_eq!(
        parse_sha256sums_for_file(&format!("{expected_sha}\n"), "good-sdk.tar", true),
        Some(expected_sha)
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn atomic_swap_rolls_back_existing_dest_when_rename_fails() {
    let tmp = temp_test_dir("atomic-rollback");
    let dest = tmp.join("sdk-live");
    fs::create_dir_all(&dest).unwrap();
    fs::write(dest.join("sentinel.txt"), "keep-me").unwrap();

    // Non-existent stage causes the second rename (`stage -> dest`) to fail after `dest -> backup`.
    let missing_stage = tmp.join("does-not-exist");
    let err = swap_dir_atomic(&missing_stage, &dest).expect_err("rename of missing stage must fail");
    assert!(err.contains("failed to move"), "unexpected error: {err}");

    // Original destination MUST be rolled back intact with zero leftover backup dirs.
    assert_eq!(fs::read_to_string(dest.join("sentinel.txt")).unwrap(), "keep-me");
    let leftovers: Vec<_> = fs::read_dir(&tmp)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".prev-"))
        .collect();
    assert!(leftovers.is_empty(), "backup dir should have been rolled back");

    let _ = fs::remove_dir_all(&tmp);
}
