use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn mk_tmp(tag: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!(
        "nv-new-app-{tag}-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[test]
fn scaffolds_valid_standalone_external_app_with_pinned_toolchain() {
    let tmp = mk_tmp("basic");
    scaffold_external_app_with_options(
        &tmp,
        "demo-app",
        "0.1.0",
        &ScaffoldCacheOptions::default(),
        &|_| None,
    )
    .expect("scaffold app");
    let cargo = fs::read_to_string(tmp.join("Cargo.toml")).unwrap();
    assert!(cargo.contains("name = \"demo-app\""));
    assert!(cargo.contains("nativeview = { version = \"=0.1.0\""));
    assert!(cargo.contains("web = [\"nativeview/web\""));
    assert!(tmp.join("nativeview.toml").is_file());
    let toolchain = fs::read_to_string(tmp.join("rust-toolchain.toml")).unwrap();
    assert!(
        toolchain.contains(&format!("channel = \"{}\"", crate::cache::PINNED_RUST_CHANNEL)),
        "{toolchain}"
    );
    assert!(
        toolchain.contains("targets = [\"wasm32-unknown-unknown\"]"),
        "{toolchain}"
    );
    assert!(!tmp.join(".kache.toml").exists());
    let manifest = nativeview_cli::manifest::NvManifest::load_for_dir(&tmp)
        .expect("scaffolded nativeview.toml must parse cleanly");
    assert_eq!(manifest.app.id.as_deref(), Some("com.example.demo-app"));
    let lib_rs = fs::read_to_string(tmp.join("src/lib.rs")).unwrap();
    assert!(lib_rs.contains("ReactiveAppSpec"));
    assert!(lib_rs.contains("ReactiveSurfaceApp"));
    assert!(lib_rs.contains("mount_reactive_app"));
    assert!(lib_rs.contains("view!"));
    assert!(tmp.join("web/index.html").is_file());
    let readme = fs::read_to_string(tmp.join("README.md")).unwrap();
    assert!(readme.contains("ghcr.io/nativeview/kache-cache"), "{readme}");
    assert!(readme.contains("nv cache setup"), "{readme}");
    let _ = fs::remove_dir_all(&tmp);

    let tmp_no_cache = mk_tmp("no-cache");
    scaffold_external_app_with_options(
        &tmp_no_cache,
        "quiet-app",
        "0.1.0",
        &ScaffoldCacheOptions {
            no_cache: true,
            ..ScaffoldCacheOptions::default()
        },
        &|k| match k {
            "NV_CACHE_ENDPOINT" => Some("https://env-cdn.example.test".into()),
            "NV_CACHE_BUCKET" => Some("nv-env-cdn".into()),
            _ => None,
        },
    )
    .expect("scaffold app with --no-cache");
    assert!(!tmp_no_cache.join(".kache.toml").exists());
    let no_cache_readme = fs::read_to_string(tmp_no_cache.join("README.md")).unwrap();
    assert!(!no_cache_readme.contains("kache-cache"), "{no_cache_readme}");
    assert!(!no_cache_readme.contains("nv cache setup"), "{no_cache_readme}");
    let _ = fs::remove_dir_all(&tmp_no_cache);
}

#[test]
fn scaffolds_all_starter_templates_with_valid_manifests_and_zero_unwraps() {
    for (template, name) in [
        (AppTemplate::DesktopWorkspace, "acme-studio"),
        (AppTemplate::MobileConsumer, "pocket-reader"),
        (AppTemplate::FullstackDocker, "cloud-portal"),
    ] {
        let tmp = mk_tmp(template.slug());
        scaffold_template_with_options(
            &tmp,
            name,
            template,
            "0.2.0",
            &ScaffoldCacheOptions::default(),
            &|_| None,
        )
        .expect("scaffold starter template");

        let manifest = nativeview_cli::manifest::NvManifest::load_for_dir(&tmp)
            .expect("starter nativeview.toml must parse cleanly");
        assert_eq!(manifest.app.name.as_deref(), Some(name));
        assert_eq!(manifest.app.id.as_deref(), Some(format!("com.example.{name}").as_str()));

        let lib_rs = fs::read_to_string(tmp.join("src/lib.rs")).unwrap();
        assert!(!lib_rs.contains(".unwrap()"), "production template must not use .unwrap()");
        assert!(!lib_rs.contains(".expect("), "production template must not use .expect(");

        match template {
            AppTemplate::DesktopWorkspace => {
                assert!(manifest.app.multi_scene);
                assert!(lib_rs.contains("CommandPalette"));
                assert!(lib_rs.contains("SidebarLayout"));
                assert!(lib_rs.contains("SplitPane"));
                assert!(lib_rs.contains("use_shortcut"));
            }
            AppTemplate::MobileConsumer => {
                assert_eq!(manifest.apple.min_ios, "17.0");
                assert_eq!(manifest.android.min_sdk, 26);
                assert_eq!(manifest.android.target_sdk, 35);
                assert!(lib_rs.contains("AppShell"));
                assert!(lib_rs.contains("BottomSheet"));
                assert!(lib_rs.contains("NodeHapticExt"));
                assert!(lib_rs.contains("NodeGestureExt"));
            }
            AppTemplate::FullstackDocker => {
                let main_rs = fs::read_to_string(tmp.join("src/main.rs")).unwrap();
                let dockerfile = fs::read_to_string(tmp.join("Dockerfile")).unwrap();
                let dockerignore = fs::read_to_string(tmp.join(".dockerignore")).unwrap();
                assert!(!main_rs.contains(".unwrap()"));
                assert!(!main_rs.contains(".expect("));
                assert!(main_rs.contains("/healthz"));
                assert!(main_rs.contains("serve_service_with_shutdown"));
                assert!(main_rs.contains("SignalKind::terminate"));
                assert!(dockerfile.contains("AS web-builder"));
                assert!(dockerfile.contains("AS server-builder"));
                assert!(dockerfile.contains("AS runtime"));
                assert!(dockerfile.contains("HEALTHCHECK"));
                assert!(dockerfile.contains("STOPSIGNAL SIGTERM"));
                assert!(dockerfile.contains("nv build --target web"));
                assert!(dockerignore.contains("target/"));
            }
            AppTemplate::Basic => {}
        }

        let _ = fs::remove_dir_all(&tmp);
    }
}

#[test]
fn scaffolds_readonly_kache_toml_from_flags_or_env_and_rejects_partial() {
    let tmp_flags = mk_tmp("flags");
    let opts = ScaffoldCacheOptions {
        endpoint: Some("https://cdn.example.test".into()),
        bucket: Some("nv-cdn".into()),
        region: None,
        prefix: None,
        no_cache: false,
    };
    scaffold_external_app_with_options(&tmp_flags, "demo-app", "0.1.0", &opts, &|_| None)
        .expect("scaffold with cache flags");
    let kache_toml = fs::read_to_string(tmp_flags.join(".kache.toml")).unwrap();
    assert!(kache_toml.contains("remote_readonly = true"), "{kache_toml}");
    assert!(kache_toml.contains("bucket = \"nv-cdn\""), "{kache_toml}");
    assert!(kache_toml.contains("endpoint = \"https://cdn.example.test\""), "{kache_toml}");
    let _ = fs::remove_dir_all(&tmp_flags);

    let tmp_env = mk_tmp("env");
    scaffold_external_app_with_options(
        &tmp_env,
        "demo-env",
        "0.1.0",
        &ScaffoldCacheOptions::default(),
        &|k| match k {
            "NV_CACHE_ENDPOINT" => Some("https://env-cdn.example.test".into()),
            "NV_CACHE_BUCKET" => Some("nv-env-cdn".into()),
            "NV_PINNED_RUST_CHANNEL" => Some("1.99.0".into()),
            _ => None,
        },
    )
    .expect("scaffold with cache env");
    let toolchain = fs::read_to_string(tmp_env.join("rust-toolchain.toml")).unwrap();
    assert!(toolchain.contains("channel = \"1.99.0\""), "{toolchain}");
    let kache_toml = fs::read_to_string(tmp_env.join(".kache.toml")).unwrap();
    assert!(kache_toml.contains("remote_readonly = true"));
    assert!(kache_toml.contains("bucket = \"nv-env-cdn\""));
    let _ = fs::remove_dir_all(&tmp_env);

    let tmp_partial = mk_tmp("partial");
    let partial_opts = ScaffoldCacheOptions {
        endpoint: Some("https://cdn.example.test".into()),
        bucket: None,
        region: None,
        prefix: None,
        no_cache: false,
    };
    let err = scaffold_external_app_with_options(
        &tmp_partial,
        "demo-partial",
        "0.1.0",
        &partial_opts,
        &|_| None,
    )
    .expect_err("must reject partial cache configuration");
    assert!(err.contains("NV_CACHE_BUCKET"), "{err}");
    assert!(!tmp_partial.exists(), "must not create files on validation error");

    let tmp_region_only = mk_tmp("region-only");
    let region_only = ScaffoldCacheOptions {
        endpoint: None,
        bucket: None,
        region: Some("us-east-1".into()),
        prefix: None,
        no_cache: false,
    };
    let err_region = scaffold_external_app_with_options(
        &tmp_region_only,
        "demo-region",
        "0.1.0",
        &region_only,
        &|_| None,
    )
    .expect_err("must reject --cache-region without endpoint/bucket");
    assert!(err_region.contains("NV_CACHE_ENDPOINT"), "{err_region}");
    assert!(err_region.contains("NV_CACHE_BUCKET"), "{err_region}");
    assert!(!tmp_region_only.exists());

    let tmp_prefix_only = mk_tmp("prefix-only");
    let prefix_only = ScaffoldCacheOptions {
        endpoint: None,
        bucket: None,
        region: None,
        prefix: Some("custom/v1".into()),
        no_cache: false,
    };
    let err_prefix = scaffold_external_app_with_options(
        &tmp_prefix_only,
        "demo-prefix",
        "0.1.0",
        &prefix_only,
        &|_| None,
    )
    .expect_err("must reject --cache-prefix without endpoint/bucket");
    assert!(err_prefix.contains("NV_CACHE_ENDPOINT"), "{err_prefix}");
    assert!(err_prefix.contains("NV_CACHE_BUCKET"), "{err_prefix}");
    assert!(!tmp_prefix_only.exists());
}

#[test]
fn cli_parses_starter_template_flags_for_new_and_init() {
    use clap::Parser;

    assert!(matches!(
        crate::Cli::try_parse_from([
            "nv",
            "new",
            "app",
            "acme-studio",
            "--template",
            "desktop-workspace",
        ])
        .unwrap()
        .command,
        crate::Commands::New {
            action: NewAction::App {
                template: AppTemplate::DesktopWorkspace,
                ..
            }
        }
    ));
    assert!(matches!(
        crate::Cli::try_parse_from([
            "nv",
            "new",
            "app",
            "pocket-reader",
            "--template",
            "mobile-consumer",
        ])
        .unwrap()
        .command,
        crate::Commands::New {
            action: NewAction::App {
                template: AppTemplate::MobileConsumer,
                ..
            }
        }
    ));
    assert!(matches!(
        crate::Cli::try_parse_from([
            "nv",
            "new",
            "app",
            "cloud-portal",
            "--template",
            "fullstack-docker",
        ])
        .unwrap()
        .command,
        crate::Commands::New {
            action: NewAction::App {
                template: AppTemplate::FullstackDocker,
                ..
            }
        }
    ));
    assert!(matches!(
        crate::Cli::try_parse_from(["nv", "init", "--template", "desktop-workspace"])
            .unwrap()
            .command,
        crate::Commands::Init(crate::InitArgs {
            template: AppTemplate::DesktopWorkspace,
            ..
        })
    ));
}
