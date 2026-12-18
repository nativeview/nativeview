use std::path::PathBuf;

use clap::Parser;

use crate::codegen::CodegenAction;
use crate::docs::DocsAction;
use crate::{Cli, Commands};

#[test]
fn cli_parses_codegen_docs_build_run_sdk_and_errors() {
    match Cli::try_parse_from(["nv", "codegen", "hybrid", "specs/crypto.rs"])
        .unwrap()
        .command
    {
        Commands::Codegen {
            action: CodegenAction::Hybrid { spec, target, out },
        } => {
            assert_eq!(spec, PathBuf::from("specs/crypto.rs"));
            assert_eq!(target, "all");
            assert_eq!(out, PathBuf::from("generated/hybrid"));
        }
        _ => panic!("expected Codegen Hybrid defaults"),
    }

    match Cli::try_parse_from([
        "nv",
        "docs",
        "build",
        "--content",
        "docs/content",
        "--out",
        "/tmp/docs-out",
        "--base-path",
        "/nativeview",
        "--skip-wasm",
    ])
    .unwrap()
    .command
    {
        Commands::Docs {
            action:
                DocsAction::Build {
                    content,
                    out,
                    base_path,
                    skip_wasm,
                    ..
                },
        } => {
            assert_eq!(content, PathBuf::from("docs/content"));
            assert_eq!(out, PathBuf::from("/tmp/docs-out"));
            assert_eq!(base_path, "/nativeview");
            assert!(skip_wasm);
        }
        _ => panic!("expected Docs Build"),
    }

    assert!(matches!(
        Cli::try_parse_from(["nv", "docs", "check"]).unwrap().command,
        Commands::Docs {
            action: DocsAction::Check { .. }
        }
    ));
    assert!(matches!(
        Cli::try_parse_from(["nv", "docs", "validate", "--generic"])
            .unwrap()
            .command,
        Commands::Docs {
            action: DocsAction::Check { generic: true, .. }
        }
    ));
    assert!(matches!(
        Cli::try_parse_from(["nv", "docs", "serve", "--port", "4173"])
            .unwrap()
            .command,
        Commands::Docs {
            action: DocsAction::Dev { port: 4173, .. }
        }
    ));

    // `nv build` and `nv run`
    match Cli::try_parse_from([
        "nv",
        "build",
        "packages/modules/camera/example",
        "-t",
        "macos",
        "--shell",
        "skia",
        "--release",
        "--out",
        "/tmp/cam-out",
        "--sdk-root",
        "/opt/nv",
        "--dry-run",
    ])
    .unwrap()
    .command
    {
        Commands::Build(crate::BuildArgs {
            app_path,
            package,
            target,
            shell,
            kit,
            platforms,
            release,
            out,
            sdk_root,
            dry_run,
            ..
        }) => {
            assert_eq!(app_path, Some(PathBuf::from("packages/modules/camera/example")));
            assert!(package.is_none());
            assert_eq!(target.as_deref(), Some("macos"));
            assert_eq!(shell.as_deref(), Some("skia"));
            assert!(kit.is_none());
            assert!(platforms.is_none());
            assert!(release);
            assert_eq!(out, Some(PathBuf::from("/tmp/cam-out")));
            assert_eq!(sdk_root, Some(PathBuf::from("/opt/nv")));
            assert!(dry_run);
        }
        _ => panic!("expected Build"),
    }

    match Cli::try_parse_from([
        "nv",
        "build",
        "examples/embed-card",
        "--target",
        "rn-pkg",
        "--platforms",
        "ios-sim,android",
        "--dry-run",
    ])
    .unwrap()
    .command
    {
        Commands::Build(crate::BuildArgs {
            app_path,
            target,
            platforms,
            dry_run,
            ..
        }) => {
            assert_eq!(app_path, Some(PathBuf::from("examples/embed-card")));
            assert_eq!(target.as_deref(), Some("rn-pkg"));
            assert_eq!(platforms.as_deref(), Some("ios-sim,android"));
            assert!(dry_run);
        }
        _ => panic!("expected Build"),
    }

    match Cli::try_parse_from([
        "nv",
        "run",
        "packages/modules/app-scene/example",
        "--target",
        "ios-sim",
        "--device",
        "iPhone 16 Pro",
        "--headless",
        "--pair-uri",
        "nv://pair?host=127.0.0.1:9000",
        "--dry-run",
    ])
    .unwrap()
    .command
    {
        Commands::Run(crate::RunArgs {
            target,
            device,
            headless,
            pair_uri,
            dry_run,
            ..
        }) => {
            assert_eq!(target.as_deref(), Some("ios-sim"));
            assert_eq!(device.as_deref(), Some("iPhone 16 Pro"));
            assert!(headless);
            assert_eq!(pair_uri.as_deref(), Some("nv://pair?host=127.0.0.1:9000"));
            assert!(dry_run);
        }
        _ => panic!("expected Run"),
    }

    match Cli::try_parse_from([
        "nv",
        "build",
        "--target",
        "macos",
        "--release",
        "--sign-mode",
        "release",
        "--sign-identity",
        "Developer ID Application: Example Corp",
        "--provisioning-profile",
        "profiles/app.provisionprofile",
        "--notarize",
        "--keystore",
        "keys/app.jks",
        "--key-alias",
        "upload",
        "--pfx",
        "certs/app.pfx",
        "--cert-thumbprint",
        "0123456789ABCDEF0123456789ABCDEF01234567",
        "--timestamp-url",
        "https://tsa.example.invalid/rfc3161",
        "--gpg-key",
        "ABCDEF0123456789",
        "--dry-run",
    ])
    .unwrap()
    .command
    {
        Commands::Build(crate::BuildArgs { signing, dry_run, .. }) => {
            assert!(dry_run);
            assert_eq!(signing.sign_mode.as_deref(), Some("release"));
            assert_eq!(signing.sign_identity.as_deref(), Some("Developer ID Application: Example Corp"));
            assert_eq!(signing.provisioning_profile, Some(PathBuf::from("profiles/app.provisionprofile")));
            assert!(signing.notarize);
            assert_eq!(signing.keystore, Some(PathBuf::from("keys/app.jks")));
            assert_eq!(signing.key_alias.as_deref(), Some("upload"));
            assert_eq!(signing.pfx, Some(PathBuf::from("certs/app.pfx")));
            assert_eq!(
                signing.cert_thumbprint.as_deref(),
                Some("0123456789ABCDEF0123456789ABCDEF01234567")
            );
            assert_eq!(signing.timestamp_url.as_deref(), Some("https://tsa.example.invalid/rfc3161"));
            assert_eq!(signing.gpg_key.as_deref(), Some("ABCDEF0123456789"));
        }
        _ => panic!("expected Build with signing args"),
    }

    match Cli::try_parse_from([
        "nv",
        "build",
        "packages/modules/camera/example",
        "--target",
        "ios",
        "--team",
        "A1B2C3D4E5",
        "--pair-only",
        "--xcode-only",
        "--open",
        "--dry-run",
    ])
    .unwrap()
    .command
    {
        Commands::Build(crate::BuildArgs {
            target,
            team,
            pair_only,
            xcode_only,
            open,
            dry_run,
            ..
        }) => {
            assert_eq!(target.as_deref(), Some("ios"));
            assert_eq!(team.as_deref(), Some("A1B2C3D4E5"));
            assert!(pair_only);
            assert!(xcode_only);
            assert!(open);
            assert!(dry_run);
        }
        _ => panic!("expected Build"),
    }

    match Cli::try_parse_from([
        "nv",
        "run",
        "-t",
        "ios",
        "--team",
        "A1B2C3D4E5",
        "--device",
        "My iPhone",
        "--pair-dev",
        "--dry-run",
    ])
    .unwrap()
    .command
    {
        Commands::Run(crate::RunArgs {
            target,
            team,
            device,
            pair_dev,
            dry_run,
            ..
        }) => {
            assert_eq!(target.as_deref(), Some("ios"));
            assert_eq!(team.as_deref(), Some("A1B2C3D4E5"));
            assert_eq!(device.as_deref(), Some("My iPhone"));
            assert!(pair_dev);
            assert!(dry_run);
        }
        _ => panic!("expected Run"),
    }

    match Cli::try_parse_from([
        "nv",
        "run",
        "packages/modules/app-scene/example",
        "--target",
        "web",
        "--http-port",
        "8095",
        "--device",
        "emulator-5554",
        "--direct",
        "--dry-run",
        "--",
        "--width",
        "1200",
    ])
    .unwrap()
    .command
    {
        Commands::Run(crate::RunArgs {
            app_path,
            target,
            http_port,
            device,
            direct,
            dry_run,
            shell_args,
            ..
        }) => {
            assert_eq!(app_path, Some(PathBuf::from("packages/modules/app-scene/example")));
            assert_eq!(target.as_deref(), Some("web"));
            assert_eq!(http_port, 8095);
            assert_eq!(device.as_deref(), Some("emulator-5554"));
            assert!(direct);
            assert!(dry_run);
            assert_eq!(shell_args, vec!["--width", "1200"]);
        }
        _ => panic!("expected Run"),
    }

    match Cli::try_parse_from([
        "nv",
        "dev",
        "-p",
        "nativeview-docs-site",
        "-t",
        "ios",
        "--device",
        "My iPhone",
        "--team",
        "A1B2C3D4E5",
    ])
    .unwrap()
    .command
    {
        Commands::Dev(crate::DevArgs {
            package,
            target,
            device,
            team,
            no_pair,
            ..
        }) => {
            assert_eq!(package.as_deref(), Some("nativeview-docs-site"));
            assert_eq!(target.as_deref(), Some("ios"));
            assert_eq!(device.as_deref(), Some("My iPhone"));
            assert_eq!(team.as_deref(), Some("A1B2C3D4E5"));
            assert!(!no_pair);
        }
        _ => panic!("expected Dev"),
    }

    match Cli::try_parse_from([
        "nv",
        "build",
        "examples/companion",
        "-t",
        "android",
        "--companion",
        "--release",
        "--dry-run",
    ])
    .unwrap()
    .command
    {
        Commands::Build(crate::BuildArgs {
            app_path,
            target,
            companion,
            release,
            dry_run,
            ..
        }) => {
            assert_eq!(app_path, Some(PathBuf::from("examples/companion")));
            assert_eq!(target.as_deref(), Some("android"));
            assert!(companion);
            assert!(release);
            assert!(dry_run);
        }
        _ => panic!("expected Build --companion"),
    }

    // Invalid invocations must be rejected cleanly.
    assert!(Cli::try_parse_from(["nv"]).is_err());
    assert!(Cli::try_parse_from(["nv", "unknown"]).is_err());
    assert!(Cli::try_parse_from(["nv", "dev", "--port", "99999"]).is_err());
    assert!(Cli::try_parse_from(["nv", "pair", "--udp-port", "99999"]).is_err());
    assert!(Cli::try_parse_from(["nv", "codegen", "import-rn"]).is_err());
    assert!(Cli::try_parse_from(["nv", "codegen", "hybrid"]).is_err());
    assert!(
        Cli::try_parse_from([
            "nv",
            "docs",
            "check",
            "--generic",
            "--site-package",
            "nativeview-docs-site",
        ])
        .is_err()
    );

    // `nv cache` subcommands
    assert!(matches!(
        Cli::try_parse_from(["nv", "cache", "status"]).unwrap().command,
        Commands::Cache {
            action: crate::cache::CacheAction::Status
        }
    ));
    // Default `nv cache setup` with no flags configures global public OCI cache.
    match Cli::try_parse_from(["nv", "cache", "setup"]).unwrap().command {
        Commands::Cache {
            action:
                crate::cache::CacheAction::Setup {
                    scope,
                    oci_repository,
                    endpoint,
                    bucket,
                    read_write,
                    public,
                    ..
                },
        } => {
            assert_eq!(scope, crate::cache::CacheScope::Global);
            assert!(oci_repository.is_none());
            assert!(endpoint.is_none());
            assert!(bucket.is_none());
            assert!(!read_write);
            assert!(!public);
        }
        _ => panic!("expected bare Cache::Setup default global"),
    }
    match Cli::try_parse_from([
        "nv",
        "cache",
        "setup",
        "--oci-repository",
        "ghcr.io/acme/cache",
    ])
    .unwrap()
    .command
    {
        Commands::Cache {
            action:
                crate::cache::CacheAction::Setup {
                    oci_repository,
                    scope,
                    ..
                },
        } => {
            assert_eq!(scope, crate::cache::CacheScope::Global);
            assert_eq!(oci_repository.as_deref(), Some("ghcr.io/acme/cache"));
        }
        _ => panic!("expected Cache::Setup --oci-repository"),
    }
    assert!(
        Cli::try_parse_from([
            "nv",
            "cache",
            "setup",
            "--oci-repository",
            "ghcr.io/acme/cache",
            "--bucket",
            "nv-cache",
        ])
        .is_err(),
        "--oci-repository must conflict with S3 flags"
    );
    match Cli::try_parse_from([
        "nv",
        "cache",
        "setup",
        "--scope",
        "project",
        "--endpoint",
        "https://cdn.example.test",
        "--bucket",
        "nv-cache",
        "--region",
        "auto",
        "--prefix",
        "nativeview/v1",
        "--read-write",
    ])
    .unwrap()
    .command
    {
        Commands::Cache {
            action:
                crate::cache::CacheAction::Setup {
                    scope,
                    oci_repository,
                    endpoint,
                    bucket,
                    region,
                    prefix,
                    read_write,
                    public,
                },
        } => {
            assert_eq!(scope, crate::cache::CacheScope::Project);
            assert!(oci_repository.is_none());
            assert_eq!(endpoint.as_deref(), Some("https://cdn.example.test"));
            assert_eq!(bucket.as_deref(), Some("nv-cache"));
            assert_eq!(region.as_deref(), Some("auto"));
            assert_eq!(prefix.as_deref(), Some("nativeview/v1"));
            assert!(read_write);
            assert!(!public);
        }
        _ => panic!("expected Cache::Setup"),
    }
    match Cli::try_parse_from([
        "nv",
        "cache",
        "setup",
        "--public",
        "--endpoint",
        "https://edge.example.test",
        "--bucket",
        "nv-cache",
    ])
    .unwrap()
    .command
    {
        Commands::Cache {
            action:
                crate::cache::CacheAction::Setup {
                    public,
                    read_write,
                    ..
                },
        } => {
            assert!(public);
            assert!(!read_write);
        }
        _ => panic!("expected Cache::Setup --public"),
    }
    assert!(
        Cli::try_parse_from([
            "nv",
            "cache",
            "setup",
            "--public",
            "--read-write",
            "--endpoint",
            "https://edge.example.test",
            "--bucket",
            "nv-cache",
        ])
        .is_err(),
        "--public must conflict with --read-write"
    );
    assert!(matches!(
        Cli::try_parse_from(["nv", "cache", "pull"]).unwrap().command,
        Commands::Cache {
            action: crate::cache::CacheAction::Pull {
                all: false,
                public: false
            }
        }
    ));
    assert!(matches!(
        Cli::try_parse_from(["nv", "cache", "pull", "--all", "--public"])
            .unwrap()
            .command,
        Commands::Cache {
            action: crate::cache::CacheAction::Pull {
                all: true,
                public: true
            }
        }
    ));
    assert!(matches!(
        Cli::try_parse_from([
            "nv",
            "new",
            "app",
            "demo-app",
            "--cache-endpoint",
            "https://cdn.example.test",
            "--cache-bucket",
            "nv-cache",
        ])
        .unwrap()
        .command,
        Commands::New {
            action: crate::new::NewAction::App {
                cache_endpoint: Some(_),
                cache_bucket: Some(_),
                no_cache: false,
                ..
            }
        }
    ));
    assert!(matches!(
        Cli::try_parse_from(["nv", "new", "app", "demo-app", "--no-cache"])
            .unwrap()
            .command,
        Commands::New {
            action: crate::new::NewAction::App { no_cache: true, .. }
        }
    ));
    assert!(matches!(
        Cli::try_parse_from(["nv", "init", "--no-cache"]).unwrap().command,
        Commands::Init(crate::InitArgs { no_cache: true, .. })
    ));

    // `nv add` subcommand
    match Cli::try_parse_from(["nv", "add", "--list"]).unwrap().command {
        Commands::Add(args) => {
            assert!(args.list);
            assert!(args.components.is_empty());
            assert_eq!(args.dir, None);
            assert!(!args.force);
            assert!(!args.dry_run);
        }
        _ => panic!("expected Add --list"),
    }
    match Cli::try_parse_from([
        "nv",
        "add",
        "button",
        "card",
        "--dir",
        "crates/app/src/ui",
        "--force",
        "--dry-run",
    ])
    .unwrap()
    .command
    {
        Commands::Add(args) => {
            assert!(!args.list);
            assert_eq!(args.components, vec!["button", "card"]);
            assert_eq!(args.dir, Some(PathBuf::from("crates/app/src/ui")));
            assert!(args.force);
            assert!(args.dry_run);
        }
        _ => panic!("expected Add with components and flags"),
    }

    // `nv debug export` subcommand
    match Cli::try_parse_from(["nv", "debug", "export", "--out", "diag.json"])
        .unwrap()
        .command
    {
        Commands::Debug(crate::DebugArgs {
            action: crate::debug::DebugAction::Export { out },
            ..
        }) => assert_eq!(out, Some(PathBuf::from("diag.json"))),
        _ => panic!("expected Debug Export"),
    }

    // `nv theme import` subcommand
    match Cli::try_parse_from([
        "nv",
        "theme",
        "import",
        "assets/globals.css",
        "--out",
        "src/theme.rs",
        "--name",
        "brand",
        "--check-contrast",
        "--strict",
    ])
    .unwrap()
    .command
    {
        Commands::Theme {
            action: crate::theme::ThemeAction::Import(args),
        } => {
            assert_eq!(args.css_path, PathBuf::from("assets/globals.css"));
            assert_eq!(args.out, Some(PathBuf::from("src/theme.rs")));
            assert_eq!(args.name.as_deref(), Some("brand"));
            assert!(args.check_contrast);
            assert!(args.strict);
        }
        _ => panic!("expected Theme::Import"),
    }
    assert!(Cli::try_parse_from(["nv", "theme", "import"]).is_err());
}
