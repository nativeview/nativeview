use super::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn mk_tmp(tag: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!(
        "nv-cache-test-{tag}-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn env_map(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    move |k: &str| map.get(k).cloned()
}

#[test]
fn pinned_rust_channel_matches_workspace_rust_toolchain_toml() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root_toolchain = manifest_dir.join("../../../rust-toolchain.toml");
    if root_toolchain.is_file() {
        let (_, channel) =
            read_rust_toolchain_channel(root_toolchain.parent().unwrap()).expect("channel");
        assert_eq!(
            channel, PINNED_RUST_CHANNEL,
            "PINNED_RUST_CHANNEL must stay synced with root rust-toolchain.toml"
        );
    }
}

#[test]
fn resolve_remote_cache_spec_rejects_unset_endpoint_or_bucket() {
    let empty_env = env_map(&[]);
    let err = resolve_remote_cache_spec(None, None, None, None, false, false, &empty_env)
        .expect_err("must fail when both endpoint and bucket are unset");
    assert!(err.contains("NV_CACHE_ENDPOINT"), "{err}");
    assert!(err.contains("NV_CACHE_BUCKET"), "{err}");

    let err_bkt = resolve_remote_cache_spec(
        Some("https://cache.example.test"),
        None,
        None,
        None,
        false,
        false,
        &empty_env,
    )
    .expect_err("must fail when bucket is unset");
    assert!(err_bkt.contains("NV_CACHE_BUCKET"), "{err_bkt}");

    let err_bad_url = resolve_remote_cache_spec(
        Some("r2.example.test"),
        Some("nv-cache"),
        None,
        None,
        false,
        false,
        &empty_env,
    )
    .expect_err("must reject endpoint without scheme");
    assert!(err_bad_url.contains("https://"), "{err_bad_url}");
}

#[test]
fn resolve_remote_cache_spec_reads_env_defaults_to_readonly_and_renders_valid_toml() {
    let env = env_map(&[
        ("NV_CACHE_ENDPOINT", "https://cache.example.test"),
        ("NV_CACHE_BUCKET", "nv-build-cache"),
    ]);
    let spec = resolve_remote_cache_spec(None, None, None, None, false, false, &env).unwrap();
    assert!(spec.read_only, "must default to read-only");
    assert_eq!(spec.region, "auto");
    assert_eq!(spec.prefix, "nativeview/v1");

    let rendered = render_kache_config_toml(&spec);
    let parsed: toml::Table = toml::from_str(&rendered).expect("rendered config must be valid TOML");
    assert_eq!(parsed["cache"]["remote_readonly"].as_bool(), Some(true));
    assert_eq!(parsed["cache"]["remote"]["type"].as_str(), Some("s3"));
    assert_eq!(
        parsed["cache"]["remote"]["bucket"].as_str(),
        Some("nv-build-cache")
    );
    assert_eq!(
        parsed["cache"]["remote"]["endpoint"].as_str(),
        Some("https://cache.example.test")
    );
    assert_eq!(parsed["cache"]["remote"]["region"].as_str(), Some("auto"));
    assert_eq!(
        parsed["cache"]["remote"]["prefix"].as_str(),
        Some("nativeview/v1")
    );

    let rw_spec = resolve_remote_cache_spec(
        Some("https://write.example.test"),
        Some("nv-write"),
        Some("us-east-1"),
        Some("custom/v2"),
        true,
        false,
        &env,
    )
    .unwrap();
    assert!(!rw_spec.read_only);
    assert_eq!(rw_spec.bucket, "nv-write");
    assert_eq!(rw_spec.region, "us-east-1");
    assert_eq!(rw_spec.prefix, "custom/v2");
}

#[test]
fn detects_machine_specific_abs_paths_in_cargo_rustflags_without_false_positives() {
    let portable = r#"
[target.aarch64-apple-darwin]
rustflags = ["-C", "split-debuginfo=unpacked"]

[target.x86_64-unknown-linux-gnu]
rustflags = ["-C", "linker-features=+lld"]
"#;
    assert!(detect_non_portable_rustflags_in_toml(portable).is_empty());

    let busted = r#"
[build]
rustflags = ["--remap-path-prefix=/opt/custom-toolchain=/src", "-L/opt/homebrew/lib"]

[target.aarch64-apple-darwin]
linker = "/opt/custom-toolchain/bin/ld64.lld"
rustflags = ["-C", "link-arg=-fuse-ld=/usr/local/bin/lld"]

[target.x86_64-pc-windows-msvc]
rustflags = "-L C:\\custom-toolchain\\libs"
"#;
    let findings = detect_non_portable_rustflags_in_toml(busted);
    assert_eq!(findings.len(), 5, "findings: {findings:?}");
    assert!(findings.iter().any(|f| f.contains("/opt/custom-toolchain=/src")));
    assert!(findings.iter().any(|f| f.contains("/opt/homebrew/lib")));
    assert!(findings.iter().any(|f| f.contains("target.aarch64-apple-darwin.linker")));
    assert!(findings.iter().any(|f| f.contains("/usr/local/bin/lld")));
    assert!(findings.iter().any(|f| f.contains("C:\\custom-toolchain\\libs")));
}

#[test]
fn check_toolchain_parity_and_doctor_lines_cover_match_mismatch_and_config() {
    let tmp = mk_tmp("status");
    fs::write(
        tmp.join("rust-toolchain.toml"),
        render_rust_toolchain_toml("1.98.1"),
    )
    .unwrap();
    let spec = RemoteCacheSpec {
        endpoint: "https://cdn.example.test".into(),
        bucket: "nv-cdn".into(),
        region: "auto".into(),
        prefix: "nativeview/v1".into(),
        read_only: true,
    };
    write_kache_config(&tmp.join(".kache.toml"), &spec).unwrap();
    let cargo_cfg = tmp.join("cargo-config.toml");
    fs::write(
        &cargo_cfg,
        "[build]\nrustc-wrapper = \"kache\"\nrustflags = [\"-C\", \"linker=/opt/local/ld\"]\n",
    )
    .unwrap();

    let lines = format_cache_doctor_lines(
        &tmp,
        Some(&cargo_cfg),
        None,
        Some("rustc 1.98.1 (abcdef123 2026-11-12)"),
        Some("kache 2.5.0"),
        &env_map(&[]),
    );
    let joined = lines.join("\n");
    assert!(joined.contains("[OK]   kache          kache 2.5.0"), "{joined}");
    assert!(joined.contains("[OK]   RUSTC_WRAPPER  kache"), "{joined}");
    assert!(joined.contains("[OK]   Toolchain      1.98.1 matches"), "{joined}");
    assert!(
        joined.contains("bucket=nv-cdn endpoint=https://cdn.example.test (read-only"),
        "{joined}"
    );
    assert!(
        joined.contains("[WARN] Cargo Flags") && joined.contains("/opt/local/ld"),
        "{joined}"
    );

    assert!(matches!(
        check_toolchain_parity("1.98.1", Some("rustc 1.97.0 (deadbeef 2026-09-01)")),
        ToolchainParity::Mismatch { .. }
    ));
    assert!(matches!(
        check_toolchain_parity("1.98.1", None),
        ToolchainParity::RustcMissing { .. }
    ));
    assert_eq!(
        build_pull_args(false),
        vec!["sync", "--pull", "--workspace", "--allow-partial"]
    );
    assert_eq!(
        build_pull_args(true),
        vec!["sync", "--pull", "--all", "--allow-partial"]
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn write_kache_config_preserves_existing_toml_keys_and_sections() {
    let tmp = mk_tmp("preserve");
    let cfg_path = tmp.join("config.toml");
    fs::write(
        &cfg_path,
        r#"[cache]
local_max_size = "32GB"
modified_input_guard = true
remote_readonly = false

[cache.remote]
type = "s3"
bucket = "old-bucket"
timeout_secs = 15

[telemetry]
enabled = false
"#,
    )
    .unwrap();

    let spec = RemoteCacheSpec {
        endpoint: "https://new.example.test".into(),
        bucket: "new-bucket".into(),
        region: "auto".into(),
        prefix: "nativeview/v1".into(),
        read_only: true,
    };
    write_kache_config(&cfg_path, &spec).expect("merge existing config");

    let updated = fs::read_to_string(&cfg_path).unwrap();
    let parsed: toml::Table = toml::from_str(&updated).expect("merged config must be valid TOML");
    assert_eq!(parsed["cache"]["local_max_size"].as_str(), Some("32GB"));
    assert_eq!(parsed["cache"]["modified_input_guard"].as_bool(), Some(true));
    assert_eq!(parsed["cache"]["remote_readonly"].as_bool(), Some(true));
    assert_eq!(parsed["cache"]["remote"]["bucket"].as_str(), Some("new-bucket"));
    assert_eq!(
        parsed["cache"]["remote"]["endpoint"].as_str(),
        Some("https://new.example.test")
    );
    assert_eq!(parsed["cache"]["remote"]["region"].as_str(), Some("auto"));
    assert_eq!(
        parsed["cache"]["remote"]["prefix"].as_str(),
        Some("nativeview/v1")
    );
    assert_eq!(parsed["cache"]["remote"]["timeout_secs"].as_integer(), Some(15));
    assert_eq!(parsed["telemetry"]["enabled"].as_bool(), Some(false));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn doctor_lines_handle_empty_env_disable_and_partial_env_merge() {
    let tmp = mk_tmp("env-merge");
    let user_cfg = tmp.join("config.toml");
    let spec = RemoteCacheSpec {
        endpoint: "https://file-cdn.example.test".into(),
        bucket: "file-bucket".into(),
        region: "auto".into(),
        prefix: "nativeview/v1".into(),
        read_only: true,
    };
    write_kache_config(&user_cfg, &spec).unwrap();

    // Explicitly empty `KACHE_S3_BUCKET=""` disables remote even when config file exists.
    let disabled_lines = format_cache_doctor_lines(
        &tmp,
        None,
        Some(&user_cfg),
        Some("rustc 1.98.1 (abcdef 2026-11-12)"),
        Some("kache 2.5.0"),
        &env_map(&[("KACHE_S3_BUCKET", "")]),
    );
    let disabled = disabled_lines.join("\n");
    assert!(
        disabled.contains("[WARN] Remote Cache   disabled (KACHE_S3_BUCKET is explicitly empty)"),
        "{disabled}"
    );
    assert!(!disabled.contains("file-bucket"), "{disabled}");

    // Partial env override (`KACHE_S3_BUCKET` set without `KACHE_S3_ENDPOINT`) merges with config file.
    let merged_lines = format_cache_doctor_lines(
        &tmp,
        None,
        Some(&user_cfg),
        Some("rustc 1.98.1 (abcdef 2026-11-12)"),
        Some("kache 2.5.0"),
        &env_map(&[("KACHE_S3_BUCKET", "override-bucket")]),
    );
    let merged = merged_lines.join("\n");
    assert!(
        merged.contains("bucket=override-bucket endpoint=https://file-cdn.example.test (read-only, source: env + "),
        "{merged}"
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn default_user_kache_config_path_falls_back_to_userprofile_on_windows() {
    let win_appdata = default_user_kache_config_path_for_os(
        true,
        &env_map(&[
            ("APPDATA", "C:\\AppData\\Roaming"),
            ("USERPROFILE", "C:\\Profile"),
        ]),
    );
    assert_eq!(
        win_appdata,
        PathBuf::from("C:\\AppData\\Roaming").join("kache").join("config.toml")
    );

    let win_profile = default_user_kache_config_path_for_os(
        true,
        &env_map(&[("USERPROFILE", "C:\\Profile")]),
    );
    assert_eq!(
        win_profile,
        PathBuf::from("C:\\Profile")
            .join("AppData")
            .join("Roaming")
            .join("kache")
            .join("config.toml")
    );

    let unix_xdg = default_user_kache_config_path_for_os(
        false,
        &env_map(&[("XDG_CONFIG_HOME", "/opt/xdg")]),
    );
    assert_eq!(unix_xdg, PathBuf::from("/opt/xdg/kache/config.toml"));
}

#[test]
fn public_cdn_setup_pull_credentials_and_status_reporting() {
    // `--public` prefers `NV_CACHE_PUBLIC_ENDPOINT`, forces `read_only = true`, and rejects `--read-write`.
    let pub_env = env_map(&[
        ("NV_CACHE_PUBLIC_ENDPOINT", "https://edge-cdn.example.test"),
        ("NV_CACHE_ENDPOINT", "https://private-r2.example.test"),
        ("NV_CACHE_BUCKET", "nv-build-cache"),
    ]);
    let spec = resolve_remote_cache_spec(None, None, None, None, false, true, &pub_env).unwrap();
    assert!(spec.read_only);
    assert_eq!(spec.endpoint, "https://edge-cdn.example.test");
    assert_eq!(spec.bucket, "nv-build-cache");

    let conflict = resolve_remote_cache_spec(None, None, None, None, true, true, &pub_env)
        .expect_err("must reject --public with --read-write");
    assert!(conflict.contains("--public"), "{conflict}");

    let ro_state = ActiveRemoteState::Configured(KacheRemoteSummary {
        source: "/tmp/config.toml".into(),
        bucket: Some("nv-build-cache".into()),
        endpoint: Some("https://edge-cdn.example.test".into()),
        region: Some("auto".into()),
        prefix: Some("nativeview/v1".into()),
        read_only: Some(true),
    });
    let rw_state = ActiveRemoteState::Configured(KacheRemoteSummary {
        source: "/tmp/config.toml".into(),
        bucket: Some("nv-build-cache".into()),
        endpoint: Some("https://private-r2.example.test".into()),
        region: Some("auto".into()),
        prefix: Some("nativeview/v1".into()),
        read_only: Some(false),
    });

    // Injects dummy `public`/`public` when read-only + unset AWS creds + `--public` or `NV_CACHE_PUBLIC=1`.
    assert_eq!(
        resolve_pull_public_credentials(true, &ro_state, &env_map(&[])).unwrap(),
        Some(("public", "public"))
    );
    assert_eq!(
        resolve_pull_public_credentials(false, &ro_state, &env_map(&[("NV_CACHE_PUBLIC", "1")]))
            .unwrap(),
        Some(("public", "public"))
    );
    // Does not inject when neither `--public` nor `NV_CACHE_PUBLIC=1` is set.
    assert_eq!(
        resolve_pull_public_credentials(false, &ro_state, &env_map(&[])).unwrap(),
        None
    );
    // Preserves real AWS credentials if already present in the environment.
    assert_eq!(
        resolve_pull_public_credentials(
            true,
            &ro_state,
            &env_map(&[
                ("AWS_ACCESS_KEY_ID", "real-key"),
                ("AWS_SECRET_ACCESS_KEY", "real-secret"),
            ])
        )
        .unwrap(),
        None
    );
    // Rejects `--public` against an explicitly read-write remote.
    assert!(resolve_pull_public_credentials(true, &rw_state, &env_map(&[])).is_err());

    // `nv cache status` clearly reports public CDN mode when active via `NV_CACHE_PUBLIC=1` or dummy creds.
    let tmp = mk_tmp("public-status");
    write_kache_config(&tmp.join(".kache.toml"), &spec).unwrap();
    let status_via_env = format_cache_doctor_lines(
        &tmp,
        None,
        None,
        Some("rustc 1.98.1 (abcdef 2026-11-12)"),
        Some("kache 2.5.0"),
        &env_map(&[("NV_CACHE_PUBLIC", "1")]),
    )
    .join("\n");
    assert!(status_via_env.contains("(read-only, public CDN"), "{status_via_env}");
    assert!(status_via_env.contains("Cache Auth     public read-only Edge CDN mode"), "{status_via_env}");

    let status_via_creds = format_cache_doctor_lines(
        &tmp,
        None,
        None,
        Some("rustc 1.98.1 (abcdef 2026-11-12)"),
        Some("kache 2.5.0"),
        &env_map(&[
            ("AWS_ACCESS_KEY_ID", "public"),
            ("AWS_SECRET_ACCESS_KEY", "public"),
        ]),
    )
    .join("\n");
    assert!(status_via_creds.contains("(read-only, public CDN"), "{status_via_creds}");

    let _ = fs::remove_dir_all(&tmp);
}
