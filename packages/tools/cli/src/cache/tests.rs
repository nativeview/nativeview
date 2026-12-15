use super::*;
use std::collections::HashMap;
use std::fs;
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

fn s3_spec(endpoint: &str, bucket: &str, region: &str, prefix: &str, read_only: bool) -> RemoteCacheSpec {
    RemoteCacheSpec {
        backend: RemoteCacheBackend::S3 {
            endpoint: endpoint.into(),
            bucket: bucket.into(),
            region: region.into(),
        },
        prefix: prefix.into(),
        read_only,
    }
}

fn oci_spec(repository: &str, prefix: &str, read_only: bool) -> RemoteCacheSpec {
    RemoteCacheSpec {
        backend: RemoteCacheBackend::Oci {
            repository: repository.into(),
        },
        prefix: prefix.into(),
        read_only,
    }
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
fn resolve_remote_cache_spec_defaults_to_public_oci_and_validates_s3_overrides() {
    let empty_env = env_map(&[]);

    // Bare `nv cache setup` and `nv cache setup --public` default to read-only public GHCR OCI.
    let default_oci = resolve_remote_cache_spec(SetupSpecInput::default(), &empty_env)
        .expect("bare setup must default to public OCI");
    assert!(default_oci.read_only);
    assert_eq!(default_oci.prefix, "nativeview/v1");
    assert_eq!(
        default_oci.backend,
        RemoteCacheBackend::Oci {
            repository: DEFAULT_PUBLIC_OCI_REPOSITORY.into()
        }
    );

    let public_oci = resolve_remote_cache_spec(
        SetupSpecInput {
            public: true,
            ..SetupSpecInput::default()
        },
        &empty_env,
    )
    .expect("--public with no S3 flags must default to public OCI");
    assert_eq!(public_oci, default_oci);

    // Rendered OCI TOML is valid and matches kache 2.5.0 schema.
    let rendered = render_kache_config_toml(&default_oci);
    let parsed: toml::Table = toml::from_str(&rendered).expect("valid OCI TOML");
    assert_eq!(parsed["cache"]["remote_readonly"].as_bool(), Some(true));
    assert_eq!(parsed["cache"]["remote"]["type"].as_str(), Some("oci"));
    assert_eq!(
        parsed["cache"]["remote"]["repository"].as_str(),
        Some("ghcr.io/nativeview/kache-cache")
    );
    assert_eq!(
        parsed["cache"]["remote"]["prefix"].as_str(),
        Some("nativeview/v1")
    );

    // Custom OCI repository via flag or env, and rejection of invalid OCI repo strings.
    let custom_oci = resolve_remote_cache_spec(
        SetupSpecInput {
            oci_repository: Some("ghcr.io/acme/custom-cache"),
            read_write: true,
            ..SetupSpecInput::default()
        },
        &empty_env,
    )
    .unwrap();
    assert!(!custom_oci.read_only);
    assert_eq!(
        custom_oci.backend,
        RemoteCacheBackend::Oci {
            repository: "ghcr.io/acme/custom-cache".into()
        }
    );
    assert!(
        resolve_remote_cache_spec(
            SetupSpecInput {
                oci_repository: Some("https://ghcr.io/acme/cache"),
                ..SetupSpecInput::default()
            },
            &empty_env
        )
        .is_err()
    );

    // Partial S3 flags fail with actionable messages.
    let err_bkt = resolve_remote_cache_spec(
        SetupSpecInput {
            endpoint: Some("https://cache.example.test"),
            ..SetupSpecInput::default()
        },
        &empty_env,
    )
    .expect_err("must fail when bucket is unset");
    assert!(err_bkt.contains("NV_CACHE_BUCKET"), "{err_bkt}");

    let err_bad_url = resolve_remote_cache_spec(
        SetupSpecInput {
            endpoint: Some("r2.example.test"),
            bucket: Some("nv-cache"),
            ..SetupSpecInput::default()
        },
        &empty_env,
    )
    .expect_err("must reject endpoint without scheme");
    assert!(err_bad_url.contains("https://"), "{err_bad_url}");
}

#[test]
fn resolve_remote_cache_spec_reads_s3_env_defaults_to_readonly_and_renders_valid_toml() {
    let env = env_map(&[
        ("NV_CACHE_ENDPOINT", "https://cache.example.test"),
        ("NV_CACHE_BUCKET", "nv-build-cache"),
    ]);
    let spec = resolve_remote_cache_spec(SetupSpecInput::default(), &env).unwrap();
    assert!(spec.read_only, "must default to read-only");
    assert_eq!(spec.prefix, "nativeview/v1");
    assert_eq!(
        spec.backend,
        RemoteCacheBackend::S3 {
            endpoint: "https://cache.example.test".into(),
            bucket: "nv-build-cache".into(),
            region: "auto".into(),
        }
    );

    let rendered = render_kache_config_toml(&spec);
    let parsed: toml::Table = toml::from_str(&rendered).expect("rendered config must be valid TOML");
    assert_eq!(parsed["cache"]["remote_readonly"].as_bool(), Some(true));
    assert_eq!(parsed["cache"]["remote"]["type"].as_str(), Some("s3"));
    assert_eq!(parsed["cache"]["remote"]["bucket"].as_str(), Some("nv-build-cache"));
    assert_eq!(
        parsed["cache"]["remote"]["endpoint"].as_str(),
        Some("https://cache.example.test")
    );
    assert_eq!(parsed["cache"]["remote"]["region"].as_str(), Some("auto"));
    assert_eq!(parsed["cache"]["remote"]["prefix"].as_str(), Some("nativeview/v1"));

    let rw_spec = resolve_remote_cache_spec(
        SetupSpecInput {
            endpoint: Some("https://write.example.test"),
            bucket: Some("nv-write"),
            region: Some("us-east-1"),
            prefix: Some("custom/v2"),
            read_write: true,
            ..SetupSpecInput::default()
        },
        &env,
    )
    .unwrap();
    assert!(!rw_spec.read_only);
    assert_eq!(rw_spec.prefix, "custom/v2");
    assert_eq!(
        rw_spec.backend,
        RemoteCacheBackend::S3 {
            endpoint: "https://write.example.test".into(),
            bucket: "nv-write".into(),
            region: "us-east-1".into(),
        }
    );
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
fn check_toolchain_parity_and_doctor_lines_cover_oci_s3_and_empty_oci_env_warning() {
    let tmp = mk_tmp("status");
    fs::write(
        tmp.join("rust-toolchain.toml"),
        render_rust_toolchain_toml("1.100.1"),
    )
    .unwrap();
    write_kache_config(
        &tmp.join(".kache.toml"),
        &oci_spec(DEFAULT_PUBLIC_OCI_REPOSITORY, "nativeview/v1", true),
    )
    .unwrap();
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
        Some("rustc 1.100.1 (abcdef123 2026-11-12)"),
        Some("kache 2.5.0"),
        &env_map(&[]),
    );
    let joined = lines.join("\n");
    assert!(joined.contains("[OK]   kache          kache 2.5.0"), "{joined}");
    assert!(joined.contains("[OK]   RUSTC_WRAPPER  kache"), "{joined}");
    assert!(joined.contains("[OK]   Toolchain      1.100.1 matches"), "{joined}");
    assert!(
        joined.contains(
            "type=oci repository=ghcr.io/nativeview/kache-cache prefix=nativeview/v1 (read-only, anonymous"
        ),
        "{joined}"
    );
    assert!(joined.contains("anonymous public OCI pull mode"), "{joined}");
    assert!(
        joined.contains("[WARN] Cargo Flags") && joined.contains("/opt/local/ld"),
        "{joined}"
    );

    // Empty `KACHE_OCI_PASSWORD=""` must emit an explicit warning.
    let warn_empty = format_cache_doctor_lines(
        &tmp,
        None,
        None,
        Some("rustc 1.100.1 (abcdef123 2026-11-12)"),
        Some("kache 2.5.0"),
        &env_map(&[("KACHE_OCI_PASSWORD", "")]),
    )
    .join("\n");
    assert!(
        warn_empty.contains("[WARN] Cache Auth     empty env var(s) KACHE_OCI_PASSWORD"),
        "{warn_empty}"
    );

    // Authenticated OCI reporting.
    let auth_oci = format_cache_doctor_lines(
        &tmp,
        None,
        None,
        Some("rustc 1.100.1 (abcdef123 2026-11-12)"),
        Some("kache 2.5.0"),
        &env_map(&[("KACHE_OCI_TOKEN", "ghp_test")]),
    )
    .join("\n");
    assert!(auth_oci.contains("(read-only, authenticated"), "{auth_oci}");

    assert!(matches!(
        check_toolchain_parity("1.100.1", Some("rustc 1.97.0 (deadbeef 2026-09-01)")),
        ToolchainParity::Mismatch { .. }
    ));
    assert!(matches!(
        check_toolchain_parity("1.100.1", None),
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
fn write_kache_config_preserves_keys_and_cleans_stale_backend_keys_on_switch() {
    let tmp = mk_tmp("preserve-switch");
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
region = "auto"
endpoint = "https://old.example.test"
timeout_secs = 15

[telemetry]
enabled = false
"#,
    )
    .unwrap();

    // Switch S3 -> OCI: preserves local_max_size/modified_input_guard/timeout_secs/telemetry, removes S3 keys.
    write_kache_config(
        &cfg_path,
        &oci_spec(DEFAULT_PUBLIC_OCI_REPOSITORY, "nativeview/v1", true),
    )
    .expect("switch S3 -> OCI");
    let oci_parsed: toml::Table = toml::from_str(&fs::read_to_string(&cfg_path).unwrap()).unwrap();
    assert_eq!(oci_parsed["cache"]["local_max_size"].as_str(), Some("32GB"));
    assert_eq!(oci_parsed["cache"]["modified_input_guard"].as_bool(), Some(true));
    assert_eq!(oci_parsed["cache"]["remote_readonly"].as_bool(), Some(true));
    assert_eq!(oci_parsed["cache"]["remote"]["type"].as_str(), Some("oci"));
    assert_eq!(
        oci_parsed["cache"]["remote"]["repository"].as_str(),
        Some(DEFAULT_PUBLIC_OCI_REPOSITORY)
    );
    assert_eq!(oci_parsed["cache"]["remote"]["prefix"].as_str(), Some("nativeview/v1"));
    assert_eq!(oci_parsed["cache"]["remote"]["timeout_secs"].as_integer(), Some(15));
    assert!(oci_parsed["cache"]["remote"].get("bucket").is_none());
    assert!(oci_parsed["cache"]["remote"].get("region").is_none());
    assert!(oci_parsed["cache"]["remote"].get("endpoint").is_none());
    assert_eq!(oci_parsed["telemetry"]["enabled"].as_bool(), Some(false));

    // Switch OCI -> S3: removes stale `repository`, preserves user keys.
    write_kache_config(
        &cfg_path,
        &s3_spec("https://new.example.test", "new-bucket", "auto", "nativeview/v1", true),
    )
    .expect("switch OCI -> S3");
    let s3_parsed: toml::Table = toml::from_str(&fs::read_to_string(&cfg_path).unwrap()).unwrap();
    assert_eq!(s3_parsed["cache"]["local_max_size"].as_str(), Some("32GB"));
    assert_eq!(s3_parsed["cache"]["remote"]["type"].as_str(), Some("s3"));
    assert_eq!(s3_parsed["cache"]["remote"]["bucket"].as_str(), Some("new-bucket"));
    assert!(s3_parsed["cache"]["remote"].get("repository").is_none());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn doctor_lines_handle_empty_env_disable_and_partial_env_merge() {
    let tmp = mk_tmp("env-merge");
    let user_cfg = tmp.join("config.toml");
    write_kache_config(
        &user_cfg,
        &s3_spec("https://file-cdn.example.test", "file-bucket", "auto", "nativeview/v1", true),
    )
    .unwrap();

    // Explicitly empty `KACHE_S3_BUCKET=""` disables remote even when config file exists.
    let disabled = format_cache_doctor_lines(
        &tmp,
        None,
        Some(&user_cfg),
        Some("rustc 1.100.1 (abcdef 2026-11-12)"),
        Some("kache 2.5.0"),
        &env_map(&[("KACHE_S3_BUCKET", "")]),
    )
    .join("\n");
    assert!(
        disabled.contains("[WARN] Remote Cache   disabled (KACHE_S3_BUCKET is explicitly empty)"),
        "{disabled}"
    );
    assert!(!disabled.contains("file-bucket"), "{disabled}");

    // Partial env override merges with config file.
    let merged = format_cache_doctor_lines(
        &tmp,
        None,
        Some(&user_cfg),
        Some("rustc 1.100.1 (abcdef 2026-11-12)"),
        Some("kache 2.5.0"),
        &env_map(&[("KACHE_S3_BUCKET", "override-bucket")]),
    )
    .join("\n");
    assert!(
        merged.contains(
            "bucket=override-bucket endpoint=https://file-cdn.example.test (read-only, source: env + "
        ),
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
fn cache_pull_plan_skips_sync_for_oci_unless_all_and_handles_s3_public_cdn() {
    // OCI pull without `--all` informs user of O(1) on-demand fetch instead of running `sync --pull`.
    let oci_state = ActiveRemoteState::Configured(KacheRemoteSummary {
        source: "/tmp/config.toml".into(),
        remote_type: Some("oci".into()),
        repository: Some(DEFAULT_PUBLIC_OCI_REPOSITORY.into()),
        bucket: None,
        endpoint: None,
        region: None,
        prefix: Some("nativeview/v1".into()),
        read_only: Some(true),
    });
    assert_eq!(
        plan_cache_pull(false, false, &oci_state, &env_map(&[])).unwrap(),
        CachePullPlan::OciOnDemand {
            repository: DEFAULT_PUBLIC_OCI_REPOSITORY.into()
        }
    );
    assert_eq!(
        plan_cache_pull(true, true, &oci_state, &env_map(&[])).unwrap(),
        CachePullPlan::InvokeKache {
            args: vec!["sync", "--pull", "--all", "--allow-partial"],
            public_s3_creds: None,
        }
    );

    // S3 public Edge CDN setup + pull credentials + status reporting.
    let pub_env = env_map(&[
        ("NV_CACHE_PUBLIC_ENDPOINT", "https://edge-cdn.example.test"),
        ("NV_CACHE_ENDPOINT", "https://private-r2.example.test"),
        ("NV_CACHE_BUCKET", "nv-build-cache"),
    ]);
    let spec = resolve_remote_cache_spec(
        SetupSpecInput {
            public: true,
            ..SetupSpecInput::default()
        },
        &pub_env,
    )
    .unwrap();
    assert!(spec.read_only);
    assert_eq!(
        spec.backend,
        RemoteCacheBackend::S3 {
            endpoint: "https://edge-cdn.example.test".into(),
            bucket: "nv-build-cache".into(),
            region: "auto".into(),
        }
    );

    assert!(
        resolve_remote_cache_spec(
            SetupSpecInput {
                read_write: true,
                public: true,
                ..SetupSpecInput::default()
            },
            &pub_env
        )
        .is_err()
    );

    let ro_s3 = ActiveRemoteState::Configured(KacheRemoteSummary {
        source: "/tmp/config.toml".into(),
        remote_type: Some("s3".into()),
        repository: None,
        bucket: Some("nv-build-cache".into()),
        endpoint: Some("https://edge-cdn.example.test".into()),
        region: Some("auto".into()),
        prefix: Some("nativeview/v1".into()),
        read_only: Some(true),
    });
    let rw_s3 = ActiveRemoteState::Configured(KacheRemoteSummary {
        source: "/tmp/config.toml".into(),
        remote_type: Some("s3".into()),
        repository: None,
        bucket: Some("nv-build-cache".into()),
        endpoint: Some("https://private-r2.example.test".into()),
        region: Some("auto".into()),
        prefix: Some("nativeview/v1".into()),
        read_only: Some(false),
    });

    assert_eq!(
        resolve_pull_public_credentials(true, &ro_s3, &env_map(&[])).unwrap(),
        Some(("public", "public"))
    );
    assert_eq!(
        resolve_pull_public_credentials(false, &ro_s3, &env_map(&[("NV_CACHE_PUBLIC", "1")]))
            .unwrap(),
        Some(("public", "public"))
    );
    assert_eq!(
        resolve_pull_public_credentials(false, &ro_s3, &env_map(&[])).unwrap(),
        None
    );
    assert_eq!(
        resolve_pull_public_credentials(
            true,
            &ro_s3,
            &env_map(&[
                ("AWS_ACCESS_KEY_ID", "real-key"),
                ("AWS_SECRET_ACCESS_KEY", "real-secret"),
            ])
        )
        .unwrap(),
        None
    );
    assert!(resolve_pull_public_credentials(true, &rw_s3, &env_map(&[])).is_err());

    let tmp = mk_tmp("public-s3-status");
    write_kache_config(&tmp.join(".kache.toml"), &spec).unwrap();
    let status_via_env = format_cache_doctor_lines(
        &tmp,
        None,
        None,
        Some("rustc 1.100.1 (abcdef 2026-11-12)"),
        Some("kache 2.5.0"),
        &env_map(&[("NV_CACHE_PUBLIC", "1")]),
    )
    .join("\n");
    assert!(status_via_env.contains("(read-only, public CDN"), "{status_via_env}");
    assert!(
        status_via_env.contains("Cache Auth     public read-only Edge CDN mode"),
        "{status_via_env}"
    );
    let _ = fs::remove_dir_all(&tmp);
}
