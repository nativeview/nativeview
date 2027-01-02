//! Unit tests for the S3 / Cloudflare R2 / MinIO deployment provider (`deploy::s3`).

use std::fs;
use std::time::Duration;

use nativeview_cli::manifest::NvManifest;
use serde_json::json;

use crate::net::{RequestBody, HttpMethod, MapEnv, MockHttpTransport, RetryPolicy};

use super::s3::{
    build_s3_object_url, deploy_s3, deploy_s3_with_clock, S3DeployProvider,
    DEFAULT_IMMUTABLE_CACHE_CONTROL, DEFAULT_MANIFEST_CACHE_CONTROL,
    DEFAULT_WEB_MUTABLE_CACHE_CONTROL,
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
        assert!(matches!(req.body, RequestBody::File(_)));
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

    // Last 5 uploads MUST be mutable feeds at prefix root (native feeds must-revalidate, web
    // sw-manifest.json no-cache).
    let expected_mutable = [
        ("releases/acme/Acme.appinstaller", DEFAULT_MANIFEST_CACHE_CONTROL),
        ("releases/acme/appcast.xml", DEFAULT_MANIFEST_CACHE_CONTROL),
        ("releases/acme/latest.json", DEFAULT_MANIFEST_CACHE_CONTROL),
        ("releases/acme/ota-manifest.json", DEFAULT_MANIFEST_CACHE_CONTROL),
        ("releases/acme/sw-manifest.json", DEFAULT_WEB_MUTABLE_CACHE_CONTROL),
    ];
    for (offset, (expected_key, expected_cc)) in expected_mutable.iter().enumerate() {
        let req = &mock.requests()[4 + offset];
        assert_eq!(req.url, format!("https://r2.example.com/acme-cdn/{expected_key}"));
        assert_eq!(header_value(&req.headers, "Cache-Control"), Some(*expected_cc));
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

#[test]
fn release_manifest_and_ota_urls_match_uploaded_s3_object_keys_one_to_one() {
    use std::collections::BTreeSet;
    use nativeview_assets::{AssetManifest, AssetManifestEntry, ASSET_FLAG_REMOTE};
    use nativeview_hash::sha256_bytes;
    use crate::release::{
        run_delta, run_manifest, run_ota_manifest, sha256_bytes_hex, sha256_file_hex, DeltaOptions,
        ManifestOptions, OtaManifestOptions, ReleasePackageArtifact, ReleasePackageManifest,
        ReleasePublicationLayout, WasmGuestMeta,
    };

    let tmp = tempfile::tempdir().unwrap();
    let env = MapEnv::from_pairs(&[
        ("R2_BUCKET", "acme-cdn"),
        ("R2_ENDPOINT", "https://r2.example.com"),
        ("R2_AK", "AK_TEST"),
        ("R2_SK", "SK_TEST"),
    ]);

    let v1_dir = tmp.path().join("v1");
    let v2_dir = tmp.path().join("v2");
    let delta_dir = tmp.path().join("deltas");
    let publish_dir = tmp.path().join("publish");
    fs::create_dir_all(&v1_dir).unwrap();
    fs::create_dir_all(&v2_dir).unwrap();
    fs::create_dir_all(&publish_dir).unwrap();

    let v1_bin = vec![0x42u8; 4096];
    let mut v2_bin = v1_bin.clone();
    v2_bin[100] = 0x99;
    let v1_path = v1_dir.join("Acme-1.0.0-macos-arm64.tar.zst");
    let v2_path = v2_dir.join("Acme-2.0.0-macos-arm64.tar.zst");
    fs::write(&v1_path, &v1_bin).unwrap();
    fs::write(&v2_path, &v2_bin).unwrap();
    let (v2_sha, v2_size) = sha256_file_hex(&v2_path).unwrap();

    let pkg_json = v2_dir.join("package-artifacts.json");
    fs::write(
        &pkg_json,
        serde_json::to_string_pretty(&ReleasePackageManifest {
            schema_version: 1,
            app_name: "Acme".to_owned(),
            app_id: "com.acme.app".to_owned(),
            version: "2.0.0".to_owned(),
            channel: "beta".to_owned(),
            artifacts: vec![ReleasePackageArtifact {
                format: "tar-zst".to_owned(),
                target: "macos".to_owned(),
                arch: "aarch64".to_owned(),
                path: Some(v2_path.clone()),
                filename: "Acme-2.0.0-macos-arm64.tar.zst".to_owned(),
                sha256: v2_sha,
                size_bytes: v2_size,
                signed: false,
                signature_path: None,
                content_type: Some("application/zstd".to_owned()),
                msix_identity: None,
            }],
        })
        .unwrap(),
    )
    .unwrap();

    let mut dopts = DeltaOptions::batch(&v1_dir, &v2_dir, &delta_dir);
    dopts.verify = true;
    let delta_summary = run_delta(&dopts, &env).unwrap();
    let delta_path = &delta_summary.patches[0].delta_path;
    let delta_name = delta_path.file_name().unwrap().to_str().unwrap();

    // Emit latest.json with {{channel}} template URL!
    let latest_out = publish_dir.join("latest.json");
    let manifest_rep = run_manifest(
        &ManifestOptions {
            package_manifests: vec![pkg_json],
            artifact_dirs: Vec::new(),
            version: Some("2.0.0".to_owned()),
            app_id: None,
            sequence: 5,
            channel: Some("beta".to_owned()),
            base_url: "https://cdn.acme.invalid/releases/{{channel}}".to_owned(),
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            key_id: None,
            delta_dir: Some(delta_dir),
            private_key: None,
            out: latest_out.clone(),
            sparkle: None,
            appinstaller: None,
            sw_manifest: None,
            dry_run: false,
        },
        &env,
    )
    .unwrap();

    // Emit ota-manifest.json with the same {{channel}} template URL!
    let wasm_bytes = b"\x00asm\x01\x00\x00\x00\x00\x04\x02nv1";
    let wasm_path = publish_dir.join("acme_guest.wasm");
    fs::write(&wasm_path, wasm_bytes).unwrap();
    let meta_path = tmp.path().join("wasm-guest-meta.json");
    fs::write(
        &meta_path,
        serde_json::to_string_pretty(&WasmGuestMeta {
            schema_version: 1,
            guest_abi_version: 1,
            table_schema_hash: "0x1234".to_owned(),
            wasm: "acme_guest.wasm".to_owned(),
            sha256: sha256_bytes_hex(wasm_bytes),
            size_bytes: wasm_bytes.len() as u64,
            wasm_br: None,
            brotli_size_bytes: None,
            required_modules: Vec::new(),
        })
        .unwrap(),
    )
    .unwrap();
    let nv_manifest_bytes = AssetManifest::new(
        "https://cdn.acme.invalid/assets",
        vec![AssetManifestEntry::new("logo.png", sha256_bytes(b"png"), 3, ASSET_FLAG_REMOTE).unwrap()],
    )
    .unwrap()
    .encode()
    .unwrap();
    let assets_manifest_path = publish_dir.join("assets.nvmanifest");
    fs::write(&assets_manifest_path, &nv_manifest_bytes).unwrap();

    let ota_out = publish_dir.join("ota-manifest.json");
    let ota_rep = run_ota_manifest(
        &OtaManifestOptions {
            app_id: "com.acme.app".to_owned(),
            guest_meta_path: meta_path,
            wasm_path: Some(wasm_path.clone()),
            assets_manifest_path: Some(assets_manifest_path.clone()),
            assets_dir: None,
            external_assets: true,
            version: "2.0.0".to_owned(),
            sequence: 5,
            channel: Some("beta".to_owned()),
            base_url: "https://cdn.acme.invalid/releases/{{channel}}".to_owned(),
            min_native_version: "1.0.0".to_owned(),
            max_native_version: None,
            nv_abi_version: None,
            guest_abi_version: None,
            extra_required_modules: Vec::new(),
            notes: None,
            mandatory: false,
            rollout_percent: 100,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            fallback_store_url: None,
            key_id: None,
            private_key: None,
            out: ota_out.clone(),
            dry_run: false,
        },
        &env,
    )
    .unwrap();

    // Stage immutable binaries + mutable feeds and upload to S3 with matching prefix!
    let staged_bin = publish_dir.join("Acme-2.0.0-macos-arm64.tar.zst");
    let staged_delta = publish_dir.join(delta_name);
    fs::copy(&v2_path, &staged_bin).unwrap();
    fs::copy(delta_path, &staged_delta).unwrap();

    let manifest = NvManifest::parse_toml(
        r#"
        [deploy.s3]
        bucket_env = "R2_BUCKET"
        endpoint_env = "R2_ENDPOINT"
        region = "auto"
        prefix = "releases/{{channel}}"
        path_style = true
        access_key_id_env = "R2_AK"
        secret_access_key_env = "R2_SK"
        "#,
    )
    .unwrap();
    let mut opts = DeployOptions::new(manifest, "com.acme.app", "Acme", "2.0.0");
    opts.channel = "beta".to_owned();
    opts.artifacts = vec![
        DeployArtifact::from_path(&staged_bin).unwrap(),
        DeployArtifact::from_path(&staged_delta).unwrap(),
        DeployArtifact::from_path(&wasm_path).unwrap(),
        DeployArtifact::from_path(&assets_manifest_path).unwrap(),
        DeployArtifact::from_path(&latest_out).unwrap(),
        DeployArtifact::from_path(&ota_out).unwrap(),
    ];
    opts.retry_policy = zero_delay_retry();

    let mut mock = MockHttpTransport::new();
    for _ in 0..opts.artifacts.len() {
        mock.push_json(200, &json!(null), vec![]);
    }
    let s3_out = deploy_s3(&opts, &env, &mut mock, Some("20261225T120000Z")).unwrap();
    let uploaded_keys: BTreeSet<&str> = s3_out.uploaded.iter().map(String::as_str).collect();

    // Verify 1:1 resolution from EVERY URL in latest.json and ota-manifest.json to an uploaded S3 key!
    let layout = ReleasePublicationLayout::from_base_url(
        "https://cdn.acme.invalid/releases/{{channel}}",
        "beta",
        "2.0.0",
    )
    .unwrap()
    .with_prefix(Some("releases/{{channel}}"))
    .unwrap();

    for entry in manifest_rep.payload.platforms.values() {
        let key = layout.url_to_object_key(&entry.url).expect("platform url maps to S3 key");
        assert!(uploaded_keys.contains(key.as_str()), "missing S3 key '{key}' for URL '{}'", entry.url);
        for d in entry.deltas.values() {
            let dkey = layout.url_to_object_key(&d.url).expect("delta url maps to S3 key");
            assert!(uploaded_keys.contains(dkey.as_str()), "missing S3 key '{dkey}' for delta URL '{}'", d.url);
        }
    }
    let wasm_key = layout.url_to_object_key(&ota_rep.payload.wasm_url).expect("wasm url maps");
    assert!(uploaded_keys.contains(wasm_key.as_str()), "missing S3 key '{wasm_key}'");
    let assets_url = ota_rep.payload.assets_url.as_deref().unwrap();
    let assets_key = layout.url_to_object_key(assets_url).expect("assets url maps");
    assert!(uploaded_keys.contains(assets_key.as_str()), "missing S3 key '{assets_key}'");
    assert!(uploaded_keys.contains("releases/beta/latest.json"));
    assert!(uploaded_keys.contains("releases/beta/ota-manifest.json"));
}

#[test]
fn s3_separates_beta_channel_keys_even_when_prefix_omits_channel_placeholder() {
    let dir = tempfile::tempdir().unwrap();
    let dmg = dir.path().join("Acme-2.0.0.dmg");
    let latest = dir.path().join("latest.json");
    fs::write(&dmg, b"dmg-beta").unwrap();
    fs::write(&latest, br#"{"version":"2.0.0"}"#).unwrap();

    let manifest = NvManifest::parse_toml(
        r#"
        [deploy.s3]
        region = "auto"
        prefix = "releases/acme"
        path_style = true
        "#,
    )
    .unwrap();
    let env = MapEnv::from_pairs(&[
        ("NV_S3_BUCKET", "acme-cdn"),
        ("NV_S3_ENDPOINT", "https://r2.example.com"),
        ("NV_S3_ACCESS_KEY_ID", "AK"),
        ("NV_S3_SECRET_ACCESS_KEY", "SK"),
    ]);

    let mut stable_opts = DeployOptions::new(manifest.clone(), "com.acme.app", "Acme", "2.0.0");
    stable_opts.channel = "stable".to_owned();
    stable_opts.artifacts = vec![
        DeployArtifact::from_path(&dmg).unwrap(),
        DeployArtifact::from_path(&latest).unwrap(),
    ];
    stable_opts.retry_policy = zero_delay_retry();

    let mut beta_opts = DeployOptions::new(manifest, "com.acme.app", "Acme", "2.0.0");
    beta_opts.channel = "beta".to_owned();
    beta_opts.artifacts = vec![
        DeployArtifact::from_path(&dmg).unwrap(),
        DeployArtifact::from_path(&latest).unwrap(),
    ];
    beta_opts.retry_policy = zero_delay_retry();

    let mut mock_stable = MockHttpTransport::new();
    let mut mock_beta = MockHttpTransport::new();
    for _ in 0..2 {
        mock_stable.push_json(200, &json!(null), vec![]);
        mock_beta.push_json(200, &json!(null), vec![]);
    }
    let out_stable = deploy_s3(&stable_opts, &env, &mut mock_stable, Some("20261225T120000Z")).unwrap();
    let out_beta = deploy_s3(&beta_opts, &env, &mut mock_beta, Some("20261225T120000Z")).unwrap();

    assert_eq!(out_stable.uploaded, vec!["releases/acme/2.0.0/Acme-2.0.0.dmg", "releases/acme/latest.json"]);
    assert_eq!(
        out_beta.uploaded,
        vec!["releases/acme/beta/2.0.0/Acme-2.0.0.dmg", "releases/acme/beta/latest.json"]
    );
}

#[test]
fn s3_sets_no_cache_on_mutable_pwa_entrypoints_and_immutable_on_hashed_assets() {
    let dir = tempfile::tempdir().unwrap();
    let pwa = dir.path().join("pwa");
    fs::create_dir_all(pwa.join("assets")).unwrap();
    let index = pwa.join("index.html");
    let app_js = pwa.join("app.js");
    let app_wasm = pwa.join("app.wasm");
    let z_wasm = pwa.join("z-runtime.wasm");
    let sw_js = pwa.join("sw.js");
    let sw_manifest = pwa.join("sw-manifest.json");
    let hashed_wasm = pwa.join("assets/app.0123456789abcdef.wasm");
    for p in [&index, &app_js, &app_wasm, &z_wasm, &sw_js, &sw_manifest, &hashed_wasm] {
        fs::write(p, b"web-bytes").unwrap();
    }

    let manifest = NvManifest::parse_toml(
        "[deploy.s3]\nregion = \"auto\"\nprefix = \"releases/acme\"\npath_style = true\n",
    )
    .unwrap();
    let mut opts = DeployOptions::new(manifest, "com.acme.app", "Acme", "2.0.0");
    opts.artifacts = crate::deploy::collect_deploy_artifacts(dir.path()).unwrap();
    opts.retry_policy = zero_delay_retry();

    let env = MapEnv::from_pairs(&[
        ("NV_S3_BUCKET", "acme-cdn"),
        ("NV_S3_ENDPOINT", "https://r2.example.com"),
        ("NV_S3_ACCESS_KEY_ID", "AK"),
        ("NV_S3_SECRET_ACCESS_KEY", "SK"),
    ]);
    let mut mock = MockHttpTransport::new();
    for _ in 0..opts.artifacts.len() {
        mock.push_json(200, &json!(null), vec![]);
    }
    let out = deploy_s3(&opts, &env, &mut mock, Some("20261225T120000Z")).unwrap();

    // Tier 1: content-hashed immutable asset uploads FIRST.
    assert!(mock.requests()[0].url.ends_with("/releases/acme/pwa/assets/app.0123456789abcdef.wasm"));
    assert_eq!(
        header_value(&mock.requests()[0].headers, "Cache-Control"),
        Some(DEFAULT_IMMUTABLE_CACHE_CONTROL)
    );
    // Tier 2 -> Tier 3 strict dependency ordering: unhashed Web deps (including `pwa/z-runtime.wasm`
    // sorting alphabetically AFTER `sw.js`) MUST upload strictly BEFORE `pwa/sw.js` AND `pwa/sw-manifest.json`!
    let pos = |suffix: &str| {
        out.uploaded
            .iter()
            .position(|k| k.ends_with(suffix))
            .unwrap_or_else(|| panic!("missing uploaded key '{suffix}': {:?}", out.uploaded))
    };
    let sw_pos = pos("pwa/sw.js");
    let sw_man_pos = pos("pwa/sw-manifest.json");
    assert!(pos("pwa/app.js") < sw_pos, "app.js must precede sw.js: {:?}", out.uploaded);
    assert!(pos("pwa/app.wasm") < sw_pos, "app.wasm must precede sw.js: {:?}", out.uploaded);
    assert!(pos("pwa/index.html") < sw_pos, "index.html must precede sw.js: {:?}", out.uploaded);
    assert!(pos("pwa/z-runtime.wasm") < sw_pos, "z-runtime.wasm must precede sw.js: {:?}", out.uploaded);
    assert!(sw_pos < sw_man_pos, "sw.js must precede sw-manifest.json: {:?}", out.uploaded);
    for req in &mock.requests()[1..] {
        assert_eq!(
            header_value(&req.headers, "Cache-Control"),
            Some(DEFAULT_WEB_MUTABLE_CACHE_CONTROL),
            "expected no-cache for {}",
            req.url
        );
    }
}
