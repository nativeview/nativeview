//! Unit tests for `deploy` orchestration (`run_deploy_all`), artifact discovery, `deploy::init`
//! workflow scaffolding, and cross-provider secret redaction.

use std::fs;
use std::time::Duration;

use nativeview_cli::manifest::{DeployChannel, NvManifest};
use serde_json::json;

use crate::build::package::{PackageArtifact, PackageFormat, PackageManifest, PACKAGE_ARTIFACTS_FILENAME};
use crate::net::{MapEnv, MockHttpTransport, RetryPolicy};

use super::github::GithubDeployProvider;
use super::init::{render_release_workflow, write_release_workflow, DeployInitOptions};
use super::s3::S3DeployProvider;
use super::{
    collect_deploy_artifacts, infer_content_type, is_mutable_feed_filename, run_deploy_all,
    DeployArtifact, DeployOptions, DeployProvider,
};

fn zero_delay_retry() -> RetryPolicy {
    RetryPolicy { max_attempts: 3, base_delay: Duration::ZERO, max_delay: Duration::ZERO }
}

#[test]
fn run_deploy_all_executes_channels_in_deterministic_order_and_supports_dry_run() {
    let dir = tempfile::tempdir().unwrap();
    let dmg = dir.path().join("MyApp-1.0.0.dmg");
    let feed = dir.path().join("latest.json");
    fs::write(&dmg, b"fake-dmg-bytes").unwrap();
    fs::write(&feed, br#"{"version":"1.0.0"}"#).unwrap();

    let manifest = NvManifest::parse_toml(
        r#"
        [deploy]
        channels = ["s3", "github"]

        [deploy.github]
        repo = "acme/myapp"
        token_env = "GH_RELEASE_TOK"

        [deploy.s3]
        bucket_env = "CDN_BUCKET"
        endpoint_env = "CDN_ENDPOINT"
        region = "auto"
        path_style = true
        access_key_id_env = "CDN_AK"
        secret_access_key_env = "CDN_SK"
        "#,
    )
    .unwrap();

    let mut opts = DeployOptions::new(manifest, "com.acme.myapp", "MyApp", "1.0.0");
    opts.artifacts = vec![
        DeployArtifact::from_path(&feed).unwrap(),
        DeployArtifact::from_path(&dmg).unwrap(),
    ];
    opts.retry_policy = zero_delay_retry();

    let env = MapEnv::from_pairs(&[
        ("GH_RELEASE_TOK", "ghp_SUPER_SECRET_TOKEN_987654321"),
        ("CDN_BUCKET", "acme-releases"),
        ("CDN_ENDPOINT", "https://r2.example.com"),
        ("CDN_AK", "AKIA_SECRET_KEY_ID"),
        ("CDN_SK", "TOP_SECRET_ACCESS_KEY_XYZ"),
    ]);

    // Dry-run executes in declared [s3, github] order, makes zero HTTP calls, and leaks zero secrets.
    let mut dry_opts = opts.clone();
    dry_opts.dry_run = true;
    let gh = GithubDeployProvider;
    let s3 = S3DeployProvider { amz_date_override: Some("20261225T120000Z".to_owned()) };
    let providers: [&dyn DeployProvider; 2] = [&gh, &s3];
    let mut dry_transport = MockHttpTransport::new();
    let dry_outcomes = run_deploy_all(&dry_opts, &env, &mut dry_transport, &providers).unwrap();

    assert_eq!(dry_transport.requests().len(), 0);
    assert_eq!(dry_outcomes.len(), 2);
    assert_eq!(dry_outcomes[0].channel, DeployChannel::S3);
    assert_eq!(dry_outcomes[1].channel, DeployChannel::Github);
    assert!(dry_outcomes.iter().all(|o| o.dry_run));

    let combined_plan = format!("{dry_outcomes:?}");
    for secret in [
        "ghp_SUPER_SECRET_TOKEN_987654321",
        "AKIA_SECRET_KEY_ID",
        "TOP_SECRET_ACCESS_KEY_XYZ",
    ] {
        assert!(!combined_plan.contains(secret), "secret leaked in dry-run plan: {combined_plan}");
    }

    // Live run executes S3 first (2 PUTs), then GitHub (GET 404, POST draft, 2 uploads, PATCH).
    let mut mock = MockHttpTransport::new();
    // S3: immutable dmg first, mutable latest.json second.
    mock.push_json(200, &json!(null), vec![])
        .push_json(200, &json!(null), vec![])
        // GitHub: GET tag -> 404, GET releases -> [], POST draft release, POST dmg, POST latest.json, PATCH publish.
        .push_json(404, &json!({"message": "Not Found"}), vec![])
        .push_json(200, &json!([]), vec![])
        .push_json(
            201,
            &json!({
                "id": 77,
                "html_url": "https://github.com/acme/myapp/releases/tag/v1.0.0",
                "upload_url": "https://uploads.github.com/repos/acme/myapp/releases/77/assets{?name,label}",
                "assets": []
            }),
            vec![],
        )
        .push_json(201, &json!({"browser_download_url": "https://dl.example/MyApp-1.0.0.dmg"}), vec![])
        .push_json(201, &json!({"browser_download_url": "https://dl.example/latest.json"}), vec![])
        .push_json(200, &json!({"id": 77, "html_url": "https://github.com/acme/myapp/releases/tag/v1.0.0"}), vec![]);

    let outcomes = run_deploy_all(&opts, &env, &mut mock, &providers).unwrap();
    assert_eq!(outcomes.len(), 2);
    assert_eq!(outcomes[0].channel, DeployChannel::S3);
    assert_eq!(outcomes[1].channel, DeployChannel::Github);
    assert_eq!(mock.remaining(), 0);
}

#[test]
fn run_deploy_all_errors_when_no_channels_configured() {
    let manifest = NvManifest::default();
    let opts = DeployOptions::new(manifest, "com.acme.app", "App", "1.0.0");
    let env = MapEnv::default();
    let mut mock = MockHttpTransport::new();
    let gh = GithubDeployProvider;
    let err = run_deploy_all(&opts, &env, &mut mock, &[&gh]).unwrap_err();
    assert!(err.contains("[deploy].channels"), "{err}");
}

#[test]
fn collect_deploy_artifacts_combines_package_manifest_and_release_feeds() {
    let dir = tempfile::tempdir().unwrap();
    let dmg = dir.path().join("MyApp-1.0.0.dmg");
    let sig = dir.path().join("MyApp-1.0.0.dmg.sig");
    let sums = dir.path().join("SHA256SUMS.txt");
    let latest = dir.path().join("latest.json");
    let appcast = dir.path().join("appcast.xml");
    let appinstaller = dir.path().join("MyApp.appinstaller");
    // Unrelated loose files and duplicate copies MUST NOT be swept when package-artifacts.json exists!
    let stray_notes = dir.path().join("scratch-notes.txt");
    let dup_apk = dir.path().join("duplicate-unsigned.apk");

    for (p, data) in [
        (&dmg, b"dmg".as_slice()),
        (&sig, b"sig"),
        (&sums, b"sums"),
        (&latest, b"{}"),
        (&appcast, b"<rss/>"),
        (&appinstaller, b"<AppInstaller/>"),
        (&stray_notes, b"do-not-upload"),
        (&dup_apk, b"stale-apk-copy"),
    ] {
        fs::write(p, data).unwrap();
    }

    let mut pkg = PackageManifest::new("MyApp", "com.acme.myapp", "1.0.0", "stable");
    pkg.artifacts.push(PackageArtifact {
        format: PackageFormat::Dmg,
        target: "macos".to_owned(),
        arch: "aarch64".to_owned(),
        path: dmg.clone(),
        filename: "MyApp-1.0.0.dmg".to_owned(),
        sha256: crate::release::sha256_bytes_hex(b"dmg"),
        size_bytes: 3,
        signed: true,
        signature_path: Some(sig.clone()),
        content_type: Some("application/x-apple-diskimage".to_owned()),
        msix_identity: None,
    });
    pkg.write_file(&dir.path().join(PACKAGE_ARTIFACTS_FILENAME)).unwrap();

    let collected = collect_deploy_artifacts(dir.path()).unwrap();
    let names: Vec<&str> = collected.iter().map(|a| a.filename.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "MyApp-1.0.0.dmg",
            "MyApp-1.0.0.dmg.sig",
            "MyApp.appinstaller",
            "SHA256SUMS.txt",
            "appcast.xml",
            "latest.json",
        ]
    );

    // Tampering with a registered artifact on disk MUST be rejected!
    fs::write(&dmg, b"tampered-dmg").unwrap();
    let tamper_err = collect_deploy_artifacts(dir.path()).unwrap_err();
    assert!(tamper_err.contains("does not match"), "{tamper_err}");
    fs::write(&dmg, b"dmg").unwrap();

    let dmg_art = collected.iter().find(|a| a.filename == "MyApp-1.0.0.dmg").unwrap();
    assert_eq!(dmg_art.target.as_deref(), Some("macos"));
    assert_eq!(dmg_art.arch.as_deref(), Some("aarch64"));
    assert!(!dmg_art.is_mutable_feed);

    assert!(is_mutable_feed_filename("latest.json"));
    assert!(is_mutable_feed_filename("ota-manifest.json"));
    assert!(is_mutable_feed_filename("appcast.xml"));
    assert!(is_mutable_feed_filename("sw-manifest.json"));
    assert!(is_mutable_feed_filename("MyApp.appinstaller"));
    assert!(!is_mutable_feed_filename("SHA256SUMS.txt"));
    assert!(!is_mutable_feed_filename("MyApp-1.0.0.dmg"));
    assert_eq!(infer_content_type("app.tar.zst"), "application/zstd");
    assert_eq!(infer_content_type("app.apk"), "application/vnd.android.package-archive");
}

#[test]
fn deploy_init_renders_multi_os_workflow_with_exact_secrets_and_respects_force() {
    let opts = DeployInitOptions {
        platforms: vec!["macos".to_owned(), "windows".to_owned(), "android".to_owned()],
        channels: vec![
            DeployChannel::Github,
            DeployChannel::S3,
            DeployChannel::Apple,
            DeployChannel::GooglePlay,
            DeployChannel::MicrosoftStore,
        ],
        force: false,
        app_name: Some("AcmeApp".to_owned()),
        output_path: None,
    };

    let yaml = render_release_workflow(&opts).unwrap();
    assert!(yaml.contains("name: Release AcmeApp"), "{yaml}");
    assert!(yaml.contains("- \"v*.*.*\""), "{yaml}");
    assert!(yaml.contains("package-macos:"), "{yaml}");
    assert!(yaml.contains("package-windows:"), "{yaml}");
    assert!(yaml.contains("package-android:"), "{yaml}");
    assert!(!yaml.contains("package-linux:"), "unselected platform must not appear");
    assert!(yaml.contains("nv package --target macos --release --out dist/macos --sequence \"${GITHUB_RUN_NUMBER:-1}\""));
    assert!(yaml.contains("name: dist-macos"));
    assert!(yaml.contains("merge-multiple: false"));
    assert!(yaml.contains("cargo install --locked nativeview-cli --version"));
    assert!(yaml.contains("MakeAppx.exe"));
    assert!(yaml.contains("hdiutil pkgbuild"));
    assert!(yaml.contains("GITHUB_RUN_NUMBER: ${{ github.run_number }}"));
    assert!(yaml.contains("nv release sign --dir dist/publish"));
    assert!(yaml.contains(
        "nv release manifest --artifacts dist/macos --artifacts dist/windows --artifacts dist/android --version \"$VERSION\" --sequence \"${GITHUB_RUN_NUMBER:-1}\" --out-dir dist/publish"
    ));
    assert!(yaml.contains("nv deploy github --artifacts dist/publish"));
    assert!(yaml.contains("nv deploy s3 --artifacts dist/publish"));
    assert!(yaml.contains("nv deploy apple --artifacts dist/publish"));
    assert!(yaml.contains("nv deploy google-play --artifacts dist/publish"));
    assert!(yaml.contains("nv deploy microsoft-store --artifacts dist/publish"));
    assert!(yaml.contains("NV_RELEASE_SIGNING_KEY"));
    assert!(yaml.contains("NV_S3_SECRET_ACCESS_KEY"));
    assert!(yaml.contains("NV_ASC_KEY_P8_BASE64"));
    assert!(yaml.contains("NV_GOOGLE_PLAY_SERVICE_ACCOUNT_JSON"));
    assert!(yaml.contains("NV_MS_STORE_CLIENT_SECRET"));
    // Signing alignment: decode into $RUNNER_TEMP with chmod 0600 and export NV_SIGN_* vars.
    assert!(yaml.contains("NV_SIGN_APPLE_KEYCHAIN="), "{yaml}");
    assert!(yaml.contains("NV_SIGN_APPLE_IDENTITY:"), "{yaml}");
    assert!(yaml.contains("NV_SIGN_WINDOWS_PFX="), "{yaml}");
    assert!(yaml.contains("NV_SIGN_WINDOWS_PFX_PASS:"), "{yaml}");
    assert!(yaml.contains("NV_SIGN_ANDROID_KEYSTORE="), "{yaml}");
    assert!(yaml.contains("NV_SIGN_ANDROID_KEY_ALIAS:"), "{yaml}");
    assert!(yaml.contains("NV_SIGN_ANDROID_STORE_PASS:"), "{yaml}");
    assert!(yaml.contains("NV_SIGN_ANDROID_KEY_PASS:"), "{yaml}");
    assert!(yaml.contains("chmod 0600"), "{yaml}");
    assert!(yaml.contains("INPUT_VERSION: ${{ inputs.version }}"), "{yaml}");
    assert!(yaml.contains("GITHUB_REF_NAME: ${{ github.ref_name }}"), "{yaml}");
    assert!(yaml.contains("INPUT_DRY_RUN: ${{ inputs.dry_run }}"), "{yaml}");
    // Security invariant: `${{` must NEVER appear inside any `run:` shell script block.
    let mut in_run_block = false;
    for line in yaml.lines() {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        if trimmed.starts_with("run:") {
            assert!(!trimmed.contains("${{"), "expression injection in run line: {line}");
            in_run_block = trimmed == "run: |";
            continue;
        }
        if in_run_block {
            if !trimmed.is_empty() && indent <= 8 {
                in_run_block = false;
            } else {
                assert!(
                    !line.contains("${{"),
                    "GitHub Actions expression found inside run block: {line}"
                );
            }
        }
    }
    // Malicious app_name with newlines / YAML keys is sanitized to a safe single-line quoted title.
    let evil = DeployInitOptions {
        platforms: vec!["linux".to_owned()],
        channels: vec![DeployChannel::Github],
        app_name: Some("Acme\njobs:\n  pwn: true".to_owned()),
        ..Default::default()
    };
    let evil_yaml = render_release_workflow(&evil).unwrap();
    assert!(
        evil_yaml.contains("name: \"Release Acme jobs: pwn: true\"\n"),
        "expected sanitized single-line YAML name:\n{evil_yaml}"
    );
    assert!(!evil_yaml.contains("\n  pwn:"), "YAML key injection leaked:\n{evil_yaml}");
    // Apple deploy needs macos-15 runner for xcrun altool.
    assert!(yaml.contains("  release-and-deploy:\n    name: Release & Deploy\n    needs: [package-macos, package-windows, package-android]\n    runs-on: macos-15"));

    // Without Apple channel, release-and-deploy runs on ubuntu-latest and omits ASC secrets.
    let linux_only = DeployInitOptions {
        platforms: vec!["linux".to_owned(), "web".to_owned()],
        channels: vec![DeployChannel::Github],
        force: false,
        app_name: None,
        output_path: None,
    };
    let linux_yaml = render_release_workflow(&linux_only).unwrap();
    assert!(linux_yaml.contains("runs-on: ubuntu-latest"));
    assert!(!linux_yaml.contains("NV_ASC_KEY_P8_BASE64"));
    assert!(!linux_yaml.contains("NV_S3_BUCKET"));

    // Invalid platform fails cleanly.
    let bad = DeployInitOptions {
        platforms: vec!["solaris".to_owned()],
        ..Default::default()
    };
    assert!(render_release_workflow(&bad).unwrap_err().contains("solaris"));

    // File writing honors --force guard.
    let dir = tempfile::tempdir().unwrap();
    let written = write_release_workflow(dir.path(), &opts).unwrap();
    assert_eq!(written, dir.path().join(".github/workflows/release.yml"));
    assert!(written.is_file());

    let err = write_release_workflow(dir.path(), &opts).unwrap_err();
    assert!(err.contains("--force"), "{err}");

    let mut force_opts = opts.clone();
    force_opts.force = true;
    write_release_workflow(dir.path(), &force_opts).unwrap();
}

#[test]
fn deploy_init_emitted_nv_commands_all_parse_against_live_cli() {
    use clap::Parser;

    let opts = DeployInitOptions {
        platforms: vec![
            "macos".to_owned(),
            "windows".to_owned(),
            "linux".to_owned(),
            "android".to_owned(),
            "ios".to_owned(),
            "web".to_owned(),
        ],
        channels: vec![
            DeployChannel::Github,
            DeployChannel::S3,
            DeployChannel::Apple,
            DeployChannel::GooglePlay,
            DeployChannel::MicrosoftStore,
        ],
        force: false,
        app_name: Some("AcmeApp".to_owned()),
        output_path: None,
    };

    let yaml = render_release_workflow(&opts).unwrap();
    assert!(yaml.contains("appimagetool"), "Linux workflow must bootstrap appimagetool");
    assert!(yaml.contains("MakeAppx.exe"), "Windows workflow must locate MakeAppx.exe");
    assert!(yaml.contains("ANDROID_NDK_HOME"), "Android workflow must verify NDK");

    let mut checked_commands = 0usize;
    for raw_line in yaml.lines() {
        let trimmed = raw_line.trim();
        let cmd = trimmed.strip_prefix("run:").map(str::trim).unwrap_or(trimmed);
        if !(cmd.starts_with("nv package ")
            || cmd.starts_with("nv release ")
            || cmd.starts_with("nv deploy "))
        {
            continue;
        }
        let expanded = cmd
            .replace("\"$VERSION\"", "1.2.3")
            .replace("\"${GITHUB_RUN_NUMBER:-1}\"", "42")
            .replace("\"${EXTRA_ARGS[@]}\"", "--dry-run");
        let argv: Vec<&str> = expanded.split_whitespace().collect();
        crate::Cli::try_parse_from(&argv).unwrap_or_else(|e| {
            panic!("generated workflow command failed CLI parsing (`{expanded}`): {e}")
        });
        checked_commands += 1;
    }
    // 6 package + 1 release sign + 1 release manifest + 5 deploy = 13 invocations.
    assert_eq!(checked_commands, 13, "expected all 13 nv CLI invocations to be parsed and verified");
}

#[test]
fn invalid_nativeview_toml_surfaces_parse_error_in_deploy_and_release_commands() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("nativeview.toml"), "[deploy]\nunknown_bad_key = true\n").unwrap();
    let dist = dir.path().join("dist");
    fs::create_dir_all(&dist).unwrap();
    fs::write(dist.join("app.tar.zst"), b"bin").unwrap();

    let env = MapEnv::default();
    let mut mock = MockHttpTransport::new();

    // `nv deploy github` must NOT silently swallow broken nativeview.toml!
    let deploy_err = crate::cmd_deploy::run_deploy_command(
        crate::args_release::DeployAction::Github(crate::args_release::DeployGithubArgs {
            tag: Some("v1.0.0".to_owned()),
            artifacts: dist.clone(),
            repo: Some("acme/app".to_owned()),
            draft: false,
            prerelease: false,
            notes: None,
            no_clobber: false,
            version: Some("1.0.0".to_owned()),
            dry_run: true,
        }),
        dir.path(),
        &env,
        &mut mock,
    )
    .unwrap_err();
    assert!(deploy_err.contains("failed to parse nativeview.toml"), "{deploy_err}");

    // `nv deploy init` must also surface parse errors.
    let init_err = crate::cmd_deploy::run_deploy_command(
        crate::args_release::DeployAction::Init(crate::args_release::DeployInitArgs {
            out: Some(dir.path().join("out.yml")),
            platforms: vec!["linux".to_owned()],
            channels: vec!["github".to_owned()],
            force: true,
        }),
        dir.path(),
        &env,
        &mut mock,
    )
    .unwrap_err();
    assert!(init_err.contains("failed to parse nativeview.toml"), "{init_err}");

    // `nv release manifest` inferring base_url must also surface parse errors!
    let rel_err = crate::cmd_release::run_release_command(
        crate::args_release::ReleaseAction::Manifest(crate::args_release::ReleaseManifestArgs {
            artifacts: vec![dist],
            version: Some("1.0.0".to_owned()),
            app_id: None,
            sequence: 1,
            build_number: None,
            channel: Some("stable".to_owned()),
            base_url: None,
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            key_id: None,
            private_key: None,
            delta_dir: None,
            sparkle: None,
            appinstaller: None,
            appinstaller_arch: None,
            sw_manifest: None,
            out_dir: dir.path().to_path_buf(),
            dry_run: true,
        }),
        dir.path(),
        &env,
    )
    .unwrap_err();
    assert!(rel_err.contains("failed to parse nativeview.toml"), "{rel_err}");
}

#[test]
fn deploy_init_web_only_and_web_mobile_emit_publication_plan_and_export_path_immediately() {
    for (platforms, expect_sw) in [
        (vec!["web".to_owned()], true),
        (vec!["web".to_owned(), "ios".to_owned()], true),
        (vec!["ios".to_owned(), "android".to_owned()], false),
    ] {
        let yaml = render_release_workflow(&DeployInitOptions {
            platforms,
            channels: vec![DeployChannel::Github],
            force: false,
            app_name: Some("Acme".to_owned()),
            output_path: None,
        })
        .unwrap();
        let export_idx = yaml.find("export PATH=\"$(pwd)/target/release:$PATH\"").unwrap();
        let ver_idx = yaml.find("nv --version").unwrap();
        assert!(export_idx < ver_idx, "PATH export must precede nv --version");
        assert!(yaml.contains("nv release manifest"), "every workflow must generate publication plan:\n{yaml}");
        assert_eq!(yaml.contains("--sw-manifest dist/web/pwa"), expect_sw, "{yaml}");
        assert!(yaml.contains("duplicate artifact filename"), "staging must detect filename collisions");
    }
}

#[test]
fn collect_deploy_artifacts_fails_on_missing_listed_file_and_cmd_deploy_refuses_version_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let dist = dir.path().join("dist");
    fs::create_dir_all(&dist).unwrap();
    let missing = dist.join("Acme-1.0.0.tar.zst");
    let pkg_json = serde_json::json!({
        "schema_version": 1,
        "app_name": "Acme",
        "app_id": "com.acme.app",
        "version": "1.0.0",
        "channel": "stable",
        "artifacts": [{
            "format": "tar-zst",
            "target": "linux",
            "arch": "x86_64",
            "path": missing,
            "filename": "Acme-1.0.0.tar.zst",
            "sha256": "a".repeat(64),
            "size_bytes": 10,
            "signed": false,
            "signature_path": null,
            "content_type": "application/zstd",
            "msix_identity": null
        }]
    });
    fs::write(dist.join("package-artifacts.json"), serde_json::to_vec_pretty(&pkg_json).unwrap())
        .unwrap();

    let err = collect_deploy_artifacts(&dist).unwrap_err();
    assert!(err.contains("missing on disk"), "expected loud missing-file error, got: {err}");

    // Without Cargo.toml, package-artifacts.json, release-plan.json, --version, or --tag,
    // `nv deploy` must error instead of silently falling back to "0.1.0"!
    let bare_dir = tempfile::tempdir().unwrap();
    let bare_dist = bare_dir.path().join("dist");
    fs::create_dir_all(&bare_dist).unwrap();
    fs::write(bare_dist.join("app.tar.zst"), b"bin").unwrap();
    let env = MapEnv::from_pairs(&[
        ("NV_S3_BUCKET", "bkt"),
        ("NV_S3_ENDPOINT", "https://r2.acme.invalid"),
        ("NV_S3_ACCESS_KEY_ID", "AK"),
        ("NV_S3_SECRET_ACCESS_KEY", "SK"),
    ]);
    let mut mock = MockHttpTransport::new();
    let ver_err = crate::cmd_deploy::run_deploy_command(
        crate::args_release::DeployAction::S3(crate::args_release::DeployS3Args {
            artifacts: bare_dist,
            bucket: None,
            endpoint: None,
            region: None,
            prefix: None,
            path_style: false,
            version: None,
            dry_run: true,
        }),
        bare_dir.path(),
        &env,
        &mut mock,
    )
    .unwrap_err();
    assert!(ver_err.contains("cannot resolve release version"), "{ver_err}");
}

#[test]
fn collect_deploy_artifacts_treats_release_plan_as_closed_and_preserves_nested_assets() {
    use crate::release::{
        sha256_bytes_hex, ReleasePublicationEntry, ReleasePublicationPlan, RELEASE_PLAN_FILENAME,
    };

    let dir = tempfile::tempdir().unwrap();
    let pub_dir = dir.path().join("publish");
    let icon_path = pub_dir.join("2.0.0/assets/aaa/icons/logo.png");
    let media_path = pub_dir.join("2.0.0/assets/bbb/media/logo.png");
    let latest_path = pub_dir.join("latest.json");
    let stray_path = pub_dir.join("unplanned-stray.dmg");
    fs::create_dir_all(icon_path.parent().unwrap()).unwrap();
    fs::create_dir_all(media_path.parent().unwrap()).unwrap();
    fs::write(&icon_path, b"icon-png").unwrap();
    fs::write(&media_path, b"media-png").unwrap();
    fs::write(&latest_path, b"{}").unwrap();
    fs::write(&stray_path, b"stray-file-must-never-be-swept").unwrap();

    let layout = crate::release::ReleasePublicationLayout::from_base_url(
        "https://cdn.acme.invalid",
        "stable",
        "2.0.0",
    )
    .unwrap();
    let mut plan = ReleasePublicationPlan::new("com.acme.app", "stable", "2.0.0", &layout);
    let entry = |rel: &str, local: Option<&str>, key: &str, url: &str, data: &[u8], imm: bool| {
        ReleasePublicationEntry {
            relative_path: rel.to_owned(),
            local_path: local.map(str::to_owned),
            object_key: key.to_owned(),
            public_url: url.to_owned(),
            sha256: sha256_bytes_hex(data),
            size_bytes: data.len() as u64,
            immutable: imm,
            target: None,
            arch: None,
            role: crate::release::ReleaseArtifactRole::ReleaseAsset,
        }
    };
    plan.upsert_entry(entry(
        "assets/aaa/icons/logo.png", Some("2.0.0/assets/aaa/icons/logo.png"),
        "2.0.0/assets/aaa/icons/logo.png", "https://cdn.acme.invalid/2.0.0/assets/aaa/icons/logo.png",
        b"icon-png", true,
    )).unwrap();
    plan.upsert_entry(entry(
        "assets/bbb/media/logo.png", Some("2.0.0/assets/bbb/media/logo.png"),
        "2.0.0/assets/bbb/media/logo.png", "https://cdn.acme.invalid/2.0.0/assets/bbb/media/logo.png",
        b"media-png", true,
    )).unwrap();
    plan.upsert_entry(entry(
        "latest.json", None, "latest.json", "https://cdn.acme.invalid/latest.json", b"{}", false,
    )).unwrap();
    plan.upsert_and_write(&pub_dir).unwrap();
    assert!(pub_dir.join(RELEASE_PLAN_FILENAME).is_file());

    let collected = collect_deploy_artifacts(&pub_dir).unwrap();
    let keys: Vec<Option<&str>> = collected.iter().map(|a| a.object_key.as_deref()).collect();
    assert_eq!(
        keys,
        vec![
            Some("2.0.0/assets/aaa/icons/logo.png"),
            Some("2.0.0/assets/bbb/media/logo.png"),
            Some("latest.json"),
        ]
    );
    assert!(
        !collected.iter().any(|a| a.filename == "unplanned-stray.dmg"),
        "closed release-plan.json must never sweep unplanned stray files"
    );

    // Web PWA tree discovery marks mutable web entrypoints mutable and hashed assets immutable.
    let pwa_dir = dir.path().join("pwa-dist");
    fs::create_dir_all(pwa_dir.join("pwa/assets")).unwrap();
    fs::write(pwa_dir.join("pwa/index.html"), b"<html></html>").unwrap();
    fs::write(pwa_dir.join("pwa/app.wasm"), b"\0asm\x01\x00\x00\x00").unwrap();
    fs::write(pwa_dir.join("pwa/sw.js"), b"self.addEventListener('fetch',()=>{});").unwrap();
    fs::write(pwa_dir.join("pwa/sw-manifest.json"), b"{}").unwrap();
    fs::write(pwa_dir.join("pwa/assets/app.0123456789abcdef.wasm"), b"hashed").unwrap();
    let pwa_arts = collect_deploy_artifacts(&pwa_dir).unwrap();
    assert_eq!(pwa_arts.len(), 5);
    assert!(pwa_arts.iter().find(|a| a.object_key.as_deref() == Some("pwa/sw.js")).unwrap().is_mutable_feed);
    assert!(pwa_arts.iter().find(|a| a.object_key.as_deref() == Some("pwa/sw-manifest.json")).unwrap().is_mutable_feed);
    assert!(pwa_arts.iter().find(|a| a.object_key.as_deref() == Some("pwa/index.html")).unwrap().is_mutable_feed);
    assert!(pwa_arts.iter().find(|a| a.object_key.as_deref() == Some("pwa/app.wasm")).unwrap().is_mutable_feed);
    assert!(!pwa_arts.iter().find(|a| a.object_key.as_deref() == Some("pwa/assets/app.0123456789abcdef.wasm")).unwrap().is_mutable_feed);
    assert!(is_mutable_feed_filename("sw.js"));
    assert_eq!(infer_content_type("pwa/sw.js"), "application/javascript; charset=utf-8");
    assert_eq!(infer_content_type("pwa/index.html"), "text/html; charset=utf-8");
}

#[test]
fn deploy_init_and_cmd_release_manifest_succeed_without_updater_endpoints_for_web_and_mobile() {
    use crate::args_release::{ReleaseAction, ReleaseManifestArgs};
    use crate::cmd_release::run_release_command;

    let tmp = tempfile::tempdir().unwrap();
    let env = MapEnv::default();
    // Project manifest with ZERO `[updater].endpoints`!
    fs::write(
        tmp.path().join("nativeview.toml"),
        "[app]\nname = \"Acme\"\nid = \"com.acme.app\"\n",
    )
    .unwrap();

    // 1. Web-only workflow + `nv release manifest --artifacts dist/web --sw-manifest dist/web/pwa`
    let web_yaml = render_release_workflow(&DeployInitOptions {
        platforms: vec!["web".to_owned()],
        channels: vec![DeployChannel::S3],
        force: false,
        app_name: Some("Acme".to_owned()),
        output_path: None,
    })
    .unwrap();
    assert!(web_yaml.contains("--artifacts dist/web --sw-manifest dist/web/pwa"), "{web_yaml}");

    let dist_web = tmp.path().join("dist/web");
    let dist_web_pwa = dist_web.join("pwa");
    fs::create_dir_all(&dist_web_pwa).unwrap();
    fs::write(dist_web_pwa.join("index.html"), b"<h1>Acme</h1>").unwrap();
    fs::write(dist_web_pwa.join("app.wasm"), b"\0asm\x01\x00\x00\x00").unwrap();
    let web_pub = tmp.path().join("dist/publish-web");
    let web_out = run_release_command(
        ReleaseAction::Manifest(ReleaseManifestArgs {
            artifacts: vec![dist_web],
            version: Some("1.0.0".to_owned()),
            app_id: None,
            sequence: 1,
            build_number: None,
            channel: None,
            base_url: None,
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            key_id: None,
            private_key: None,
            delta_dir: None,
            sparkle: None,
            appinstaller: None,
            appinstaller_arch: None,
            sw_manifest: Some(dist_web_pwa),
            out_dir: web_pub.clone(),
            dry_run: false,
        }),
        tmp.path(),
        &env,
    )
    .unwrap();
    assert!(web_out.contains("sw_manifest"), "{web_out}");
    assert!(web_pub.join("release-plan.json").is_file());
    assert!(web_pub.join("pwa/sw-manifest.json").is_file());
    assert!(!web_pub.join("latest.json").exists());

    // 2. Mobile-only workflow + `nv release manifest --artifacts dist/ios --artifacts dist/android`
    let mob_yaml = render_release_workflow(&DeployInitOptions {
        platforms: vec!["ios".to_owned(), "android".to_owned()],
        channels: vec![DeployChannel::Apple, DeployChannel::GooglePlay],
        force: false,
        app_name: Some("Acme".to_owned()),
        output_path: None,
    })
    .unwrap();
    assert!(mob_yaml.contains("--artifacts dist/ios --artifacts dist/android"), "{mob_yaml}");

    let dist_ios = tmp.path().join("dist/ios");
    let dist_android = tmp.path().join("dist/android");
    fs::create_dir_all(&dist_ios).unwrap();
    fs::create_dir_all(&dist_android).unwrap();
    fs::write(dist_ios.join("Acme-1.0.0.ipa"), b"ipa").unwrap();
    fs::write(dist_android.join("Acme-1.0.0.aab"), b"aab").unwrap();
    let mob_pub = tmp.path().join("dist/publish-mobile");
    let mob_out = run_release_command(
        ReleaseAction::Manifest(ReleaseManifestArgs {
            artifacts: vec![dist_ios, dist_android],
            version: Some("1.0.0".to_owned()),
            app_id: None,
            sequence: 1,
            build_number: None,
            channel: None,
            base_url: None,
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            key_id: None,
            private_key: None,
            delta_dir: None,
            sparkle: None,
            appinstaller: None,
            appinstaller_arch: None,
            sw_manifest: None,
            out_dir: mob_pub.clone(),
            dry_run: false,
        }),
        tmp.path(),
        &env,
    )
    .unwrap();
    assert!(mob_out.contains("publication plan"), "{mob_out}");
    assert!(mob_pub.join("release-plan.json").is_file());
    assert!(!mob_pub.join("latest.json").exists());

    // 3. Desktop artifacts with ZERO `[updater].endpoints` and NO `--base-url` MUST fail clearly!
    let dist_linux = tmp.path().join("dist/linux");
    fs::create_dir_all(&dist_linux).unwrap();
    fs::write(dist_linux.join("Acme-1.0.0-linux-x86_64.tar.zst"), b"zstd").unwrap();
    let desk_err = run_release_command(
        ReleaseAction::Manifest(ReleaseManifestArgs {
            artifacts: vec![dist_linux],
            version: Some("1.0.0".to_owned()),
            app_id: None,
            sequence: 1,
            build_number: None,
            channel: None,
            base_url: None,
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            key_id: None,
            private_key: None,
            delta_dir: None,
            sparkle: None,
            appinstaller: None,
            appinstaller_arch: None,
            sw_manifest: None,
            out_dir: tmp.path().join("dist/publish-linux"),
            dry_run: false,
        }),
        tmp.path(),
        &env,
    )
    .unwrap_err();
    assert!(desk_err.contains("--base-url") && desk_err.contains("[updater].endpoints"), "{desk_err}");
}
