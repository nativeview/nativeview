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
    let err = resolve_remote_cache_spec(None, None, None, None, false, &empty_env)
        .expect_err("must fail when both endpoint and bucket are unset");
    assert!(err.contains("NV_CACHE_ENDPOINT"), "{err}");
    assert!(err.contains("NV_CACHE_BUCKET"), "{err}");

    let err_bkt = resolve_remote_cache_spec(
        Some("https://cache.example.test"),
        None,
        None,
        None,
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
    let spec = resolve_remote_cache_spec(None, None, None, None, false, &env).unwrap();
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
rustflags = ["--remap-path-prefix=/Users/alice=/src", "-L/opt/homebrew/lib"]

[target.aarch64-apple-darwin]
linker = "/opt/homebrew/bin/ld64.lld"
rustflags = ["-C", "link-arg=-fuse-ld=/usr/local/bin/lld"]

[target.x86_64-pc-windows-msvc]
rustflags = "-L C:\\Users\\bob\\libs"
"#;
    let findings = detect_non_portable_rustflags_in_toml(busted);
    assert_eq!(findings.len(), 5, "findings: {findings:?}");
    assert!(findings.iter().any(|f| f.contains("/Users/alice")));
    assert!(findings.iter().any(|f| f.contains("/opt/homebrew/lib")));
    assert!(findings.iter().any(|f| f.contains("target.aarch64-apple-darwin.linker")));
    assert!(findings.iter().any(|f| f.contains("/usr/local/bin/lld")));
    assert!(findings.iter().any(|f| f.contains("C:\\Users\\bob\\libs")));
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
