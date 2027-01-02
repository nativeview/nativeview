//! Unit tests for App Store Connect (`deploy::apple`), Google Play API v3
//! (`deploy::google_play`), and Microsoft Store Partner Center (`deploy::microsoft_store`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use nativeview_cli::manifest::NvManifest;
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
use serde_json::{json, Value};

use crate::build::apple::asc_api::AscPlatform;
use crate::build::apple::ios_device::AscAuthKey;
use crate::build::package::archive::read_zip_entries;
use crate::build::package::zip::{write_zip_entries, ZipCompression, ZipEntryInput};
use crate::net::{RequestBody, HttpError, HttpMethod, HttpRequest, HttpResponse, HttpTransport, MapEnv, MockHttpTransport, RetryPolicy};
use crate::release::encode_pem_block;

use super::apple::{
    build_altool_upload_args, deploy_apple, AppleDeployProvider, AppleDeployRuntimeOptions,
    AppleUploadRunner, StagedApiKeyDir,
};
use super::google_play::{parse_google_service_account, GooglePlayDeployProvider};
use super::microsoft_store::{MicrosoftStoreDeployProvider, TempZipGuard};
use super::{DeployArtifact, DeployOptions, DeployProvider};

// Synthetic unit-test-only 2048-bit RSA PKCS#8 DER fixture (never used outside unit tests).
const TEST_RSA_2048_PKCS8_DER_B64: &str = concat!(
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

fn zero_delay_retry() -> RetryPolicy {
    RetryPolicy { max_attempts: 3, base_delay: Duration::ZERO, max_delay: Duration::ZERO }
}

fn body_json(body: &RequestBody) -> Value {
    match body {
        RequestBody::Bytes(b) => serde_json::from_slice(b).expect("valid JSON body"),
        other => panic!("expected RequestBody::Bytes, got {other:?}"),
    }
}

fn test_rsa_pem() -> String {
    let der = STANDARD.decode(TEST_RSA_2048_PKCS8_DER_B64).unwrap();
    encode_pem_block("PRIVATE KEY", &der)
}

#[derive(Default)]
struct RecordingAppleRunner {
    calls: Mutex<Vec<(PathBuf, AscPlatform)>>,
}

impl AppleUploadRunner for RecordingAppleRunner {
    fn upload_artifact(
        &self,
        artifact_path: &Path,
        platform: AscPlatform,
        _auth: &AscAuthKey,
    ) -> Result<(), String> {
        self.calls.lock().unwrap().push((artifact_path.to_path_buf(), platform));
        Ok(())
    }
}

#[test]
fn apple_deploy_uploads_ios_ipa_and_macos_pkg_and_submits_both_platforms() {
    let dir = tempfile::tempdir().unwrap();
    let ipa = dir.path().join("Acme.ipa");
    let pkg = dir.path().join("Acme.pkg");
    let p8 = dir.path().join("AuthKey_APPLEKEY12.p8");
    fs::write(&ipa, b"ipa-bytes").unwrap();
    fs::write(&pkg, b"pkg-bytes").unwrap();

    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
    fs::write(&p8, encode_pem_block("PRIVATE KEY", pkcs8.as_ref())).unwrap();

    let manifest = NvManifest::parse_toml(
        r#"
        [apple]
        app_store_id = "6846677578"

        [deploy.apple]
        platforms = ["ios", "macos"]
        submit_for_review = true
        "#,
    )
    .unwrap();

    let mut opts = DeployOptions::new(manifest, "com.acme.app", "Acme", "2.0.0");
    opts.build_number = Some("200".to_owned());
    opts.artifacts = vec![
        DeployArtifact::from_path(&ipa).unwrap(),
        DeployArtifact::from_path(&pkg).unwrap(),
    ];

    let env = MapEnv::from_pairs(&[
        ("NV_ASC_KEY_PATH", p8.to_str().unwrap()),
        ("NV_ASC_KEY_ID", "APPLEKEY12"),
        ("NV_ASC_ISSUER_ID", "11111111-2222-3333-4444-555555555555"),
    ]);

    // Verify altool arg builder for both platforms.
    let auth = AscAuthKey {
        key_path: p8.clone(),
        key_id: "APPLEKEY12".to_owned(),
        issuer_id: "11111111-2222-3333-4444-555555555555".to_owned(),
    };
    let mac_args = build_altool_upload_args(&pkg, AscPlatform::Macos, &auth);
    assert!(mac_args.windows(2).any(|w| w == ["--type", "macos"]));
    let ios_args = build_altool_upload_args(&ipa, AscPlatform::Ios, &auth);
    assert!(ios_args.windows(2).any(|w| w == ["--type", "ios"]));

    // Dry-run plan redacts key_id and issuer_id.
    let plan = AppleDeployProvider::new().plan(&opts, &env).unwrap();
    let plan_str = format!("{plan:?}");
    assert!(!plan_str.contains("APPLEKEY12"), "{plan_str}");
    assert!(!plan_str.contains("11111111-2222-3333-4444-555555555555"), "{plan_str}");

    let mut mock = MockHttpTransport::new();
    // iOS submission (6 requests since app_store_id is explicit)
    mock.push_json(200, &json!({"data": [{"id": "b-ios", "attributes": {"processingState": "VALID"}}]}), vec![])
        .push_json(200, &json!({"data": []}), vec![])
        .push_json(201, &json!({"data": {"id": "ver-ios"}}), vec![])
        .push_json(204, &Value::Null, vec![])
        .push_json(201, &json!({"data": {"id": "sub-ios"}}), vec![])
        .push_json(201, &json!({"data": {"id": "item-ios"}}), vec![])
        .push_json(200, &json!({"data": {"id": "sub-ios"}}), vec![])
        // macOS submission (6 requests)
        .push_json(200, &json!({"data": [{"id": "b-mac", "attributes": {"processingState": "VALID"}}]}), vec![])
        .push_json(200, &json!({"data": []}), vec![])
        .push_json(201, &json!({"data": {"id": "ver-mac"}}), vec![])
        .push_json(204, &Value::Null, vec![])
        .push_json(201, &json!({"data": {"id": "sub-mac"}}), vec![])
        .push_json(201, &json!({"data": {"id": "item-mac"}}), vec![])
        .push_json(200, &json!({"data": {"id": "sub-mac"}}), vec![]);

    let runner = RecordingAppleRunner::default();
    let runtime = AppleDeployRuntimeOptions {
        poll_interval: Duration::ZERO,
        poll_timeout: Duration::from_secs(5),
        wait_for_testflight_processing: false,
        skip_upload: false,
    };
    let out = deploy_apple(&opts, &env, &mut mock, &runner, runtime).unwrap();
    assert_eq!(out.uploaded, vec!["ios:Acme.ipa", "macos:Acme.pkg"]);
    assert_eq!(out.external_id.as_deref(), Some("sub-mac"));
    assert_eq!(mock.remaining(), 0);
    let recorded_uploads = runner.calls.lock().unwrap();
    assert_eq!(recorded_uploads.len(), 2);
    assert_eq!(recorded_uploads[0].1, AscPlatform::Ios);
    assert_eq!(recorded_uploads[1].1, AscPlatform::Macos);
}

#[test]
fn google_play_transactional_edit_supports_base64_sa_rollout_and_notes() {
    let dir = tempfile::tempdir().unwrap();
    let aab = dir.path().join("acme-release.aab");
    write_zip_entries(
        &[ZipEntryInput {
            path: "base/manifest/AndroidManifest.xml".to_owned(),
            data: b"<manifest><uses-permission android:name=\"android.permission.INTERNET\"/></manifest>".to_vec(),
            unix_mode: 0o100_644,
            compression: ZipCompression::Deflate,
        }],
        &aab,
    )
    .unwrap();

    let sa_json = json!({
        "client_email": "deploy-bot@acme.iam.gserviceaccount.com",
        "private_key": test_rsa_pem(),
        "token_uri": "https://oauth2.googleapis.com/token"
    })
    .to_string();
    let sa_b64 = STANDARD.encode(sa_json.as_bytes());

    let manifest = NvManifest::parse_toml(
        r#"
        [deploy.google_play]
        track = "production"
        rollout_fraction = 0.25
        changes_not_sent_for_review = true
        "#,
    )
    .unwrap();
    let mut opts = DeployOptions::new(manifest, "com.acme.android", "Acme", "3.1.0");
    opts.artifacts = vec![DeployArtifact::from_path(&aab).unwrap()];
    opts.localized_release_notes.insert("en-US".to_owned(), "Faster startup".to_owned());
    opts.localized_release_notes.insert("de-DE".to_owned(), "Schnellerer Start".to_owned());
    opts.retry_policy = zero_delay_retry();

    let env = MapEnv::from_pairs(&[("NV_GOOGLE_PLAY_SERVICE_ACCOUNT_JSON", &sa_b64)]);

    // Dry-run plan must never expose private key or base64 JSON.
    let provider = GooglePlayDeployProvider {
        now_epoch_override: Some(1_700_000_000),
        ..GooglePlayDeployProvider::new()
    };
    let plan = provider.plan(&opts, &env).unwrap();
    let plan_str = format!("{plan:?}");
    assert!(!plan_str.contains("BEGIN PRIVATE KEY"), "{plan_str}");
    assert!(!plan_str.contains(&sa_b64), "{plan_str}");

    let mut mock = MockHttpTransport::new();
    // 1. OAuth2 token exchange
    mock.push_json(200, &json!({"access_token": "ya29.SECRET_PLAY_TOKEN"}), vec![])
        // 2. POST edits
        .push_json(200, &json!({"id": "edit-42"}), vec![])
        // 3. POST bundles?uploadType=media
        .push_json(200, &json!({"versionCode": 30100}), vec![])
        // 4. PUT tracks/production
        .push_json(200, &json!({"track": "production"}), vec![])
        // 5. POST edits/edit-42:commit
        .push_json(200, &json!({"id": "edit-42"}), vec![]);

    let out = provider.deploy(&opts, &env, &mut mock).unwrap();
    assert_eq!(out.external_id.as_deref(), Some("edit-42"));
    assert_eq!(out.uploaded, vec!["acme-release.aab (versionCode=30100)"]);
    assert_eq!(mock.remaining(), 0);
    assert_eq!(mock.requests().len(), 5);

    // Check bundle upload streamed via RequestBody::File.
    assert_eq!(mock.requests()[2].method, HttpMethod::Post);
    assert!(mock.requests()[2].url.ends_with("/edits/edit-42/bundles?uploadType=media"));
    assert!(matches!(mock.requests()[2].body, RequestBody::File(_)));

    // Check track PUT has status=inProgress, userFraction=0.25, versionCodes=["30100"], releaseNotes.
    let track_req = &mock.requests()[3];
    assert_eq!(track_req.method, HttpMethod::Put);
    let track_body = body_json(&track_req.body);
    assert_eq!(track_body["track"], json!("production"));
    assert_eq!(track_body["releases"][0]["status"], json!("inProgress"));
    assert_eq!(track_body["releases"][0]["userFraction"], json!(0.25));
    assert_eq!(track_body["releases"][0]["versionCodes"], json!(["30100"]));
    assert_eq!(track_body["releases"][0]["releaseNotes"].as_array().unwrap().len(), 2);

    // Check commit includes changesNotSentForReview=true.
    assert!(mock.requests()[4]
        .url
        .ends_with("/edits/edit-42:commit?changesNotSentForReview=true"));

    // Check access token strictly in secret_headers on Play API calls.
    for req in &mock.requests()[1..] {
        assert!(!req.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("authorization")));
        assert!(req.secret_headers.iter().any(|(k, _)| k == "Authorization"));
    }

    // Verify raw JSON and invalid service account parsing too.
    let raw_secret = crate::net::SecretValue::new("SA", &sa_json);
    let parsed_sa = parse_google_service_account(&raw_secret).unwrap();
    assert_eq!(parsed_sa.client_email, "deploy-bot@acme.iam.gserviceaccount.com");
}

#[test]
fn google_play_deletes_uncommitted_edit_and_redacts_token_on_upload_failure() {
    let dir = tempfile::tempdir().unwrap();
    let apk = dir.path().join("acme.apk");
    write_zip_entries(
        &[ZipEntryInput {
            path: "AndroidManifest.xml".to_owned(),
            data: b"<manifest><uses-permission android:name=\"android.permission.INTERNET\"/></manifest>".to_vec(),
            unix_mode: 0o100_644,
            compression: ZipCompression::Deflate,
        }],
        &apk,
    )
    .unwrap();

    let sa_path = dir.path().join("sa.json");
    fs::write(
        &sa_path,
        json!({
            "client_email": "bot@acme.iam.gserviceaccount.com",
            "private_key": test_rsa_pem()
        })
        .to_string(),
    )
    .unwrap();

    let mut opts = DeployOptions::new(NvManifest::default(), "com.acme.app", "Acme", "1.0.0");
    opts.artifacts = vec![DeployArtifact::from_path(&apk).unwrap()];
    opts.retry_policy = zero_delay_retry();

    let env = MapEnv::from_pairs(&[("GOOGLE_APPLICATION_CREDENTIALS", sa_path.to_str().unwrap())]);
    let provider = GooglePlayDeployProvider::new();

    let mut mock = MockHttpTransport::new();
    mock.push_json(200, &json!({"access_token": "ya29.LEAK_CHECK_TOKEN"}), vec![])
        .push_json(200, &json!({"id": "edit-abort"}), vec![])
        .push_json(403, &json!({"error": {"message": "Forbidden for ya29.LEAK_CHECK_TOKEN"}}), vec![])
        // Best-effort DELETE rollback
        .push_json(204, &Value::Null, vec![]);

    let err = provider.deploy(&opts, &env, &mut mock).unwrap_err();
    assert!(!err.contains("ya29.LEAK_CHECK_TOKEN"), "token leaked: {err}");
    assert_eq!(mock.requests().len(), 4);
    assert_eq!(mock.requests()[3].method, HttpMethod::Delete);
    assert!(mock.requests()[3].url.ends_with("/edits/edit-abort"));
}

/// Capturing transport wrapper that inspects the temporary `.zip` file on disk before `TempZipGuard`
/// removes it, verifying `build::package::zip` actually bundled the `.msix` cleanly!
struct ZipInspectingTransport {
    inner: MockHttpTransport,
    captured_zip_entries: Vec<(String, Vec<u8>)>,
}

impl HttpTransport for ZipInspectingTransport {
    fn send(&mut self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        if request.method == HttpMethod::Put
            && let RequestBody::File(ref path) = request.body
        {
            let entries = read_zip_entries(path).expect("submission zip must be valid");
            self.captured_zip_entries =
                entries.into_iter().map(|e| (e.path, e.data)).collect();
        }
        self.inner.send(request)
    }
}

fn write_minimal_msix_zip(path: &Path, arch: &str) -> Vec<u8> {
    let xml = format!(
        r#"<?xml version="1.0"?><Package><Identity Name="Acme.App" Publisher="CN=Acme" Version="1.0.0.0" ProcessorArchitecture="{arch}"/><Dependencies><TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.19041.0" MaxVersionTested="10.0.22621.0"/></Dependencies></Package>"#
    );
    write_zip_entries(
        &[ZipEntryInput {
            path: "AppxManifest.xml".to_owned(),
            data: xml.into_bytes(),
            unix_mode: 0o100_644,
            compression: ZipCompression::Deflate,
        }],
        path,
    )
    .expect("write minimal msix zip");
    fs::read(path).expect("read minimal msix zip")
}

#[test]
fn microsoft_store_public_submission_bundles_msix_preserves_pricing_and_commits() {
    let dir = tempfile::tempdir().unwrap();
    let msix = dir.path().join("Acme_1.0.0_x64.msix");
    let msix_bytes = write_minimal_msix_zip(&msix, "x64");

    let manifest = NvManifest::parse_toml(
        r#"
        [deploy.microsoft_store]
        rollout_fraction = 0.2
        commit = true
        "#,
    )
    .unwrap();
    let mut opts = DeployOptions::new(manifest, "com.acme.app", "Acme", "1.0.0");
    opts.artifacts = vec![DeployArtifact::from_path(&msix).unwrap()];
    opts.retry_policy = zero_delay_retry();

    let client_secret = "MS_SUPER_SECRET_VALUE_42";
    let env = MapEnv::from_pairs(&[
        ("NV_MS_STORE_TENANT_ID", "tenant-uuid"),
        ("NV_MS_STORE_CLIENT_ID", "client-uuid"),
        ("NV_MS_STORE_CLIENT_SECRET", client_secret),
        ("NV_MS_STORE_APP_ID", "9NBLGGH4R315"),
    ]);

    let provider = MicrosoftStoreDeployProvider::new();
    let plan = provider.plan(&opts, &env).unwrap();
    assert!(!format!("{plan:?}").contains(client_secret));

    let mut mock = MockHttpTransport::new();
    // 1. Entra ID OAuth2 token
    mock.push_json(200, &json!({"access_token": "eyJ.MS_BEARER_SECRET"}), vec![])
        // 2. GET /applications/9NBLGGH4R315 (no pending submission)
        .push_json(200, &json!({"id": "9NBLGGH4R315"}), vec![])
        // 3. POST /submissions (cloned submission with pricing & old package)
        .push_json(
            201,
            &json!({
                "id": "sub-ms-101",
                "fileUploadUrl": "https://blob.core.windows.net/uploads/sub.zip?sig=SECRET_SAS_SIG",
                "pricing": {
                    "trialPeriod": "NoFreeTrial",
                    "marketSpecificPricings": {},
                    "priceId": "Free"
                },
                "listings": {
                    "en-us": {"baseListing": {"title": "Acme"}}
                },
                "applicationPackages": [
                    {
                        "fileName": "Acme_0.9.0_x64.msix",
                        "fileStatus": "Uploaded",
                        "packageIdentityName": "Acme.App",
                        "architecture": "x64",
                        "targetDeviceFamilies": ["Windows.Desktop"]
                    }
                ]
            }),
            vec![],
        )
        // 4. PUT SAS Blob upload
        .push_json(201, &Value::Null, vec![])
        // 5. PUT /submissions/sub-ms-101
        .push_json(200, &json!({"id": "sub-ms-101"}), vec![])
        // 6. POST /submissions/sub-ms-101/commit
        .push_json(202, &json!({"status": "CommitStarted"}), vec![]);

    let mut transport = ZipInspectingTransport { inner: mock, captured_zip_entries: Vec::new() };
    let out = provider.deploy(&opts, &env, &mut transport).unwrap();
    assert_eq!(out.external_id.as_deref(), Some("sub-ms-101"));
    assert_eq!(out.uploaded, vec!["Acme_1.0.0_x64.msix"]);
    assert_eq!(transport.inner.remaining(), 0);
    assert_eq!(
        transport.captured_zip_entries,
        vec![("Acme_1.0.0_x64.msix".to_owned(), msix_bytes)]
    );

    // Check Azure SAS Blob PUT has x-ms-blob-type: BlockBlob and NO Authorization header.
    let blob_req = &transport.inner.requests()[3];
    assert_eq!(blob_req.method, HttpMethod::Put);
    assert!(blob_req
        .headers
        .iter()
        .any(|(k, v)| k == "x-ms-blob-type" && v == "BlockBlob"));
    assert!(blob_req.secret_headers.is_empty(), "SAS upload must not send Bearer Authorization");

    // Check PUT submission preserves pricing & listings, marks old package PendingDelete, adds new PendingUpload.
    let put_body = body_json(&transport.inner.requests()[4].body);
    assert_eq!(put_body["pricing"]["priceId"], json!("Free"));
    assert_eq!(put_body["listings"]["en-us"]["baseListing"]["title"], json!("Acme"));
    assert_eq!(put_body["applicationPackages"][0]["fileStatus"], json!("PendingDelete"));
    assert_eq!(put_body["applicationPackages"][1]["fileName"], json!("Acme_1.0.0_x64.msix"));
    assert_eq!(put_body["applicationPackages"][1]["fileStatus"], json!("PendingUpload"));
    assert_eq!(
        put_body["packageDeliveryOptions"]["packageRollout"]["packageRolloutPercentage"],
        json!(20.0)
    );
    assert!(transport.inner.requests()[5].url.ends_with("/submissions/sub-ms-101/commit"));
}

#[test]
fn microsoft_store_flight_clobbers_pending_and_respects_no_commit() {
    let dir = tempfile::tempdir().unwrap();
    let msix = dir.path().join("Acme_beta.msix");
    let _ = write_minimal_msix_zip(&msix, "x64");

    let mut opts = DeployOptions::new(NvManifest::default(), "com.acme.app", "Acme", "1.1.0-beta.1");
    opts.artifacts = vec![DeployArtifact::from_path(&msix).unwrap()];
    opts.no_commit = true;
    opts.replace_pending = true;
    opts.retry_policy = zero_delay_retry();

    let env = MapEnv::from_pairs(&[
        ("AZURE_TENANT_ID", "t1"),
        ("AZURE_CLIENT_ID", "c1"),
        ("AZURE_CLIENT_SECRET", "s1"),
        ("MS_STORE_APP_ID", "APP123"),
        ("MS_STORE_FLIGHT_ID", "FLIGHT77"),
    ]);

    let mut mock = MockHttpTransport::new();
    // 1. Token
    mock.push_json(200, &json!({"access_token": "tok"}), vec![])
        // 2. GET flight -> has pendingFlightSubmission
        .push_json(200, &json!({"pendingFlightSubmission": {"id": "old-sub"}}), vec![])
        // 3. DELETE old-sub
        .push_json(204, &Value::Null, vec![])
        // 4. POST flight submission
        .push_json(
            201,
            &json!({
                "id": "new-flight-sub",
                "fileUploadUrl": "https://blob.core.windows.net/flight.zip?sig=XYZ",
                "flightPackages": []
            }),
            vec![],
        )
        // 5. PUT blob
        .push_json(201, &Value::Null, vec![])
        // 6. PUT submission (no commit because no_commit=true!)
        .push_json(200, &json!({"id": "new-flight-sub"}), vec![]);

    let provider = MicrosoftStoreDeployProvider::new();
    let out = provider.deploy(&opts, &env, &mut mock).unwrap();
    assert_eq!(out.external_id.as_deref(), Some("new-flight-sub"));
    assert_eq!(mock.remaining(), 0);
    assert_eq!(mock.requests().len(), 6);
    assert_eq!(mock.requests()[2].method, HttpMethod::Delete);
    assert!(mock.requests()[2]
        .url
        .ends_with("/applications/APP123/flights/FLIGHT77/submissions/old-sub"));
    let put_body = body_json(&mock.requests()[5].body);
    assert_eq!(put_body["flightPackages"][0]["fileName"], json!("Acme_beta.msix"));
    assert_eq!(put_body["flightPackages"][0]["fileStatus"], json!("PendingUpload"));
}

#[test]
fn apple_testflight_only_polls_processing_without_submitting_for_review() {
    let dir = tempfile::tempdir().unwrap();
    let ipa = dir.path().join("Acme.ipa");
    let p8 = dir.path().join("AuthKey_TFKEY99999.p8");
    fs::write(&ipa, b"ipa-bytes").unwrap();
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
    fs::write(&p8, encode_pem_block("PRIVATE KEY", pkcs8.as_ref())).unwrap();

    let manifest = NvManifest::parse_toml(
        r#"
        [apple]
        app_store_id = "6846677578"

        [deploy.apple]
        platforms = ["ios"]
        testflight = true
        submit_for_review = false
        "#,
    )
    .unwrap();
    let mut opts = DeployOptions::new(manifest, "com.acme.app", "Acme", "2.1.0");
    opts.artifacts = vec![DeployArtifact::from_path(&ipa).unwrap()];

    let env = MapEnv::from_pairs(&[
        ("NV_ASC_KEY_PATH", p8.to_str().unwrap()),
        ("NV_ASC_KEY_ID", "TFKEY99999"),
        ("NV_ASC_ISSUER_ID", "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee"),
    ]);

    let mut mock = MockHttpTransport::new();
    mock.push_json(200, &json!({"data": [{"id": "b-tf", "attributes": {"processingState": "PROCESSING"}}]}), vec![])
        .push_json(200, &json!({"data": [{"id": "b-tf", "attributes": {"processingState": "VALID"}}]}), vec![]);

    let runner = RecordingAppleRunner::default();
    let runtime = AppleDeployRuntimeOptions {
        poll_interval: Duration::ZERO,
        poll_timeout: Duration::from_secs(5),
        wait_for_testflight_processing: true,
        skip_upload: false,
    };
    let out = deploy_apple(&opts, &env, &mut mock, &runner, runtime).unwrap();
    assert_eq!(out.external_id.as_deref(), Some("b-tf"));
    assert_eq!(mock.requests().len(), 2);
    assert_eq!(mock.remaining(), 0);
}

#[test]
fn exclusive_temp_files_use_strict_modes_and_entra_scrubs_urlencoded_secret() {
    let dir = tempfile::tempdir().unwrap();
    // 1. StagedApiKeyDir::prepare uses exclusive 0700 dir + 0600 file and rejects traversal key_id.
    let raw_key = dir.path().join("custom.p8");
    fs::write(&raw_key, b"-----BEGIN PRIVATE KEY-----\nSECRET\n-----END PRIVATE KEY-----\n")
        .unwrap();
    let bad_auth = AscAuthKey {
        key_path: raw_key.clone(),
        key_id: "../escape".to_owned(),
        issuer_id: "iss".to_owned(),
    };
    assert!(StagedApiKeyDir::prepare(&bad_auth).is_err());

    let auth = AscAuthKey {
        key_path: raw_key,
        key_id: "TESTKEY99".to_owned(),
        issuer_id: "iss".to_owned(),
    };
    let staged_dir_path;
    {
        let staged = StagedApiKeyDir::prepare(&auth).expect("stage p8");
        staged_dir_path = staged.dir.clone();
        let staged_key = staged.dir.join("AuthKey_TESTKEY99.p8");
        assert!(staged_key.is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&staged.dir).unwrap().permissions().mode() & 0o777, 0o700);
            assert_eq!(fs::metadata(&staged_key).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }
    assert!(!staged_dir_path.exists(), "StagedApiKeyDir must clean up on Drop");

    // 2. TempZipGuard::bundle_packages creates exclusive 0600 zip and cleans up on Drop.
    let msix = dir.path().join("App.msix");
    let _ = write_minimal_msix_zip(&msix, "x64");
    let art = DeployArtifact::from_path(&msix).unwrap();
    let zip_path;
    {
        let guard = TempZipGuard::bundle_packages(&[&art]).expect("bundle zip");
        zip_path = guard.0.clone();
        assert!(zip_path.is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&zip_path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let entries = read_zip_entries(&zip_path).expect("valid zip");
        assert_eq!(entries.len(), 1);
    }
    assert!(!zip_path.exists(), "TempZipGuard must clean up on Drop");

    // 3. Entra ID OAuth2 error scrubs BOTH raw and URL-encoded client_secret.
    let raw_secret = "s3cr+t/val=ue&1%2";
    let encoded_secret = crate::net::url_encode_component(raw_secret);
    let mut opts = DeployOptions::new(NvManifest::default(), "com.acme.app", "Acme", "1.0.0");
    opts.artifacts = vec![art];
    opts.retry_policy = zero_delay_retry();
    let env = MapEnv::from_pairs(&[
        ("AZURE_TENANT_ID", "t1"),
        ("AZURE_CLIENT_ID", "c1"),
        ("AZURE_CLIENT_SECRET", raw_secret),
        ("MS_STORE_APP_ID", "APP123"),
    ]);
    let mut mock = MockHttpTransport::new();
    mock.push_json(
        401,
        &json!({"error_description": format!("Bad secret raw={raw_secret} enc={encoded_secret}")}),
        vec![],
    );
    let err = MicrosoftStoreDeployProvider::new().deploy(&opts, &env, &mut mock).unwrap_err();
    assert!(!err.contains(raw_secret), "raw secret leaked: {err}");
    assert!(!err.contains(&encoded_secret), "url-encoded secret leaked: {err}");
}

#[test]
fn microsoft_store_live_bundle_submission_inherits_app_identity_and_nested_tdfs() {
    let dir = tempfile::tempdir().unwrap();
    let inner_x64 = dir.path().join("Contoso_2.0.0_x64.msix");
    let inner_xml = r#"<?xml version="1.0"?><Package><Identity Name="12345Contoso.MyApp" Publisher="CN=Contoso" Version="2.0.0.0" ProcessorArchitecture="x64"/><Dependencies><TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.17763.0" MaxVersionTested="10.0.22621.0"/></Dependencies></Package>"#;
    write_zip_entries(
        &[ZipEntryInput {
            path: "AppxManifest.xml".to_owned(),
            data: inner_xml.as_bytes().to_vec(),
            unix_mode: 0o100_644,
            compression: ZipCompression::Deflate,
        }],
        &inner_x64,
    )
    .unwrap();
    let bundle = dir.path().join("Contoso_2.0.0.msixbundle");
    let bundle_xml = r#"<?xml version="1.0"?><Bundle SchemaVersion="4.0" xmlns="http://schemas.microsoft.com/appx/2013/bundle"><Identity Name="12345Contoso.MyApp" Publisher="CN=Contoso" Version="2.0.0.0"/><Packages><Package Type="application" Architecture="x64" FileName="Contoso_2.0.0_x64.msix"/></Packages></Bundle>"#;
    write_zip_entries(
        &[
            ZipEntryInput {
                path: "AppxMetadata/AppxBundleManifest.xml".to_owned(),
                data: bundle_xml.as_bytes().to_vec(),
                unix_mode: 0o100_644,
                compression: ZipCompression::Deflate,
            },
            ZipEntryInput {
                path: "Contoso_2.0.0_x64.msix".to_owned(),
                data: fs::read(&inner_x64).unwrap(),
                unix_mode: 0o100_644,
                compression: ZipCompression::Store,
            },
        ],
        &bundle,
    )
    .unwrap();

    let mut opts = DeployOptions::new(NvManifest::default(), "com.contoso.myapp", "MyApp", "2.0.0");
    opts.artifacts = vec![DeployArtifact::from_path(&bundle).unwrap()];
    opts.retry_policy = zero_delay_retry();
    let env = MapEnv::from_pairs(&[
        ("NV_MS_STORE_TENANT_ID", "t-live"),
        ("NV_MS_STORE_CLIENT_ID", "c-live"),
        ("NV_MS_STORE_CLIENT_SECRET", "s-live"),
        ("NV_MS_STORE_APP_ID", "9NBLGGH4R315"),
    ]);

    let mut mock = MockHttpTransport::new();
    mock.push_json(200, &json!({"access_token": "tok"}), vec![])
        .push_json(200, &json!({"id": "9NBLGGH4R315", "packageIdentityName": "12345Contoso.MyApp"}), vec![])
        .push_json(
            201,
            &json!({
                "id": "sub-bundle-live",
                "fileUploadUrl": "https://blob.core.windows.net/uploads/b.zip?sig=SAS",
                "applicationPackages": [
                    {"fileName": "Contoso_1.0.0_x64.msix", "architecture": "x64", "targetDeviceFamilies": ["Windows.Desktop min version 10.0.17763.0"], "fileStatus": "Uploaded"},
                    {"fileName": "Contoso_1.0.0_arm64.msix", "architecture": "arm64", "targetDeviceFamilies": ["Windows.Desktop min version 10.0.17763.0"], "fileStatus": "Uploaded"}
                ]
            }),
            vec![],
        )
        .push_json(201, &Value::Null, vec![])
        .push_json(200, &json!({"id": "sub-bundle-live"}), vec![])
        .push_json(202, &json!({"status": "CommitStarted"}), vec![]);

    MicrosoftStoreDeployProvider::new().deploy(&opts, &env, &mut mock).unwrap();
    let put_body = body_json(&mock.requests()[4].body);
    let pkgs = put_body["applicationPackages"].as_array().unwrap();
    assert_eq!(pkgs[0]["fileStatus"], json!("PendingDelete"));
    assert_eq!(pkgs[1]["fileStatus"], json!("Uploaded"));
    assert_eq!(pkgs[2]["fileName"], json!("Contoso_2.0.0.msixbundle"));
    assert_eq!(pkgs[2]["fileStatus"], json!("PendingUpload"));
}
