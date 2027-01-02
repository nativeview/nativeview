//! Unit tests for the GitHub Releases deployment provider (`deploy::github`).

use std::fs;
use std::time::Duration;

use nativeview_cli::manifest::NvManifest;
use serde_json::{json, Value};

use crate::net::{RequestBody, HttpMethod, MapEnv, MockHttpTransport, RetryPolicy};

use super::github::{deploy_github, is_semver_prerelease, GithubDeployProvider};
use super::{DeployArtifact, DeployOptions, DeployProvider};

fn zero_delay_retry() -> RetryPolicy {
    RetryPolicy { max_attempts: 3, base_delay: Duration::ZERO, max_delay: Duration::ZERO }
}

fn body_json(body: &RequestBody) -> Value {
    match body {
        RequestBody::Bytes(b) => serde_json::from_slice(b).expect("valid JSON body"),
        other => panic!("expected RequestBody::Bytes, got {other:?}"),
    }
}

#[test]
fn github_happy_path_creates_draft_uploads_files_and_publishes_with_prerelease_detection() {
    let dir = tempfile::tempdir().unwrap();
    let dmg = dir.path().join("Acme-1.2.3-rc.1.dmg");
    let sums = dir.path().join("SHA256SUMS.txt");
    let latest = dir.path().join("latest.json");
    let appcast = dir.path().join("appcast.xml");
    let appinstaller = dir.path().join("Acme.appinstaller");
    for p in [&dmg, &sums, &latest, &appcast, &appinstaller] {
        fs::write(p, b"test-payload").unwrap();
    }

    let manifest = NvManifest::parse_toml(
        r#"
        [deploy.github]
        repo = "acme/app"
        token_env = "MY_GH_TOKEN"
        "#,
    )
    .unwrap();
    let mut opts = DeployOptions::new(manifest, "com.acme.app", "Acme", "1.2.3-rc.1");
    opts.artifacts = vec![
        DeployArtifact::from_path(&latest).unwrap(),
        DeployArtifact::from_path(&dmg).unwrap(),
        DeployArtifact::from_path(&appinstaller).unwrap(),
        DeployArtifact::from_path(&sums).unwrap(),
        DeployArtifact::from_path(&appcast).unwrap(),
    ];
    opts.release_notes = Some("Release candidate notes".to_owned());
    opts.retry_policy = zero_delay_retry();

    let env = MapEnv::from_pairs(&[("MY_GH_TOKEN", "ghp_SECRET_DO_NOT_LEAK_12345")]);

    let mut mock = MockHttpTransport::new();
    // 1. GET tag -> 404, 2. GET releases?per_page=100 -> [] (no existing draft)
    mock.push_json(404, &json!({"message": "Not Found"}), vec![])
        .push_json(200, &json!([]), vec![])
        // 3. POST create draft release
        .push_json(
            201,
            &json!({
                "id": 4201,
                "html_url": "https://github.com/acme/app/releases/tag/v1.2.3-rc.1",
                "upload_url": "https://uploads.github.com/repos/acme/app/releases/4201/assets{?name,label}",
                "assets": []
            }),
            vec![],
        );
    // 3..7. Upload 5 artifacts
    for name in [
        "Acme-1.2.3-rc.1.dmg",
        "SHA256SUMS.txt",
        "Acme.appinstaller",
        "appcast.xml",
        "latest.json",
    ] {
        mock.push_json(
            201,
            &json!({"browser_download_url": format!("https://github.com/acme/app/releases/download/v1.2.3-rc.1/{name}")}),
            vec![],
        );
    }
    // 8. PATCH publish
    mock.push_json(
        200,
        &json!({
            "id": 4201,
            "html_url": "https://github.com/acme/app/releases/tag/v1.2.3-rc.1",
            "draft": false,
            "prerelease": true
        }),
        vec![],
    );

    let out = deploy_github(&opts, &env, &mut mock).unwrap();
    assert_eq!(out.external_id.as_deref(), Some("4201"));
    assert_eq!(out.uploaded.len(), 5);
    assert_eq!(mock.remaining(), 0);
    assert_eq!(mock.requests().len(), 9);

    // Verify 2nd request queried releases list for existing drafts.
    assert_eq!(mock.requests()[1].method, HttpMethod::Get);
    assert!(mock.requests()[1].url.ends_with("/repos/acme/app/releases?per_page=100"));

    // Verify POST create sent draft=true and prerelease=true (auto-detected from SemVer).
    let create_req = &mock.requests()[2];
    assert_eq!(create_req.method, HttpMethod::Post);
    let create_json = body_json(&create_req.body);
    assert_eq!(create_json["tag_name"], json!("v1.2.3-rc.1"));
    assert_eq!(create_json["draft"], json!(true));
    assert_eq!(create_json["prerelease"], json!(true));
    assert_eq!(create_json["body"], json!("Release candidate notes"));

    // Verify all 5 uploads stream via RequestBody::File to uploads.github.com with immutable files first.
    let upload_urls: Vec<&str> =
        mock.requests()[3..8].iter().map(|r| r.url.as_str()).collect();
    assert!(upload_urls[0].ends_with("?name=Acme-1.2.3-rc.1.dmg"));
    assert!(upload_urls[1].ends_with("?name=SHA256SUMS.txt"));
    assert!(upload_urls[2].ends_with("?name=Acme.appinstaller"));
    assert!(upload_urls[3].ends_with("?name=appcast.xml"));
    assert!(upload_urls[4].ends_with("?name=latest.json"));
    for req in &mock.requests()[3..8] {
        assert!(matches!(req.body, RequestBody::File(_)), "uploads must stream via RequestBody::File");
    }

    // Verify PATCH published draft=false and prerelease=true.
    let patch_req = &mock.requests()[8];
    assert_eq!(patch_req.method, HttpMethod::Patch);
    assert!(patch_req.url.ends_with("/releases/4201"));
    assert_eq!(body_json(&patch_req.body), json!({"draft": false, "prerelease": true}));

    // Verify token is ONLY in secret_headers across every single request.
    for req in mock.requests() {
        assert!(!req.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("authorization")));
        assert!(req.secret_headers.iter().any(|(k, _)| k == "Authorization"));
    }

    assert!(is_semver_prerelease("1.2.3-alpha.1"));
    assert!(is_semver_prerelease("v2.0.0-beta"));
    assert!(!is_semver_prerelease("1.2.3"));
}

#[test]
fn github_idempotent_reuse_clobbers_existing_asset_and_supports_draft_and_retries() {
    let dir = tempfile::tempdir().unwrap();
    let dmg = dir.path().join("Acme-2.0.0.dmg");
    fs::write(&dmg, b"new-dmg-bytes").unwrap();

    let manifest = NvManifest::parse_toml(
        r#"
        [deploy.github]
        repo = "acme/app"
        "#,
    )
    .unwrap();
    let mut opts = DeployOptions::new(manifest, "com.acme.app", "Acme", "2.0.0");
    opts.artifacts = vec![DeployArtifact::from_path(&dmg).unwrap()];
    opts.draft_override = Some(true);
    opts.clobber = true;
    opts.retry_policy = zero_delay_retry();

    let env = MapEnv::from_pairs(&[("GITHUB_TOKEN", "ghp_REUSE_SECRET_777")]);

    let mut mock = MockHttpTransport::new();
    // 1. GET tag hits transient 503 then 200 with colliding asset id=999
    mock.push_json(503, &json!({"message": "Service Unavailable"}), vec![])
        .push_json(
            200,
            &json!({
                "id": 500,
                "html_url": "https://github.com/acme/app/releases/tag/v2.0.0",
                "upload_url": "https://uploads.github.com/repos/acme/app/releases/500/assets{?name,label}",
                "assets": [{"id": 999, "name": "Acme-2.0.0.dmg"}]
            }),
            vec![],
        )
        // 2. DELETE colliding asset 999 (429 retry then 204)
        .push_json(429, &json!({"message": "rate limited"}), vec![("Retry-After".to_owned(), "0".to_owned())])
        .push_json(204, &json!(null), vec![])
        // 3. POST upload replacement asset (no PATCH because --draft=true)
        .push_json(201, &json!({"browser_download_url": "https://dl.example/Acme-2.0.0.dmg"}), vec![]);

    let out = deploy_github(&opts, &env, &mut mock).unwrap();
    assert_eq!(out.external_id.as_deref(), Some("500"));
    assert_eq!(mock.remaining(), 0);
    assert_eq!(mock.requests().len(), 5);
    assert_eq!(mock.requests()[2].method, HttpMethod::Delete);
    assert!(mock.requests()[2].url.ends_with("/releases/assets/999"));
    assert_eq!(mock.requests()[4].method, HttpMethod::Post);
    assert!(out.notes.iter().any(|n| n.contains("draft state")));
}

#[test]
fn github_redacts_token_in_plan_and_echoed_error_responses() {
    let manifest = NvManifest::parse_toml(
        r#"
        [deploy.github]
        repo = "acme/app"
        token_env = "GH_TOK"
        "#,
    )
    .unwrap();
    let mut opts = DeployOptions::new(manifest, "com.acme.app", "Acme", "1.0.0");
    opts.retry_policy = zero_delay_retry();
    let secret = "ghp_ULTRA_SECRET_TOKEN_99999";
    let env = MapEnv::from_pairs(&[("GH_TOK", secret)]);

    let plan = GithubDeployProvider.plan(&opts, &env).unwrap();
    let plan_text = format!("{plan:?}");
    assert!(!plan_text.contains(secret), "secret leaked in plan: {plan_text}");
    assert!(plan_text.contains("<redacted:GH_TOK>"), "{plan_text}");

    let mut mock = MockHttpTransport::new();
    mock.push_json(
        401,
        &json!({"message": format!("Bad credentials for token {secret}")}),
        vec![],
    );
    let err = deploy_github(&opts, &env, &mut mock).unwrap_err();
    assert!(!err.contains(secret), "secret leaked in error message: {err}");
    assert!(err.contains("<redacted:GH_TOK>"), "{err}");
}

#[test]
fn github_skips_colliding_asset_when_clobber_is_false() {
    let dir = tempfile::tempdir().unwrap();
    let dmg = dir.path().join("Acme-1.0.0.dmg");
    fs::write(&dmg, b"dmg-bytes").unwrap();

    let manifest = NvManifest::parse_toml(
        r#"
        [deploy.github]
        repo = "acme/app"
        draft = true
        "#,
    )
    .unwrap();
    let mut opts = DeployOptions::new(manifest, "com.acme.app", "Acme", "1.0.0");
    opts.artifacts = vec![DeployArtifact::from_path(&dmg).unwrap()];
    opts.clobber = false;
    opts.retry_policy = zero_delay_retry();
    let env = MapEnv::from_pairs(&[("GITHUB_TOKEN", "ghp_tok")]);

    let mut mock = MockHttpTransport::new();
    mock.push_json(
        200,
        &json!({
            "id": 700,
            "html_url": "https://github.com/acme/app/releases/tag/v1.0.0",
            "upload_url": "https://uploads.github.com/repos/acme/app/releases/700/assets{?name,label}",
            "assets": [{"id": 1001, "name": "Acme-1.0.0.dmg"}]
        }),
        vec![],
    );

    let out = deploy_github(&opts, &env, &mut mock).unwrap();
    assert!(out.uploaded.is_empty());
    assert_eq!(mock.requests().len(), 1);
    assert!(out.notes.iter().any(|n| n.contains("skipped existing asset")));
}

#[test]
fn github_reuses_existing_draft_release_when_tag_endpoint_returns_404() {
    let dir = tempfile::tempdir().unwrap();
    let dmg = dir.path().join("Acme-3.0.0.dmg");
    fs::write(&dmg, b"dmg-v3").unwrap();

    let manifest = NvManifest::parse_toml(
        r#"
        [deploy.github]
        repo = "acme/app"
        "#,
    )
    .unwrap();
    let mut opts = DeployOptions::new(manifest, "com.acme.app", "Acme", "3.0.0");
    opts.artifacts = vec![DeployArtifact::from_path(&dmg).unwrap()];
    opts.retry_policy = zero_delay_retry();
    let env = MapEnv::from_pairs(&[("GITHUB_TOKEN", "ghp_draft_tok")]);

    let mut mock = MockHttpTransport::new();
    // 1. GET /releases/tags/v3.0.0 -> 404 (drafts are invisible to the tags endpoint)
    mock.push_json(404, &json!({"message": "Not Found"}), vec![])
        // 2. GET /releases?per_page=100 -> finds existing draft id=888
        .push_json(
            200,
            &json!([
                {
                    "id": 777,
                    "tag_name": "v2.9.0",
                    "draft": false,
                    "assets": []
                },
                {
                    "id": 888,
                    "tag_name": "v3.0.0",
                    "draft": true,
                    "html_url": "https://github.com/acme/app/releases/tag/untagged-888",
                    "upload_url": "https://uploads.github.com/repos/acme/app/releases/888/assets{?name,label}",
                    "assets": [{"id": 55, "name": "Acme-3.0.0.dmg"}]
                }
            ]),
            vec![],
        )
        // 3. DELETE colliding asset 55
        .push_json(204, &json!(null), vec![])
        // 4. POST upload asset
        .push_json(201, &json!({"browser_download_url": "https://dl.example/Acme-3.0.0.dmg"}), vec![])
        // 5. PATCH publish existing draft 888
        .push_json(
            200,
            &json!({"id": 888, "html_url": "https://github.com/acme/app/releases/tag/v3.0.0"}),
            vec![],
        );

    let out = deploy_github(&opts, &env, &mut mock).unwrap();
    assert_eq!(out.external_id.as_deref(), Some("888"));
    assert_eq!(mock.remaining(), 0);
    assert_eq!(mock.requests().len(), 5);
    assert!(out.notes.iter().any(|n| n.contains("reused existing draft")));
    assert!(
        !mock.requests().iter().any(|r| r.method == HttpMethod::Post && r.url.ends_with("/releases")),
        "must NOT POST a duplicate release when an existing draft matches tag_name"
    );
}

#[test]
fn github_isolates_non_stable_channel_tags_and_rejects_duplicate_asset_basenames() {
    use super::github::derive_github_release_tag;

    assert_eq!(derive_github_release_tag("v", "2.0.0", "stable"), "v2.0.0");
    assert_eq!(derive_github_release_tag("v", "2.0.0", "beta"), "vbeta-2.0.0");
    assert_eq!(derive_github_release_tag("v", "2.0.0-beta.1", "stable"), "v2.0.0-beta.1");
    assert_eq!(derive_github_release_tag("v", "2.0.0-beta.1", "beta"), "vbeta-2.0.0-beta.1");
    assert_ne!(
        derive_github_release_tag("v", "2.0.0-beta.1", "stable"),
        derive_github_release_tag("v", "2.0.0-beta.1", "beta"),
        "stable and beta tags for prerelease SemVer must NEVER collide"
    );

    let dir = tempfile::tempdir().unwrap();
    let dmg = dir.path().join("Acme-2.0.0.dmg");
    fs::write(&dmg, b"beta-dmg").unwrap();
    let manifest = NvManifest::parse_toml(
        r#"
        [deploy.github]
        repo = "acme/app"
        "#,
    )
    .unwrap();
    let mut opts = DeployOptions::new(manifest.clone(), "com.acme.app", "Acme", "2.0.0");
    opts.channel = "beta".to_owned();
    opts.artifacts = vec![DeployArtifact::from_path(&dmg).unwrap()];
    let env = MapEnv::from_pairs(&[("GITHUB_TOKEN", "ghp_beta")]);

    let plan = GithubDeployProvider.plan(&opts, &env).unwrap();
    assert!(plan.summary.contains("vbeta-2.0.0"), "{plan:?}");
    assert!(plan.actions.iter().any(|a| a.contains("prerelease=true")), "{plan:?}");

    // Unpacked `pwa/` tree assets (such as `pwa/sw-manifest.json`) are skipped on flat GitHub
    // Releases so they never collide with root release assets.
    let pwa_dir = dir.path().join("pwa");
    fs::create_dir_all(&pwa_dir).unwrap();
    let root_sw = dir.path().join("sw-manifest.json");
    let nested_sw = pwa_dir.join("sw-manifest.json");
    fs::write(&root_sw, b"{}").unwrap();
    fs::write(&nested_sw, b"{}").unwrap();
    let mut pwa_art = DeployArtifact::from_path(&nested_sw).unwrap();
    pwa_art.object_key = Some("pwa/sw-manifest.json".to_owned());
    pwa_art.role = crate::release::ReleaseArtifactRole::PwaAsset;
    let mut pwa_opts = DeployOptions::new(manifest.clone(), "com.acme.app", "Acme", "2.0.0");
    pwa_opts.artifacts = vec![DeployArtifact::from_path(&root_sw).unwrap(), pwa_art];
    let pwa_plan = GithubDeployProvider.plan(&pwa_opts, &env).unwrap();
    assert!(pwa_plan.summary.contains("1 artifacts"), "{pwa_plan:?}");

    // Two nested non-PWA assets with the same basename MUST still fail loudly on GitHub uploads.
    let icons = dir.path().join("icons");
    let media = dir.path().join("media");
    fs::create_dir_all(&icons).unwrap();
    fs::create_dir_all(&media).unwrap();
    let icon_logo = icons.join("logo.png");
    let media_logo = media.join("logo.png");
    fs::write(&icon_logo, b"icon").unwrap();
    fs::write(&media_logo, b"media").unwrap();
    let mut dup_opts = DeployOptions::new(manifest, "com.acme.app", "Acme", "2.0.0");
    dup_opts.artifacts = vec![
        DeployArtifact::from_path(&icon_logo).unwrap(),
        DeployArtifact::from_path(&media_logo).unwrap(),
    ];
    let err = GithubDeployProvider.plan(&dup_opts, &env).unwrap_err();
    assert!(err.contains("duplicate GitHub release asset filename") && err.contains("logo.png"), "{err}");
}
