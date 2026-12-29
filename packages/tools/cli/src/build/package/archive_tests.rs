use std::fs;

use super::super::zip::{read_zip_entries_with_limits, read_zip_matching_heads, ZipReadLimits};
use super::super::{
    PackageArtifact, PackageFormat, PackageManifest, PACKAGE_ARTIFACTS_FILENAME,
    PACKAGE_MANIFEST_SCHEMA_VERSION,
};
use super::*;

#[test]
fn package_manifest_round_trips_all_formats() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut manifest = PackageManifest::new("Acme Studio", "com.acme.studio", "1.4.0", "stable");
    for fmt in [
        PackageFormat::App,
        PackageFormat::Dmg,
        PackageFormat::Pkg,
        PackageFormat::TarZst,
        PackageFormat::Msix,
        PackageFormat::AppInstaller,
        PackageFormat::Zip,
        PackageFormat::ExeInstaller,
        PackageFormat::AppImage,
        PackageFormat::Deb,
        PackageFormat::Rpm,
        PackageFormat::Apk,
        PackageFormat::Aab,
        PackageFormat::Xcarchive,
        PackageFormat::Ipa,
        PackageFormat::SimZip,
        PackageFormat::Pwa,
        PackageFormat::Extension,
        PackageFormat::SwManifest,
    ] {
        assert_eq!(PackageFormat::parse(fmt.as_str()).expect("parse"), fmt);
        manifest.artifacts.push(PackageArtifact {
            format: fmt,
            target: "macos".to_owned(),
            arch: "aarch64".to_owned(),
            path: dir.path().join(format!("acme{}", fmt.extension())),
            filename: format!("acme{}", fmt.extension()),
            sha256: "a".repeat(64),
            size_bytes: 1234,
            signed: true,
            signature_path: None,
            content_type: Some("application/octet-stream".to_owned()),
            msix_identity: if fmt == PackageFormat::Msix {
                Some(nativeview_cli::release::MsixPackageIdentity {
                    name: "Acme.Studio".to_owned(),
                    publisher: "CN=Acme Studio Inc".to_owned(),
                    version: "1.4.0.0".to_owned(),
                    processor_arch: "x64".to_owned(),
                })
            } else {
                None
            },
        });
    }

    let manifest_path = dir.path().join(PACKAGE_ARTIFACTS_FILENAME);
    manifest.write_file(&manifest_path).expect("write manifest");
    let loaded = PackageManifest::read_file(&manifest_path).expect("read manifest");
    assert_eq!(loaded.schema_version, PACKAGE_MANIFEST_SCHEMA_VERSION);
    assert_eq!(loaded, manifest);
}

#[test]
fn tar_zst_is_byte_deterministic_and_round_trips() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("stage");
    fs::create_dir_all(src.join("bin")).expect("mkdir bin");
    fs::write(src.join("README.txt"), b"hello nativeview").expect("write readme");
    fs::write(src.join("bin/app"), b"#!/bin/sh\necho hi\n").expect("write bin");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(src.join("bin/app"), fs::Permissions::from_mode(0o755))
            .expect("chmod");
    }

    let out1 = dir.path().join("a.tar.zst");
    let out2 = dir.path().join("b.tar.zst");
    write_tar_zst(&src, &out1, DEFAULT_ZSTD_LEVEL).expect("write out1");
    write_tar_zst(&src, &out2, DEFAULT_ZSTD_LEVEL).expect("write out2");
    assert_eq!(
        fs::read(&out1).expect("read out1"),
        fs::read(&out2).expect("read out2"),
        ".tar.zst output must be byte-for-byte deterministic"
    );

    let entries = read_tar_zst_entries(&out1).expect("read tar.zst");
    let paths: Vec<&str> = entries.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(paths, vec!["README.txt", "bin", "bin/app"]);
    assert_eq!(entries[0].kind, ArchiveEntryKind::File(b"hello nativeview".to_vec()));
    #[cfg(unix)]
    assert_eq!(entries[2].mode, 0o755);

    // Reject path traversal entries on write.
    let bad = vec![ArchiveEntry {
        path: "../escape.txt".to_owned(),
        mode: 0o644,
        kind: ArchiveEntryKind::File(b"nope".to_vec()),
    }];
    assert!(write_tar_zst_entries(&bad, &dir.path().join("bad.tar.zst"), 1).is_err());
}

#[test]
fn pure_rust_zip_is_deterministic_preserves_unix_modes_and_detects_crc_tamper() {
    let dir = tempfile::tempdir().expect("tempdir");
    let inputs = vec![
        ZipEntryInput {
            path: "bin/nv".to_owned(),
            data: b"binary-content-repeated-repeated-repeated".to_vec(),
            unix_mode: 0o100_755,
            compression: ZipCompression::Deflate,
        },
        ZipEntryInput {
            path: "README.md".to_owned(),
            data: b"# NativeView\n".to_vec(),
            unix_mode: 0o100_644,
            compression: ZipCompression::Store,
        },
    ];

    let z1 = dir.path().join("one.zip");
    let z2 = dir.path().join("two.zip");
    write_zip_entries(&inputs, &z1).expect("write z1");
    // Reverse input order: output must still be byte-identical because writer sorts by path!
    let reversed = vec![inputs[1].clone(), inputs[0].clone()];
    write_zip_entries(&reversed, &z2).expect("write z2");
    assert_eq!(fs::read(&z1).expect("r1"), fs::read(&z2).expect("r2"));

    let entries = read_zip_entries(&z1).expect("read zip");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].path, "README.md");
    assert_eq!(entries[0].unix_mode, 0o100_644);
    assert_eq!(entries[0].compression, ZipCompression::Store);
    assert_eq!(entries[0].data, b"# NativeView\n");
    assert_eq!(entries[1].path, "bin/nv");
    assert_eq!(entries[1].unix_mode, 0o100_755);
    assert_eq!(entries[1].compression, ZipCompression::Deflate);
    assert_eq!(entries[1].data, b"binary-content-repeated-repeated-repeated");

    // Corrupt a payload byte in the stored entry -> CRC-32 check must fail.
    let mut tampered = fs::read(&z1).expect("read bytes");
    let needle = b"# NativeView\n";
    let pos = tampered.windows(needle.len()).position(|w| w == needle).expect("find stored bytes");
    tampered[pos] ^= 0x01;
    let bad_zip = dir.path().join("bad.zip");
    fs::write(&bad_zip, &tampered).expect("write tampered");
    assert!(read_zip_entries(&bad_zip).is_err());

    // Duplicate normalized paths (e.g. `a/b.txt` + `a//b.txt`, or file/dir collision `a/b` + `a/b/`) must be rejected.
    let dup_inputs = vec![
        ZipEntryInput {
            path: "a/b.txt".to_owned(),
            data: b"one".to_vec(),
            unix_mode: 0o100_644,
            compression: ZipCompression::Store,
        },
        ZipEntryInput {
            path: "a//b.txt".to_owned(),
            data: b"two".to_vec(),
            unix_mode: 0o100_644,
            compression: ZipCompression::Store,
        },
    ];
    let dup_err = write_zip_entries(&dup_inputs, &dir.path().join("dup.zip")).unwrap_err();
    assert!(dup_err.contains("duplicate"), "{dup_err}");

    let dup_dir_inputs = vec![
        ZipEntryInput {
            path: "a/b".to_owned(),
            data: b"one".to_vec(),
            unix_mode: 0o100_644,
            compression: ZipCompression::Store,
        },
        ZipEntryInput {
            path: "a/b/".to_owned(),
            data: Vec::new(),
            unix_mode: 0o040_755,
            compression: ZipCompression::Store,
        },
    ];
    let dup_dir_err =
        write_zip_entries(&dup_dir_inputs, &dir.path().join("dup-dir.zip")).unwrap_err();
    assert!(dup_dir_err.contains("duplicate"), "{dup_dir_err}");

    // Decompression bomb: declared uncomp_size (16) smaller than actual inflated stream (65536).
    let bomb_zip = dir.path().join("bomb.zip");
    write_zip_entries(
        &[ZipEntryInput {
            path: "zeros.bin".to_owned(),
            data: vec![0u8; 65_536],
            unix_mode: 0o100_644,
            compression: ZipCompression::Deflate,
        }],
        &bomb_zip,
    )
    .expect("write bomb base");
    let mut bomb_bytes = fs::read(&bomb_zip).unwrap();
    let cd_pos = bomb_bytes
        .windows(4)
        .position(|w| w == b"PK\x01\x02")
        .expect("central dir");
    // Patch Central Directory uncompressed size (offset +24) down to 16 bytes.
    bomb_bytes[cd_pos + 24..cd_pos + 28].copy_from_slice(&16u32.to_le_bytes());
    fs::write(&bomb_zip, &bomb_bytes).unwrap();
    let bomb_err = read_zip_entries(&bomb_zip).unwrap_err();
    assert!(bomb_err.contains("zip bomb") || bomb_err.contains("beyond declared size"), "{bomb_err}");

    // Synthetic ZIP64 entry with 0xFFFF_FFFF sentinels and 0x0001 extra field must decode cleanly.
    let z64_path = dir.path().join("zip64.zip");
    let payload = b"zip64-extra-field-verified";
    let mut crc = flate2::Crc::new();
    crc.update(payload);
    let crc32 = crc.sum();
    let name = b"hello.txt";
    let mut z64 = Vec::new();
    // Local file header at offset 0
    z64.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
    z64.extend_from_slice(&45u16.to_le_bytes());
    z64.extend_from_slice(&0x0800u16.to_le_bytes());
    z64.extend_from_slice(&0u16.to_le_bytes()); // Store
    z64.extend_from_slice(&0u16.to_le_bytes());
    z64.extend_from_slice(&0x0021u16.to_le_bytes());
    z64.extend_from_slice(&crc32.to_le_bytes());
    z64.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    z64.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    z64.extend_from_slice(&(name.len() as u16).to_le_bytes());
    z64.extend_from_slice(&0u16.to_le_bytes());
    z64.extend_from_slice(name);
    z64.extend_from_slice(payload);
    let cd_off = z64.len() as u32;
    // ZIP64 0x0001 extra block (uncomp64 + comp64 + local_off64 = 24 bytes)
    let mut extra = Vec::new();
    extra.extend_from_slice(&0x0001u16.to_le_bytes());
    extra.extend_from_slice(&24u16.to_le_bytes());
    extra.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    extra.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    extra.extend_from_slice(&0u64.to_le_bytes());
    // Central Directory entry with 0xFFFF_FFFF sentinels
    let cd_start = z64.len();
    z64.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
    z64.extend_from_slice(&((3u16 << 8) | 45u16).to_le_bytes());
    z64.extend_from_slice(&45u16.to_le_bytes());
    z64.extend_from_slice(&0x0800u16.to_le_bytes());
    z64.extend_from_slice(&0u16.to_le_bytes());
    z64.extend_from_slice(&0u16.to_le_bytes());
    z64.extend_from_slice(&0x0021u16.to_le_bytes());
    z64.extend_from_slice(&crc32.to_le_bytes());
    z64.extend_from_slice(&u32::MAX.to_le_bytes()); // comp32 sentinel
    z64.extend_from_slice(&u32::MAX.to_le_bytes()); // uncomp32 sentinel
    z64.extend_from_slice(&(name.len() as u16).to_le_bytes());
    z64.extend_from_slice(&(extra.len() as u16).to_le_bytes());
    z64.extend_from_slice(&0u16.to_le_bytes());
    z64.extend_from_slice(&0u16.to_le_bytes());
    z64.extend_from_slice(&0u16.to_le_bytes());
    z64.extend_from_slice(&(0o100_644u32 << 16).to_le_bytes());
    z64.extend_from_slice(&u32::MAX.to_le_bytes()); // local_off32 sentinel
    z64.extend_from_slice(name);
    z64.extend_from_slice(&extra);
    let cd_len = (z64.len() - cd_start) as u32;
    // EOCD
    z64.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    z64.extend_from_slice(&0u16.to_le_bytes());
    z64.extend_from_slice(&0u16.to_le_bytes());
    z64.extend_from_slice(&1u16.to_le_bytes());
    z64.extend_from_slice(&1u16.to_le_bytes());
    z64.extend_from_slice(&cd_len.to_le_bytes());
    z64.extend_from_slice(&cd_off.to_le_bytes());
    z64.extend_from_slice(&0u16.to_le_bytes());
    fs::write(&z64_path, &z64).unwrap();
    let decoded64 = read_zip_entries(&z64_path).expect("ZIP64 0x0001 extra field parses");
    assert_eq!(decoded64.len(), 1);
    assert_eq!(decoded64[0].path, "hello.txt");
    assert_eq!(decoded64[0].data, payload);

    // Independent max_entries, max_entry_bytes, and max_total_bytes reader budgets.
    let err_entries = read_zip_entries_with_limits(
        &z1,
        ZipReadLimits { max_entries: 1, max_entry_bytes: 1024, max_total_bytes: 2048 },
    )
    .unwrap_err();
    assert!(err_entries.contains("max_entries"), "{err_entries}");

    let err_entry = read_zip_entries_with_limits(
        &z1,
        ZipReadLimits { max_entries: 16, max_entry_bytes: 16, max_total_bytes: 2048 },
    )
    .unwrap_err();
    assert!(err_entry.contains("max_entry_bytes"), "{err_entry}");

    let err_total = read_zip_entries_with_limits(
        &z1,
        ZipReadLimits { max_entries: 16, max_entry_bytes: 1024, max_total_bytes: 30 },
    )
    .unwrap_err();
    assert!(err_total.contains("max_total_bytes"), "{err_total}");

    // Targeted entry reader extracts a single entry without expanding unrelated entries & caps size.
    let single = super::super::zip::read_zip_entry_bytes(&z1, "README.md", 1024)
        .expect("targeted read")
        .expect("README.md exists");
    assert_eq!(single, b"# NativeView\n");
    assert!(
        super::super::zip::read_zip_entry_bytes(&z1, "missing.txt", 1024)
            .expect("missing ok")
            .is_none()
    );
    let cap_err = super::super::zip::read_zip_entry_bytes(&z1, "bin/nv", 8).unwrap_err();
    assert!(cap_err.contains("exceeds max_entry_bytes"), "{cap_err}");

    // The head of an entry has no budget: all of the entry is checked, and only its start is kept.
    let heads = read_zip_matching_heads(&z1, 4, |path| path == "README.md" || path == "bin/nv").expect("heads");
    assert_eq!(heads.iter().map(|entry| entry.data.len()).collect::<Vec<_>>(), [4, 4]);
    for head in &heads {
        let all = super::super::zip::read_zip_entry_bytes(&z1, &head.path, 1024).unwrap().unwrap();
        assert_eq!(head.data, all[..4]);
        let whole = read_zip_matching_heads(&z1, all.len() + 1, |path| path == head.path).unwrap();
        assert_eq!((&whole[0].data, whole[0].crc32), (&all, head.crc32));
    }
    let mut broken = fs::read(&z1).unwrap();
    let at = usize::try_from(heads[1].data_offset).unwrap();
    broken[at] ^= 0xFF;
    let broken_zip = dir.path().join("broken.zip");
    fs::write(&broken_zip, &broken).unwrap();
    assert!(read_zip_matching_heads(&broken_zip, 0, |_| true).is_err(), "also what is not kept is checked");

    // Deflated entry whose compressed bytes exceed the small inspection budget must be rejected
    // before reading/allocating the compressed payload (P2-5).
    let noisy_zip = dir.path().join("noisy.zip");
    let mut noisy = vec![0u8; 8192];
    let mut rng: u64 = 0x1234_5678_9ABC_DEF0;
    for b in &mut noisy {
        rng = rng.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        *b = (rng >> 56) as u8;
    }
    write_zip_entries(
        &[ZipEntryInput {
            path: "AndroidManifest.xml".to_owned(),
            data: noisy,
            unix_mode: 0o100_644,
            compression: ZipCompression::Deflate,
        }],
        &noisy_zip,
    )
    .expect("write noisy zip");
    // Patch Central Directory `uncomp_size` to claim 16 bytes while `comp_size` remains > 8000 bytes!
    let mut noisy_bytes = fs::read(&noisy_zip).unwrap();
    let cd_pos = noisy_bytes
        .windows(4)
        .position(|w| w == b"PK\x01\x02")
        .expect("central dir");
    noisy_bytes[cd_pos + 24..cd_pos + 28].copy_from_slice(&16u32.to_le_bytes());
    fs::write(&noisy_zip, &noisy_bytes).unwrap();
    let comp_err = super::super::zip::read_zip_entry_bytes(&noisy_zip, "AndroidManifest.xml", 128)
        .unwrap_err();
    assert!(
        comp_err.contains("compressed size") && comp_err.contains("max_compressed_bytes"),
        "{comp_err}"
    );
}

#[test]
fn pure_rust_unix_ar_handles_odd_even_padding_for_deb_layout() {
    let deb_bin = b"2.0\n"; // 4 bytes (even)
    let control = b"ctrl-odd!"; // 9 bytes (odd -> needs 1 pad byte)
    let data = b"data-tar-zst-payload"; // 20 bytes (even)

    let entries = [
        ArEntry { name: "debian-binary", mode: 0o100_644, data: deb_bin },
        ArEntry { name: "control.tar.gz", mode: 0o100_644, data: control },
        ArEntry { name: "data.tar.zst", mode: 0o100_644, data },
    ];
    let archive_bytes = write_unix_ar_to_vec(&entries).expect("write ar");
    assert!(archive_bytes.starts_with(b"!<arch>\n"));

    let parsed = read_unix_ar(&archive_bytes).expect("read ar");
    assert_eq!(parsed.len(), 3);
    assert_eq!(parsed[0], ("debian-binary".to_owned(), 0o100_644, deb_bin.to_vec()));
    assert_eq!(parsed[1], ("control.tar.gz".to_owned(), 0o100_644, control.to_vec()));
    assert_eq!(parsed[2], ("data.tar.zst".to_owned(), 0o100_644, data.to_vec()));

    // Invalid names (> 16 bytes or containing '/') must be rejected.
    assert!(write_unix_ar_to_vec(&[ArEntry {
        name: "way-too-long-entry-name.tar",
        mode: 0o100_644,
        data: b"x",
    }])
    .is_err());
    assert!(write_unix_ar_to_vec(&[ArEntry {
        name: "bad/name",
        mode: 0o100_644,
        data: b"x",
    }])
    .is_err());
}

#[test]
fn nvdelta_round_trips_achieves_high_compression_and_rejects_wrong_base_and_tamper() {
    // Construct a 512 KiB pseudo-binary with a few scattered edits + an insertion.
    let mut base = vec![0u8; 512 * 1024];
    for (i, b) in base.iter_mut().enumerate() {
        let x = (i as u32).wrapping_mul(2654435761);
        *b = ((x >> 24) ^ (x >> 11) ^ (i as u32)) as u8;
    }
    let mut target = base.clone();
    // Scattered edits + mid-binary insertion.
    for slot in &mut target[4096..4200] {
        *slot ^= 0x5A;
    }
    target.splice(200_000..200_000, [0xDE, 0xAD, 0xBE, 0xEF].repeat(256));
    for slot in &mut target[450_000..450_064] {
        *slot = slot.wrapping_add(7);
    }

    let delta = encode_nvdelta(&base, &target, DEFAULT_ZSTD_LEVEL).expect("encode nvdelta");
    let hdr = parse_nvdelta_header(&delta).expect("parse header");
    assert_eq!(NVDELTA_HEADER_LEN, 96);
    assert_eq!(hdr.version, NVDELTA_VERSION);
    assert!(hdr.window_log >= 20);
    assert_eq!(hdr.base_len.raw(), base.len() as u64);
    assert_eq!(hdr.target_len.raw(), target.len() as u64);
    assert!(
        delta.len() < target.len() / 10,
        "expected >90% delta reduction (delta={} bytes, target={} bytes)",
        delta.len(),
        target.len()
    );

    let reconstructed = decode_nvdelta(&base, &delta).expect("decode nvdelta");
    assert_eq!(reconstructed, target);

    // Wrong base must fail immediately on base SHA-256 check.
    let mut wrong_base = base.clone();
    wrong_base[0] ^= 0x01;
    let err = decode_nvdelta(&wrong_base, &delta).expect_err("wrong base rejected");
    assert!(err.contains("base sha256 mismatch"), "unexpected error: {err}");

    // Tampered target SHA-256 in header (bytes 64..96 of 96-byte NVDELTA1 header) must fail.
    let mut bad_sha_delta = delta.clone();
    bad_sha_delta[70] ^= 0xFF;
    let err = decode_nvdelta(&base, &bad_sha_delta).expect_err("tampered target sha rejected");
    assert!(err.contains("target sha256 mismatch"), "unexpected error: {err}");

    // Tampered zstd payload bytes must fail.
    let mut bad_payload = delta.clone();
    let last = bad_payload.len() - 1;
    bad_payload[last] ^= 0xFF;
    assert!(decode_nvdelta(&base, &bad_payload).is_err());

    // Tampered magic must fail.
    let mut bad_magic = delta.clone();
    bad_magic[0] = b'X';
    assert!(decode_nvdelta(&base, &bad_magic).is_err());

    // Empty target edge case round-trips cleanly.
    let empty_delta = encode_nvdelta(b"old-bytes", b"", DEFAULT_ZSTD_LEVEL).expect("empty target");
    assert_eq!(decode_nvdelta(b"old-bytes", &empty_delta).expect("decode empty"), b"");

    // File-based round-trip.
    let dir = tempfile::tempdir().expect("tempdir");
    let base_f = dir.path().join("v1.bin");
    let target_f = dir.path().join("v2.bin");
    let patch_f = dir.path().join("v1-to-v2.nvdelta");
    let out_f = dir.path().join("v2-rebuilt.bin");
    fs::write(&base_f, &base).expect("write base");
    fs::write(&target_f, &target).expect("write target");
    encode_nvdelta_file(&base_f, &target_f, &patch_f, DEFAULT_ZSTD_LEVEL).expect("encode file");
    decode_nvdelta_file(&base_f, &patch_f, &out_f).expect("decode file");
    assert_eq!(fs::read(&out_f).expect("read rebuilt"), target);
}
