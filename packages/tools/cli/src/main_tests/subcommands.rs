use std::path::PathBuf;

use clap::Parser;

use crate::codegen::CodegenAction;
use crate::docs::DocsAction;
use crate::{Cli, Commands};

#[test]
fn cli_parses_codegen_docs_prerender_build_run_progress_and_errors() {
    match Cli::try_parse_from(["nve", "codegen", "abi", "--check", "--out", "/tmp/abi"])
        .unwrap()
        .command
    {
        Commands::Codegen {
            action: CodegenAction::Abi { check, out },
        } => {
            assert!(check);
            assert_eq!(out, PathBuf::from("/tmp/abi"));
        }
        _ => panic!("expected Codegen Abi --check"),
    }

    match Cli::try_parse_from(["nve", "codegen", "hybrid", "specs/crypto.rs"])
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
        "nve",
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
        Cli::try_parse_from(["nve", "docs", "check"]).unwrap().command,
        Commands::Docs {
            action: DocsAction::Check { .. }
        }
    ));
    assert!(matches!(
        Cli::try_parse_from(["nve", "docs", "check", "--generic"])
            .unwrap()
            .command,
        Commands::Docs {
            action: DocsAction::Check { generic: true, .. }
        }
    ));
    assert!(matches!(
        Cli::try_parse_from(["nve", "docs", "dev", "--port", "4173"])
            .unwrap()
            .command,
        Commands::Docs {
            action: DocsAction::Dev { port: 4173, .. }
        }
    ));

    // Prerender via --dylib
    match Cli::try_parse_from([
        "nve",
        "prerender",
        "--dylib",
        "/tmp/libmy_app.dylib",
        "--out",
        "/tmp/frame0.nve2",
        "--width",
        "1280",
        "--height",
        "800",
        "--app-build-id",
        "7",
        "--env-hash",
        "9",
    ])
    .unwrap()
    .command
    {
        Commands::Prerender {
            dylib,
            package,
            manifest_path,
            release,
            out,
            width,
            height,
            scale,
            app_build_id,
            env_hash,
        } => {
            assert_eq!(dylib, Some(PathBuf::from("/tmp/libmy_app.dylib")));
            assert!(package.is_none());
            assert!(manifest_path.is_none());
            assert!(!release);
            assert_eq!(out, PathBuf::from("/tmp/frame0.nve2"));
            assert_eq!(width, 1280.0);
            assert_eq!(height, 800.0);
            assert_eq!(scale, 1.0);
            assert_eq!(app_build_id, 7);
            assert_eq!(env_hash, 9);
        }
        _ => panic!("expected Prerender --dylib"),
    }

    // Prerender via --manifest-path + --package + --release
    match Cli::try_parse_from([
        "nve",
        "prerender",
        "--manifest-path",
        "/ext/Cargo.toml",
        "--package",
        "ext-app",
        "--release",
        "--out",
        "/tmp/ext.nve2",
    ])
    .unwrap()
    .command
    {
        Commands::Prerender {
            dylib,
            package,
            manifest_path,
            release,
            out,
            ..
        } => {
            assert!(dylib.is_none());
            assert_eq!(package.as_deref(), Some("ext-app"));
            assert_eq!(manifest_path, Some(PathBuf::from("/ext/Cargo.toml")));
            assert!(release);
            assert_eq!(out, PathBuf::from("/tmp/ext.nve2"));
        }
        _ => panic!("expected Prerender --manifest-path"),
    }

    // `nve build` and `nve run`
    match Cli::try_parse_from([
        "nve",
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
        "/opt/nve",
        "--dry-run",
    ])
    .unwrap()
    .command
    {
        Commands::Build {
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
        } => {
            assert_eq!(app_path, Some(PathBuf::from("packages/modules/camera/example")));
            assert!(package.is_none());
            assert_eq!(target.as_deref(), Some("macos"));
            assert_eq!(shell.as_deref(), Some("skia"));
            assert!(kit.is_none());
            assert!(platforms.is_none());
            assert!(release);
            assert_eq!(out, Some(PathBuf::from("/tmp/cam-out")));
            assert_eq!(sdk_root, Some(PathBuf::from("/opt/nve")));
            assert!(dry_run);
        }
        _ => panic!("expected Build"),
    }

    match Cli::try_parse_from([
        "nve",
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
        Commands::Build {
            app_path,
            target,
            platforms,
            dry_run,
            ..
        } => {
            assert_eq!(app_path, Some(PathBuf::from("examples/embed-card")));
            assert_eq!(target.as_deref(), Some("rn-pkg"));
            assert_eq!(platforms.as_deref(), Some("ios-sim,android"));
            assert!(dry_run);
        }
        _ => panic!("expected Build"),
    }

    match Cli::try_parse_from([
        "nve",
        "run",
        "packages/modules/app-scene/example",
        "--target",
        "ios-sim",
        "--device",
        "iPhone 16 Pro",
        "--headless",
        "--pair-uri",
        "nve://pair?host=127.0.0.1:9000",
        "--dry-run",
    ])
    .unwrap()
    .command
    {
        Commands::Run {
            target,
            device,
            headless,
            pair_uri,
            dry_run,
            ..
        } => {
            assert_eq!(target.as_deref(), Some("ios-sim"));
            assert_eq!(device.as_deref(), Some("iPhone 16 Pro"));
            assert!(headless);
            assert_eq!(pair_uri.as_deref(), Some("nve://pair?host=127.0.0.1:9000"));
            assert!(dry_run);
        }
        _ => panic!("expected Run"),
    }

    match Cli::try_parse_from([
        "nve",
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
        Commands::Run {
            app_path,
            target,
            http_port,
            device,
            direct,
            dry_run,
            shell_args,
            ..
        } => {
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

    // `nve progress` subcommands
    assert!(matches!(
        Cli::try_parse_from(["nve", "progress", "status"]).unwrap().command,
        Commands::Progress {
            action: crate::progress::ProgressAction::Status { .. }
        }
    ));
    assert!(matches!(
        Cli::try_parse_from(["nve", "progress", "check"]).unwrap().command,
        Commands::Progress {
            action: crate::progress::ProgressAction::Check { .. }
        }
    ));
    assert!(matches!(
        Cli::try_parse_from([
            "nve",
            "progress",
            "set",
            "modules/camera",
            "--level",
            "L3",
            "--add-gap",
            "Physical QA",
        ])
        .unwrap()
        .command,
        Commands::Progress {
            action: crate::progress::ProgressAction::Set { .. }
        }
    ));
    assert!(matches!(
        Cli::try_parse_from([
            "nve",
            "progress",
            "set",
            "--ui",
            "unicode-shaping-emoji",
            "--status",
            "done",
        ])
        .unwrap()
        .command,
        Commands::Progress {
            action: crate::progress::ProgressAction::Set { .. }
        }
    ));
    assert!(matches!(
        Cli::try_parse_from(["nve", "progress", "snapshot", "--label", "Slice 2"])
            .unwrap()
            .command,
        Commands::Progress {
            action: crate::progress::ProgressAction::Snapshot { .. }
        }
    ));

    // Invalid invocations must be rejected cleanly.
    assert!(Cli::try_parse_from(["nve"]).is_err());
    assert!(Cli::try_parse_from(["nve", "unknown"]).is_err());
    assert!(Cli::try_parse_from(["nve", "bench", "--rows", "not_a_num"]).is_err());
    assert!(Cli::try_parse_from(["nve", "dev", "--port", "99999"]).is_err());
    assert!(Cli::try_parse_from(["nve", "pair", "--udp-port", "99999"]).is_err());
    assert!(Cli::try_parse_from(["nve", "codegen", "import-rn"]).is_err());
    assert!(Cli::try_parse_from(["nve", "codegen", "hybrid"]).is_err());
    // Prerender requires at least one of --dylib / --package / --manifest-path and forbids conflicts.
    assert!(Cli::try_parse_from(["nve", "prerender", "--out", "/tmp/a.nve2"]).is_err());
    assert!(
        Cli::try_parse_from([
            "nve",
            "docs",
            "check",
            "--generic",
            "--site-package",
            "nve-docs-site",
        ])
        .is_err()
    );
    assert!(
        Cli::try_parse_from([
            "nve",
            "prerender",
            "--dylib",
            "/tmp/a.dylib",
            "--package",
            "foo",
            "--out",
            "/tmp/a.nve2",
        ])
        .is_err()
    );
}
