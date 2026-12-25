//! Unit tests for the S3 / Cloudflare R2 / MinIO deployment provider (`deploy::s3`).

use std::fs;
use std::time::Duration;

use nativeview_cli::manifest::NvManifest;
use serde_json::json;

use crate::net::{HttpBody, HttpMethod, MapEnv, MockHttpTransport, RetryPolicy};

use super::s3::{
    build_s3_object_url, deploy_s3, deploy_s3_with_clock, S3DeployProvider,
    DEFAULT_IMMUTABLE_CACHE_CONTROL, DEFAULT_MANIFEST_CACHE_CONTROL,
};
use super::{DeployArtifact, DeployOptions, DeployProvider};

fn zero_delay_retry() -> RetryPolicy {
    RetryPolicy { max_attempts: 3, base_delay: Duration::ZERO, max_delay: Duration::ZERO }
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

#[test]
fn s3_atomic_cutover_uploads_immutable_payloads_first_and_mutable_feeds_last() {
    let dir = tempfile::tempdir().unwrap();
    let latest = dir.path().join("latest.json");
    let ota = dir.path().join("ota-manifest.json");
    let appcast = dir.path().join("appcast.xml");
    let appinstaller = dir.path().join("Acme.appinstaller");
    let sw = dir.path().join("sw-manifest.json");
    let dmg = dir.path().join("Acme-1.0.0.dmg");
    let sig = dir.path().join("Acme-1.0.0.dmg.sig");
    let delta = dir.path().join("Acme-0.9.0-to-1.0.0.nvdelta");
    let sums = dir.path().join("SHA256SUMS.txt");

    for p in [&latest, &ota, &appcast, &appinstaller, &sw, &dmg, &sig, &delta, &sums] {
        fs::write(p, b"payload-content").unwrap();
    }

    let manifest = NvManifest::parse_toml(
        r#"
        [deploy.s3]
        bucket_env = "R2_BUCKET"
        endpoint_env = "R2_ENDPOINT"
        region = "auto"
        prefix = "releases/acme"
        path_style = true
        access_key_id_env = "R2_AK"
        secret_access_key_env = "R2_SK"
        session_token_env = "R2_STS"
        "#,
    )
    .unwrap();

    // Deliberately put mutable feeds FIRST in input order to prove S3 reorders them LAST!
    let mut opts = DeployOptions::new(manifest, "com.acme.app", "Acme", "1.0.0");
    opts.artifacts = vec![
        DeployArtifact::from_path(&latest).unwrap(),
        DeployArtifact::from_path(&appcast).unwrap(),
        DeployArtifact::from_path(&ota).unwrap(),
        DeployArtifact::from_path(&sw).unwrap(),
        DeployArtifact::from_path(&appinstaller).unwrap(),
        DeployArtifact::from_path(&delta).unwrap(),
        DeployArtifact::from_path(&dmg).unwrap(),
        DeployArtifact::from_path(&sig).unwrap(),
        DeployArtifact::from_path(&sums).unwrap(),
    ];
    opts.retry_policy = zero_delay_retry();

    let env = MapEnv::from_pairs(&[
        ("R2_BUCKET", "acme-cdn"),
        ("R2_ENDPOINT", "https://r2.example.com"),
        ("R2_AK", "AKIA_TEST_ACCESS_KEY"),
        ("R2_SK", "SECRET_TEST_ACCESS_KEY_999"),
        ("R2_STS", "SESSION_TOKEN_TEMP_123"),
    ]);

    let mut mock = MockHttpTransport::new();
    for _ in 0..9 {
        mock.push_json(200, &json!(null), vec![]);
    }

    let out = deploy_s3(&opts, &env, &mut mock, Some("20261225T120000Z")).unwrap();
    assert_eq!(out.uploaded.len(), 9);
    assert_eq!(mock.requests().len(), 9);

    // First 4 uploads MUST be immutable versioned payloads.
    let expected_immutable = [
        "releases/acme/1.0.0/Acme-0.9.0-to-1.0.0.nvdelta",
        "releases/acme/1.0.0/Acme-1.0.0.dmg",
        "releases/acme/1.0.0/Acme-1.0.0.dmg.sig",
        "releases/acme/1.0.0/SHA256SUMS.txt",
    ];
    for (idx, expected_key) in expected_immutable.iter().enumerate() {
        let req = &mock.requests()[idx];
        assert_eq!(req.method, HttpMethod::Put);
        assert_eq!(req.url, format!("https://r2.example.com/acme-cdn/{expected_key}"));
        assert_eq!(header_value(&req.headers, "Cache-Control"), Some(DEFAULT_IMMUTABLE_CACHE_CONTROL));
        assert!(matches!(req.body, HttpBody::File(_)));
        // Auth & STS token must ONLY be in secret_headers and signed in SigV4.
        assert!(!req.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("authorization")));
        assert!(!req.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("x-amz-security-token")));
        let auth = req
            .secret_headers
            .iter()
            .find(|(k, _)| k == "Authorization")
            .unwrap()
            .1
            .expose_secret();
        assert!(auth.starts_with("AWS4-HMAC-SHA256 Credential=AKIA_TEST_ACCESS_KEY/20261225/auto/s3/aws4_request"));
        assert!(auth.contains("x-amz-security-token"), "{auth}");
        assert!(req.secret_headers.iter().any(|(k, _)| k == "x-amz-security-token"));
    }

    // Last 5 uploads MUST be mutable feeds at prefix root with must-revalidate Cache-Control.
    let expected_mutable = [
        "releases/acme/Acme.appinstaller",
        "releases/acme/appcast.xml",
        "releases/acme/latest.json",
        "releases/acme/ota-manifest.json",
        "releases/acme/sw-manifest.json",
    ];
    for (offset, expected_key) in expected_mutable.iter().enumerate() {
        let req = &mock.requests()[4 + offset];
        assert_eq!(req.url, format!("https://r2.example.com/acme-cdn/{expected_key}"));
        assert_eq!(header_value(&req.headers, "Cache-Control"), Some(DEFAULT_MANIFEST_CACHE_CONTROL));
    }
}

#[test]
fn s3_aborts_before_mutable_manifests_when_immutable_upload_fails() {
    let dir = tempfile::tempdir().unwrap();
    let dmg = dir.path().join("Acme-1.0.0.dmg");
    let latest = dir.path().join("latest.json");
    fs::write(&dmg, b"binary-bytes").unwrap();
    fs::write(&latest, br#"{"version":"1.0.0"}"#).unwrap();

    let manifest = NvManifest::parse_toml(
        r#"
        [deploy.s3]
        region = "us-east-1"
        path_style = false
        cache_control_immutable = "public, max-age=86400, immutable"
        cache_control_manifest = "no-cache, must-revalidate"
        "#,
    )
    .unwrap();
    let mut opts = DeployOptions::new(manifest, "com.acme.app", "Acme", "1.0.0");
    opts.artifacts = vec![
        DeployArtifact::from_path(&latest).unwrap(),
        DeployArtifact::from_path(&dmg).unwrap(),
    ];
    opts.retry_policy = zero_delay_retry();

    let secret_key = "SUPER_SECRET_S3_KEY_000";
    let env = MapEnv::from_pairs(&[
        ("NV_S3_BUCKET", "acme-prod"),
        ("NV_S3_ACCESS_KEY_ID", "AKIA_PROD_ID"),
        ("NV_S3_SECRET_ACCESS_KEY", secret_key),
    ]);

    let mut mock = MockHttpTransport::new();
    // Immutable binary fails with 403 (echoing secret key to verify redaction).
    mock.push_json(403, &json!({"error": format!("AccessDenied for {secret_key}")}), vec![]);

    let err = deploy_s3(&opts, &env, &mut mock, Some("20261225T120000Z")).unwrap_err();
    // Only 1 request was made (the failed binary); latest.json was NEVER uploaded!
    assert_eq!(mock.requests().len(), 1);
    assert!(mock.requests()[0].url.contains("Acme-1.0.0.dmg"));
    assert_eq!(
        mock.requests()[0].url,
        "https://acme-prod.s3.us-east-1.amazonaws.com/1.0.0/Acme-1.0.0.dmg"
    );
    assert_eq!(
        header_value(&mock.requests()[0].headers, "Cache-Control"),
        Some("public, max-age=86400, immutable")
    );
    assert!(!err.contains(secret_key), "secret leaked in error: {err}");
    assert!(err.contains("<redacted:NV_S3_SECRET_ACCESS_KEY>"), "{err}");

    // Dry-run plan must also never leak credentials.
    let plan = S3DeployProvider::new().plan(&opts, &env).unwrap();
    let plan_str = format!("{plan:?}");
    assert!(!plan_str.contains(secret_key), "{plan_str}");
    assert!(!plan_str.contains("AKIA_PROD_ID"), "{plan_str}");
    assert!(plan_str.contains("no-cache, must-revalidate"), "{plan_str}");
}

#[test]
fn s3_retries_transient_503_and_handles_path_and_vhost_urls() {
    assert_eq!(
        build_s3_object_url("https://s3.us-east-1.amazonaws.com", "my-bucket", "a/b.dmg", false)
            .unwrap(),
        "https://my-bucket.s3.us-east-1.amazonaws.com/a/b.dmg"
    );
    assert_eq!(
        build_s3_object_url("http://127.0.0.1:9000", "my-bucket", "a/b.dmg", true).unwrap(),
        "http://127.0.0.1:9000/my-bucket/a/b.dmg"
    );

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("latest.json");
    fs::write(&file, b"{}").unwrap();

    let manifest = NvManifest::parse_toml(
        r#"
        [deploy.s3]
        region = "us-east-1"
        path_style = true
        "#,
    )
    .unwrap();
    let mut opts = DeployOptions::new(manifest, "com.acme.app", "Acme", "1.0.0");
    opts.artifacts = vec![DeployArtifact::from_path(&file).unwrap()];
    opts.retry_policy = zero_delay_retry();

    let env = MapEnv::from_pairs(&[
        ("NV_S3_BUCKET", "bkt"),
        ("NV_S3_ENDPOINT", "http://127.0.0.1:9000"),
        ("NV_S3_ACCESS_KEY_ID", "minioadmin"),
        ("NV_S3_SECRET_ACCESS_KEY", "miniosecret"),
    ]);

    let mut mock = MockHttpTransport::new();
    mock.push_json(503, &json!({"error": "SlowDown"}), vec![])
        .push_json(200, &json!(null), vec![]);

    let out = deploy_s3(&opts, &env, &mut mock, Some("20261225T120000Z")).unwrap();
    assert_eq!(out.uploaded, vec!["latest.json"]);
    assert_eq!(mock.requests().len(), 2);
}

#[test]
fn s3_computes_fresh_amz_date_per_uploaded_object() {
    let dir = tempfile::tempdir().unwrap();
    let dmg = dir.path().join("Acme-1.0.0.dmg");
    let latest = dir.path().join("latest.json");
    fs::write(&dmg, b"dmg-payload").unwrap();
    fs::write(&latest, br#"{"version":"1.0.0"}"#).unwrap();

    let manifest = NvManifest::parse_toml(
        r#"
        [deploy.s3]
        region = "us-east-1"
        path_style = true
        "#,
    )
    .unwrap();
    let mut opts = DeployOptions::new(manifest, "com.acme.app", "Acme", "1.0.0");
    opts.artifacts = vec![
        DeployArtifact::from_path(&latest).unwrap(),
        DeployArtifact::from_path(&dmg).unwrap(),
    ];
    opts.retry_policy = zero_delay_retry();

    let env = MapEnv::from_pairs(&[
        ("NV_S3_BUCKET", "bkt"),
        ("NV_S3_ENDPOINT", "https://r2.example.com"),
        ("NV_S3_ACCESS_KEY_ID", "AK"),
        ("NV_S3_SECRET_ACCESS_KEY", "SK"),
    ]);

    let mut mock = MockHttpTransport::new();
    mock.push_json(200, &json!(null), vec![])
        .push_json(200, &json!(null), vec![]);

    let mut ticks = ["20261225T120000Z", "20261225T121530Z"].into_iter();
    deploy_s3_with_clock(&opts, &env, &mut mock, || ticks.next().unwrap().to_owned()).unwrap();

    assert_eq!(header_value(&mock.requests()[0].headers, "x-amz-date"), Some("20261225T120000Z"));
    assert_eq!(header_value(&mock.requests()[1].headers, "x-amz-date"), Some("20261225T121530Z"));
}
