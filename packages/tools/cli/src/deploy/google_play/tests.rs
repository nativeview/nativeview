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
use crate::net::{HttpBody, HttpMethod, MapEnv, MockHttpTransport, RetryPolicy};
use crate::release::encode_pem_block;

use super::inspect::{
    inspect_play_artifact_manifest, manifest_bytes_contain_request_install_packages,
    PlayArtifactKind,
};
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

fn utf16le_bytes(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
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
        HttpBody::Bytes(b) => serde_json::from_slice(b).unwrap(),
        other => panic!("expected bytes body, got {other:?}"),
    };
    assert_eq!(track_body["releases"][0]["status"], json!("halted"));
    assert_eq!(track_body["releases"][0]["versionCodes"], json!(["30100"]));
    assert!(track_body["releases"][0].get("userFraction").is_none());
}

#[test]
fn google_play_rejects_apk_and_aab_containing_request_install_packages_before_api_call() {
    let dir = tempfile::tempdir().unwrap();
    let clean_apk = dir.path().join("clean.apk");
    let dirty_apk_utf8 = dir.path().join("dirty-utf8.apk");
    let dirty_apk_utf16 = dir.path().join("dirty-utf16.apk");
    let clean_aab = dir.path().join("clean.aab");
    let dirty_aab = dir.path().join("dirty.aab");

    write_synthetic_archive(
        &clean_apk,
        "AndroidManifest.xml",
        b"\x03\x00\x08\x00android.permission.INTERNET\x00",
    );
    write_synthetic_archive(
        &dirty_apk_utf8,
        "AndroidManifest.xml",
        b"\x03\x00\x08\x00android.permission.REQUEST_INSTALL_PACKAGES\x00",
    );
    let mut utf16_axml = vec![0x03, 0x00, 0x08, 0x00];
    utf16_axml.extend_from_slice(&utf16le_bytes("android.permission.REQUEST_INSTALL_PACKAGES"));
    write_synthetic_archive(&dirty_apk_utf16, "AndroidManifest.xml", &utf16_axml);

    write_synthetic_archive(
        &clean_aab,
        "base/manifest/AndroidManifest.xml",
        b"\x0a\x10android.permission.INTERNET",
    );
    write_synthetic_archive(
        &dirty_aab,
        "base/manifest/AndroidManifest.xml",
        b"\x0a\x2bandroid.permission.REQUEST_INSTALL_PACKAGES",
    );

    assert!(inspect_play_artifact_manifest(&clean_apk, PlayArtifactKind::Apk).is_ok());
    assert!(inspect_play_artifact_manifest(&clean_aab, PlayArtifactKind::Bundle).is_ok());
    assert!(inspect_play_artifact_manifest(&dirty_apk_utf8, PlayArtifactKind::Apk)
        .unwrap_err()
        .contains("REQUEST_INSTALL_PACKAGES"));
    assert!(inspect_play_artifact_manifest(&dirty_apk_utf16, PlayArtifactKind::Apk)
        .unwrap_err()
        .contains("REQUEST_INSTALL_PACKAGES"));
    assert!(inspect_play_artifact_manifest(&dirty_aab, PlayArtifactKind::Bundle)
        .unwrap_err()
        .contains("REQUEST_INSTALL_PACKAGES"));
    assert!(manifest_bytes_contain_request_install_packages(&utf16_axml));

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
        b"clean-proto-manifest-payload-with-enough-bytes-for-multi-chunk-resumable-upload",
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
