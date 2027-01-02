//! Unit tests for Google Play typed release statuses (`completed`, `draft`, `inProgress`,
//! `halted`), merged APK/AAB `REQUEST_INSTALL_PACKAGES` inspection, and chunked resumable uploads.

use std::fs;
use std::path::Path;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use nativeview_cli::manifest::{GooglePlayDeploySection, NvManifest};
use serde_json::{json, Value};

use crate::build::package::zip::{write_zip_entries, ZipCompression, ZipEntryInput};
use crate::net::{RequestBody, HttpMethod, MapEnv, MockHttpTransport, RetryPolicy};
use crate::release::encode_pem_block;

use super::inspect::{
    inspect_play_artifact_manifest, manifest_bytes_contain_request_install_packages,
    PlayArtifactKind,
};
use super::track::parse_play_rollout_bps;
use super::upload::parse_resumable_next_offset;
use super::{
    build_track_release_payload, resolve_play_release_status, GooglePlayDeployProvider,
    PlayReleaseStatus,
};
use super::super::{DeployArtifact, DeployOptions, DeployProvider};

// Synthetic test-only RSA 2048 PKCS#8 DER fixture.
const TEST_RSA_PKCS8_B64: &str = concat!(
    "MIIEvAIBADANBgkqhkiG9w0BAQEFAASCBKYwggSiAgEAAoIBAQCjRr/OtJPRu/hn/Dfq5sfECFj6",
    "75xW6jvKTLmQGyTDheA8mEp+GHwgHEsR/hz7pLLn4YRlLtzZWW6e1J28kbxH6OxmmD0WbAD69oY4",
    "EfHMf5DLUdxYFs4UwAIb+a238ChEtOv+SWmrC53ScdVjmhHCWsiS9YrBW/yDl6AA6NGGj4hY/Twl",
    "70b+erfKj/2F5IJb4lDRU8ry0v3M4VTqbfGo2Hja5FCQTgcBCQR2efUXNkv5PBsAtc2ur2F9fHmm",
    "tGq5w8VISvZWnwtQeVKpXaw8qBRnhXsE8dDIC+OziKNLJwPu4NEIHTM4ojYgxCZyXZAh40ELYqxu",
    "IdJqMGLTNyhtAgMBAAECgf8CqE7MOSQuxbXFUNWYJ9QYh1+WC1BVbyU0pbW0zWb2cmIJRRvxRsoT",
    "u7d9E3sP8sj2p9+qcJjSRiJcHhnId+wYlNyZeYuE/JJc2KZWmJ7W3+dQvS8DlVtv+wVjGdfkpoQB",
    "RPCSXZ+FU9W9wcc3V8qc3zK53EU7NcQRCua6cmT2oQNoOH9TbopwoEqjpha2aKxoiQj0NYqmTCMx",
    "+92Q+9q9ZonhWJcX1WMt2R0s4hml1JdMzGdHGX730WMiK+4v40IpgqwIuv62nRNbRps4HlfZ0UZM",
    "fqQQ/mLAvKsDi7qJ+6f7VungPnuwoq1hl1wdNnf8Vjwc3VpQZllLSBuxOzsCgYEA4A8mxwlSngUh",
    "kxcmiqCAt0h0fCvpZvqTKe1euaMCU0dpU3LaUefryh72Z0cvfS+n5H94ut8asjLifI8cARY9BNBV",
    "3PqtHKRFeeVUOw3DYUwSLYFWsX+OFr/00Q5cx1OwkfFJriE5NrRXDr65vLx9dHpcwPtKzy44qQrM",
    "Y9vSmzcCgYEAuo1hcj+vF0EDPVrqzVYtW20ArFj6Bj+UluJLrKzW4o81FCdyNZiWooGusDm0a8Lb",
    "5JUIzBcuIZF5oDyudwIKGyrUQboCdsApGF/LNqJEikLgHTHMF7BSMACMkpgIepiJLHi8SN00Un0B",
    "Y8xsPl9+3ELVHMJNLm3U6kLk4dhKk3sCgYEA33GcvU9pydbaJcMnl4X6901VhWORTzZCvsRO/Bg5",
    "QG3t9t+KI7aC6b25A0P1cwWsjG4nK01FZULjpU5eoiLYVU2i405Gh1K3SpnOR1oxZ32ifykGGNtZ",
    "Cw0Bi96j3dBzPQgA75uIYCq2yyifOD5NanSAvZ+dekHhFYuES220eT8CgYBxI/vcsZj8TnariG9t",
    "V32svEAzRsdkcL0qgVaKBE1THK2BaqcOsFtzdZk/0c+Fp6l7SZQLS2ez/im4r/TTwo3kiiYvMqP5",
    "53NFEBwMJ3/QJt0Ld78jAtHlwP+AjOpfiBFxwkvXGSl5ec0U/M8NSReEeJgNmB39Mal25lkwS+B2",
    "7wKBgQCdRM/sCk8JOM/ehK1CNymSeqMb74KmyFBS+poqEPrpDnjx/MhE3MEgC9tik2wuxSlllJtZ",
    "iBETQT+YATUYUZdum0BEeouwIBjqdu57wcfhJrMyn3xmW57qdaRx5iNlCVvJFK0zoAO0ZFB+n9ZY",
    "VAh744P3n4Vog2uo1hChwQoang=="
);

fn sa_env() -> MapEnv {
    let der = STANDARD.decode(TEST_RSA_PKCS8_B64).unwrap();
    let pem = encode_pem_block("PRIVATE KEY", &der);
    let sa = json!({
        "client_email": "play-bot@acme.iam.gserviceaccount.com",
        "private_key": pem,
        "token_uri": "https://oauth2.googleapis.com/token"
    })
    .to_string();
    MapEnv::from_pairs(&[("NV_GOOGLE_PLAY_SERVICE_ACCOUNT_JSON", &sa)])
}

fn zero_retry() -> RetryPolicy {
    RetryPolicy { max_attempts: 3, base_delay: Duration::ZERO, max_delay: Duration::ZERO }
}

fn write_synthetic_archive(path: &Path, entry_path: &str, manifest_bytes: &[u8]) {
    write_zip_entries(
        &[ZipEntryInput {
            path: entry_path.to_owned(),
            data: manifest_bytes.to_vec(),
            unix_mode: 0o100_644,
            compression: ZipCompression::Deflate,
        }],
        path,
    )
    .expect("write synthetic android zip");
}

/// Builds a real Android Binary XML (`AXML`) buffer containing a string pool (UTF-8 or UTF-16LE)
/// and one `<tag name="value"/>` start element.
fn build_axml_manifest(tag_name: &str, attr_name: &str, attr_value: &str, utf8: bool) -> Vec<u8> {
    let strings = [tag_name, attr_name, attr_value];
    let mut str_data = Vec::new();
    let mut offsets = Vec::new();
    for s in &strings {
        offsets.push(str_data.len() as u32);
        if utf8 {
            let utf16_len = s.encode_utf16().count() as u8;
            str_data.push(utf16_len);
            str_data.push(s.len() as u8);
            str_data.extend_from_slice(s.as_bytes());
            str_data.push(0);
        } else {
            let units: Vec<u16> = s.encode_utf16().collect();
            str_data.extend_from_slice(&(units.len() as u16).to_le_bytes());
            for u in units {
                str_data.extend_from_slice(&u.to_le_bytes());
            }
            str_data.extend_from_slice(&0u16.to_le_bytes());
        }
    }
    while str_data.len() % 4 != 0 {
        str_data.push(0);
    }

    let pool_hdr_size: u16 = 28;
    let strings_start: u32 = u32::from(pool_hdr_size) + (strings.len() as u32) * 4;
    let pool_chunk_size: u32 = strings_start + str_data.len() as u32;
    let mut pool = Vec::new();
    pool.extend_from_slice(&0x0001u16.to_le_bytes());
    pool.extend_from_slice(&pool_hdr_size.to_le_bytes());
    pool.extend_from_slice(&pool_chunk_size.to_le_bytes());
    pool.extend_from_slice(&(strings.len() as u32).to_le_bytes());
    pool.extend_from_slice(&0u32.to_le_bytes()); // styleCount
    pool.extend_from_slice(&(if utf8 { 1u32 << 8 } else { 0u32 }).to_le_bytes());
    pool.extend_from_slice(&strings_start.to_le_bytes());
    pool.extend_from_slice(&0u32.to_le_bytes()); // stylesStart
    for off in offsets {
        pool.extend_from_slice(&off.to_le_bytes());
    }
    pool.extend_from_slice(&str_data);

    // RES_XML_START_ELEMENT_TYPE (0x0102): 16-byte header + 20-byte ext + 1 * 20-byte attr = 56 bytes
    let mut elem = Vec::new();
    elem.extend_from_slice(&0x0102u16.to_le_bytes());
    elem.extend_from_slice(&16u16.to_le_bytes());
    elem.extend_from_slice(&56u32.to_le_bytes());
    elem.extend_from_slice(&1u32.to_le_bytes()); // lineNumber
    elem.extend_from_slice(&(-1i32).to_le_bytes()); // comment
    elem.extend_from_slice(&(-1i32).to_le_bytes()); // ns
    elem.extend_from_slice(&0i32.to_le_bytes()); // name idx = 0 (tag_name)
    elem.extend_from_slice(&20u16.to_le_bytes()); // attrStart
    elem.extend_from_slice(&20u16.to_le_bytes()); // attrSize
    elem.extend_from_slice(&1u16.to_le_bytes()); // attrCount
    elem.extend_from_slice(&0u16.to_le_bytes()); // idIndex
    elem.extend_from_slice(&0u16.to_le_bytes()); // classIndex
    elem.extend_from_slice(&0u16.to_le_bytes()); // styleIndex
    // Attribute 0: name = idx 1, rawValue = idx 2, typedValue(STRING, idx 2)
    elem.extend_from_slice(&(-1i32).to_le_bytes());
    elem.extend_from_slice(&1i32.to_le_bytes());
    elem.extend_from_slice(&2i32.to_le_bytes());
    elem.extend_from_slice(&8u16.to_le_bytes());
    elem.push(0);
    elem.push(0x03); // TYPE_STRING
    elem.extend_from_slice(&2u32.to_le_bytes());

    let total_size = 8u32 + pool.len() as u32 + elem.len() as u32;
    let mut doc = Vec::with_capacity(total_size as usize);
    doc.extend_from_slice(&0x0003u16.to_le_bytes());
    doc.extend_from_slice(&8u16.to_le_bytes());
    doc.extend_from_slice(&total_size.to_le_bytes());
    doc.extend_from_slice(&pool);
    doc.extend_from_slice(&elem);
    doc
}

fn push_proto_varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let mut b = (v & 0x7F) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

fn push_proto_len_field(out: &mut Vec<u8>, field_num: u64, payload: &[u8]) {
    push_proto_varint(out, (field_num << 3) | 2);
    push_proto_varint(out, payload.len() as u64);
    out.extend_from_slice(payload);
}

/// Builds a real `aapt.pb.XmlNode` protobuf manifest matching official Android AAPT2
/// `Resources.proto` wire tags:
/// - `XmlNode`: `element = 1`
/// - `XmlElement`: `namespace_uri = 2`, `name = 3`, `attribute = 4`, `child = 5`
/// - `XmlAttribute`: `namespace_uri = 1`, `name = 2`, `value = 3`
fn build_proto_manifest(child_tag: &str, attr_name: &str, attr_value: &str) -> Vec<u8> {
    let mut attr = Vec::new();
    push_proto_len_field(&mut attr, 1, b"http://schemas.android.com/apk/res/android");
    push_proto_len_field(&mut attr, 2, attr_name.as_bytes());
    push_proto_len_field(&mut attr, 3, attr_value.as_bytes());

    let mut child_elem = Vec::new();
    // Explicitly encode empty namespace_uri (field 2 = "") just as real AAPT2 outputs for
    // `<uses-permission>`, proving parser reads field 3 (`name`) and field 4 (`attribute`).
    push_proto_len_field(&mut child_elem, 2, b"");
    push_proto_len_field(&mut child_elem, 3, child_tag.as_bytes());
    push_proto_len_field(&mut child_elem, 4, &attr);

    let mut child_node = Vec::new();
    push_proto_len_field(&mut child_node, 1, &child_elem);

    let mut root_elem = Vec::new();
    push_proto_len_field(&mut root_elem, 2, b"");
    push_proto_len_field(&mut root_elem, 3, b"manifest");
    push_proto_len_field(&mut root_elem, 5, &child_node);

    let mut root_node = Vec::new();
    push_proto_len_field(&mut root_node, 1, &root_elem);
    root_node
}

#[test]
fn play_track_payload_serializes_all_four_statuses_and_rejects_invalid_combinations() {
    let mut cfg = GooglePlayDeploySection { track: "production".to_owned(), ..Default::default() };
    let mut opts = DeployOptions::new(NvManifest::default(), "com.acme.app", "Acme", "2.0.0");
    let vcs = vec!["200".to_owned()];

    // 1. completed (default or explicit) -> no userFraction
    opts.play_status_override = Some(PlayReleaseStatus::Completed);
    let completed = build_track_release_payload(&cfg, &opts, &vcs).unwrap();
    assert_eq!(completed["releases"][0]["status"], json!("completed"));
    assert!(completed["releases"][0].get("userFraction").is_none());
    assert_eq!(completed["releases"][0]["versionCodes"], json!(["200"]));

    // 2. draft -> no userFraction
    opts.play_status_override = Some(PlayReleaseStatus::Draft);
    let draft = build_track_release_payload(&cfg, &opts, &vcs).unwrap();
    assert_eq!(draft["releases"][0]["status"], json!("draft"));
    assert!(draft["releases"][0].get("userFraction").is_none());

    // 3. inProgress with strict partial rollout (0.1) -> includes userFraction
    cfg.rollout_bps = Some(1000); // 0.1
    opts.play_status_override = Some(PlayReleaseStatus::InProgress);
    let in_prog = build_track_release_payload(&cfg, &opts, &vcs).unwrap();
    assert_eq!(in_prog["releases"][0]["status"], json!("inProgress"));
    assert_eq!(in_prog["releases"][0]["userFraction"], json!(0.1));

    // 4. halted -> explicitly emits "halted", NEVER "completed"!
    cfg.rollout_bps = None;
    opts.play_status_override = Some(PlayReleaseStatus::Halted);
    let halted = build_track_release_payload(&cfg, &opts, &vcs).unwrap();
    assert_eq!(halted["releases"][0]["status"], json!("halted"));
    assert!(halted["releases"][0].get("userFraction").is_none());
    assert_eq!(halted["releases"][0]["versionCodes"], json!(["200"]));

    // Invalid combinations MUST be rejected:
    // a) inProgress without rollout_fraction
    cfg.rollout_bps = None;
    opts.play_status_override = Some(PlayReleaseStatus::InProgress);
    let err = resolve_play_release_status(&cfg, &opts).unwrap_err();
    assert!(err.contains("inProgress") && err.contains("--rollout"), "{err}");

    // b) inProgress with rollout_fraction == 1.0
    cfg.rollout_bps = Some(10_000);
    let err = resolve_play_release_status(&cfg, &opts).unwrap_err();
    assert!(err.contains("inProgress") && err.contains("1"), "{err}");

    // c) completed with partial rollout_fraction 0.25
    cfg.rollout_bps = Some(2500);
    opts.play_status_override = Some(PlayReleaseStatus::Completed);
    let err = resolve_play_release_status(&cfg, &opts).unwrap_err();
    assert!(err.contains("completed"), "{err}");

    // d) draft with partial rollout_fraction 0.25
    opts.play_status_override = Some(PlayReleaseStatus::Draft);
    let err = resolve_play_release_status(&cfg, &opts).unwrap_err();
    assert!(err.contains("draft"), "{err}");

    // e) halted with partial rollout_fraction 0.25
    opts.play_status_override = Some(PlayReleaseStatus::Halted);
    let err = resolve_play_release_status(&cfg, &opts).unwrap_err();
    assert!(err.contains("halted"), "{err}");

    // f) halted without version_codes
    cfg.rollout_bps = None;
    let err = build_track_release_payload(&cfg, &opts, &[]).unwrap_err();
    assert!(err.contains("--version-code"), "{err}");
}

#[test]
fn google_play_halted_status_halts_explicit_version_code_and_rejects_missing_version_code() {
    let env = sa_env();
    let provider = GooglePlayDeployProvider {
        now_epoch_override: Some(1_700_000_000),
        ..GooglePlayDeployProvider::new()
    };

    // Missing --version-code must fail BEFORE calling any API!
    let mut opts = DeployOptions::new(NvManifest::default(), "com.acme.app", "Acme", "2.0.0");
    opts.play_status_override = Some(PlayReleaseStatus::Halted);
    opts.retry_policy = zero_retry();
    let mut mock_fail = MockHttpTransport::new();
    let err = provider.deploy(&opts, &env, &mut mock_fail).unwrap_err();
    assert!(err.contains("--version-code"), "{err}");
    assert!(mock_fail.requests().is_empty(), "must fail before calling Google Play API");

    // With explicit --version-code 30100 -> opens edit, PUTs track with status="halted", commits!
    opts.play_version_codes = vec![30100];
    let mut mock = MockHttpTransport::new();
    mock.push_json(200, &json!({"access_token": "tok"}), vec![])
        .push_json(200, &json!({"id": "edit-halt"}), vec![])
        .push_json(200, &json!({"track": "internal"}), vec![])
        .push_json(200, &json!({"id": "edit-halt"}), vec![]);

    let out = provider.deploy(&opts, &env, &mut mock).unwrap();
    assert_eq!(out.external_id.as_deref(), Some("edit-halt"));
    assert!(out.uploaded.is_empty());
    assert_eq!(mock.requests().len(), 4);
    let track_body: Value = match &mock.requests()[2].body {
        RequestBody::Bytes(b) => serde_json::from_slice(b).unwrap(),
        other => panic!("expected bytes body, got {other:?}"),
    };
    assert_eq!(track_body["releases"][0]["status"], json!("halted"));
    assert_eq!(track_body["releases"][0]["versionCodes"], json!(["30100"]));
    assert!(track_body["releases"][0].get("userFraction").is_none());
}

#[test]
fn play_rollout_bps_rejects_boundary_rounding_to_zero_or_completed() {
    assert_eq!(parse_play_rollout_bps(0.5).unwrap(), 5000);
    assert_eq!(parse_play_rollout_bps(1.0).unwrap(), 10_000);
    assert_eq!(parse_play_rollout_bps(0.0001).unwrap(), 1);
    assert_eq!(parse_play_rollout_bps(0.9999).unwrap(), 9999);

    let err_hi = parse_play_rollout_bps(0.99999).unwrap_err();
    assert!(err_hi.contains("10000"), "{err_hi}");
    let err_lo = parse_play_rollout_bps(0.00001).unwrap_err();
    assert!(err_lo.contains("0 basis points"), "{err_lo}");
    assert!(parse_play_rollout_bps(0.0).is_err());
    assert!(parse_play_rollout_bps(-0.1).is_err());
    assert!(parse_play_rollout_bps(1.1).is_err());
    assert!(parse_play_rollout_bps(f64::NAN).is_err());
}

#[test]
fn google_play_rejects_apk_and_aab_containing_request_install_packages_before_api_call() {
    let dir = tempfile::tempdir().unwrap();
    let clean_apk = dir.path().join("clean.apk");
    let metadata_only_apk = dir.path().join("meta-only.apk");
    let dirty_apk_utf8 = dir.path().join("dirty-utf8.apk");
    let dirty_apk_utf16 = dir.path().join("dirty-utf16.apk");
    let clean_aab = dir.path().join("clean.aab");
    let metadata_only_aab = dir.path().join("meta-only.aab");
    let dirty_aab = dir.path().join("dirty.aab");

    let axml_clean = build_axml_manifest("uses-permission", "name", "android.permission.INTERNET", true);
    let axml_meta = build_axml_manifest("meta-data", "value", "android.permission.REQUEST_INSTALL_PACKAGES", true);
    let axml_dirty_utf8 =
        build_axml_manifest("uses-permission", "name", "android.permission.REQUEST_INSTALL_PACKAGES", true);
    let axml_dirty_utf16 =
        build_axml_manifest("uses-permission", "name", "android.permission.REQUEST_INSTALL_PACKAGES", false);

    let proto_clean = build_proto_manifest("uses-permission", "name", "android.permission.INTERNET");
    let proto_meta = build_proto_manifest("meta-data", "value", "android.permission.REQUEST_INSTALL_PACKAGES");
    let proto_dirty =
        build_proto_manifest("uses-permission", "name", "android.permission.REQUEST_INSTALL_PACKAGES");

    write_synthetic_archive(&clean_apk, "AndroidManifest.xml", &axml_clean);
    write_synthetic_archive(&metadata_only_apk, "AndroidManifest.xml", &axml_meta);
    write_synthetic_archive(&dirty_apk_utf8, "AndroidManifest.xml", &axml_dirty_utf8);
    write_synthetic_archive(&dirty_apk_utf16, "AndroidManifest.xml", &axml_dirty_utf16);
    write_synthetic_archive(&clean_aab, "base/manifest/AndroidManifest.xml", &proto_clean);
    write_synthetic_archive(&metadata_only_aab, "base/manifest/AndroidManifest.xml", &proto_meta);
    write_synthetic_archive(&dirty_aab, "base/manifest/AndroidManifest.xml", &proto_dirty);

    assert!(inspect_play_artifact_manifest(&clean_apk, PlayArtifactKind::Apk).is_ok());
    assert!(
        inspect_play_artifact_manifest(&metadata_only_apk, PlayArtifactKind::Apk).is_ok(),
        "unrelated <meta-data> string in AXML must not false-positive"
    );
    assert!(inspect_play_artifact_manifest(&clean_aab, PlayArtifactKind::Bundle).is_ok());
    assert!(
        inspect_play_artifact_manifest(&metadata_only_aab, PlayArtifactKind::Bundle).is_ok(),
        "unrelated <meta-data> string in Protobuf manifest must not false-positive"
    );
    // Plain XML comment containing the permission string must not false-positive either.
    assert!(!manifest_bytes_contain_request_install_packages(
        b"<manifest><!-- android.permission.REQUEST_INSTALL_PACKAGES --><uses-permission android:name=\"android.permission.INTERNET\"/></manifest>"
    ));
    assert!(inspect_play_artifact_manifest(&dirty_apk_utf8, PlayArtifactKind::Apk)
        .unwrap_err()
        .contains("REQUEST_INSTALL_PACKAGES"));
    assert!(inspect_play_artifact_manifest(&dirty_apk_utf16, PlayArtifactKind::Apk)
        .unwrap_err()
        .contains("REQUEST_INSTALL_PACKAGES"));
    assert!(inspect_play_artifact_manifest(&dirty_aab, PlayArtifactKind::Bundle)
        .unwrap_err()
        .contains("REQUEST_INSTALL_PACKAGES"));
    assert!(manifest_bytes_contain_request_install_packages(&axml_dirty_utf16));

    // Dynamic feature module manifest containing REQUEST_INSTALL_PACKAGES MUST also be rejected
    // even when `base/manifest/AndroidManifest.xml` is completely clean!
    let dirty_feature_aab = dir.path().join("dirty-feature.aab");
    write_zip_entries(
        &[
            ZipEntryInput {
                path: "base/manifest/AndroidManifest.xml".to_owned(),
                data: proto_clean.clone(),
                unix_mode: 0o100_644,
                compression: ZipCompression::Deflate,
            },
            ZipEntryInput {
                path: "dynamic_updater/manifest/AndroidManifest.xml".to_owned(),
                data: proto_dirty,
                unix_mode: 0o100_644,
                compression: ZipCompression::Deflate,
            },
        ],
        &dirty_feature_aab,
    )
    .unwrap();
    let feat_err =
        inspect_play_artifact_manifest(&dirty_feature_aab, PlayArtifactKind::Bundle).unwrap_err();
    assert!(
        feat_err.contains("REQUEST_INSTALL_PACKAGES")
            && feat_err.contains("dynamic_updater/manifest/AndroidManifest.xml"),
        "{feat_err}"
    );

    // An `.aab` missing `base/manifest/AndroidManifest.xml` MUST be rejected even if a dynamic
    // feature module manifest is present!
    let missing_base_aab = dir.path().join("missing-base.aab");
    write_synthetic_archive(
        &missing_base_aab,
        "feature_only/manifest/AndroidManifest.xml",
        &proto_clean,
    );
    let base_err =
        inspect_play_artifact_manifest(&missing_base_aab, PlayArtifactKind::Bundle).unwrap_err();
    assert!(base_err.contains("base/manifest/AndroidManifest.xml"), "{base_err}");

    // Full deploy must reject dirty AAB BEFORE making a single HTTP call!
    let mut opts = DeployOptions::new(NvManifest::default(), "com.acme.app", "Acme", "1.0.0");
    opts.artifacts = vec![DeployArtifact::from_path(&dirty_aab).unwrap()];
    let mut mock = MockHttpTransport::new();
    let err = GooglePlayDeployProvider::new()
        .deploy(&opts, &sa_env(), &mut mock)
        .unwrap_err();
    assert!(err.contains("REQUEST_INSTALL_PACKAGES"), "{err}");
    assert!(mock.requests().is_empty(), "must reject BEFORE calling Google Play API");
}

#[test]
fn google_play_resumable_upload_handles_chunking_partial_308_range_and_location_redaction() {
    assert_eq!(parse_resumable_next_offset(Some("bytes=0-3")).unwrap(), Some(4));
    assert_eq!(parse_resumable_next_offset(None).unwrap(), None);
    assert!(parse_resumable_next_offset(Some("items=0-3")).is_err());

    let dir = tempfile::tempdir().unwrap();
    let aab = dir.path().join("large-app.aab");
    write_synthetic_archive(
        &aab,
        "base/manifest/AndroidManifest.xml",
        &build_proto_manifest(
            "uses-permission",
            "name",
            "android.permission.INTERNET-padding-for-multi-chunk-resumable-upload-verification",
        ),
    );
    let total_len = fs::metadata(&aab).unwrap().len();
    assert!(total_len > 64, "expected zip > 64 bytes, got {total_len}");
    let chunk_size: usize = 64;

    let mut opts = DeployOptions::new(NvManifest::default(), "com.acme.app", "Acme", "4.0.0");
    opts.artifacts = vec![DeployArtifact::from_path(&aab).unwrap()];
    opts.retry_policy = zero_retry();

    let provider = GooglePlayDeployProvider {
        now_epoch_override: Some(1_700_000_000),
        resumable_threshold_bytes: 16,
        resumable_chunk_size_bytes: chunk_size,
        ..GooglePlayDeployProvider::new()
    };

    let session_uri = "https://androidpublisher.googleapis.com/upload/session?upload_id=SECRET_RESUMABLE_ID";
    let mut mock = MockHttpTransport::new();
    // 1. OAuth token
    mock.push_json(200, &json!({"access_token": "ya29.tok"}), vec![])
        // 2. POST edits
        .push_json(200, &json!({"id": "edit-res"}), vec![])
        // 3. POST bundles?uploadType=resumable -> 200 with Location
        .push_json(200, &Value::Null, vec![("Location".to_owned(), session_uri.to_owned())]);

    // Simulate server accepting only first 40 bytes on chunk 1 (partial commit 308), then
    // remaining chunks cleanly until final 200!
    let mut expected_ranges = Vec::new();
    let mut offset = 0u64;
    let mut first = true;
    while offset < total_len {
        let end = (offset + chunk_size as u64).min(total_len) - 1;
        expected_ranges.push(format!("bytes {offset}-{end}/{total_len}"));
        if end + 1 >= total_len {
            mock.push_json(200, &json!({"versionCode": 40000}), vec![]);
            break;
        }
        let ack_end = if first {
            first = false;
            offset + 39
        } else {
            end
        };
        mock.push_json(308, &Value::Null, vec![("Range".to_owned(), format!("bytes=0-{ack_end}"))]);
        offset = ack_end + 1;
    }

    // Track PUT + commit POST
    mock.push_json(200, &json!({"track": "internal"}), vec![])
        .push_json(200, &json!({"id": "edit-res"}), vec![]);

    let out = provider.deploy(&opts, &sa_env(), &mut mock).unwrap();
    assert_eq!(out.uploaded, vec!["large-app.aab (versionCode=40000)"]);
    assert_eq!(mock.remaining(), 0);

    // Verify initiation request
    let init_req = &mock.requests()[2];
    assert_eq!(init_req.method, HttpMethod::Post);
    assert!(init_req.url.ends_with("/edits/edit-res/bundles?uploadType=resumable"));
    assert!(init_req
        .headers
        .iter()
        .any(|(k, v)| k == "X-Upload-Content-Length" && v == &total_len.to_string()));

    // Verify every chunk PUT sent the exact Content-Range (including partial 308 resume at byte 40!)
    for (idx, exp_range) in expected_ranges.iter().enumerate() {
        let req = &mock.requests()[3 + idx];
        assert_eq!(req.method, HttpMethod::Put);
        assert_eq!(req.url, session_uri);
        assert!(
            req.headers.iter().any(|(k, v)| k == "Content-Range" && v == exp_range),
            "chunk {idx} missing expected Content-Range '{exp_range}': {:?}",
            req.headers
        );
    }

    // Mid-upload failure must redact upload_id from Location URI and DELETE uncommitted edit!
    let mut fail_mock = MockHttpTransport::new();
    fail_mock
        .push_json(200, &json!({"access_token": "ya29.tok"}), vec![])
        .push_json(200, &json!({"id": "edit-fail"}), vec![])
        .push_json(200, &Value::Null, vec![("Location".to_owned(), session_uri.to_owned())])
        .push_json(400, &json!({"error": {"message": format!("Bad chunk at {session_uri}")}}), vec![])
        .push_json(204, &Value::Null, vec![]);

    let err = provider.deploy(&opts, &sa_env(), &mut fail_mock).unwrap_err();
    assert!(!err.contains("SECRET_RESUMABLE_ID"), "session URI secret leaked: {err}");
    assert!(err.contains("<redacted-query>"), "{err}");
    assert_eq!(fail_mock.requests().last().unwrap().method, HttpMethod::Delete);
}
