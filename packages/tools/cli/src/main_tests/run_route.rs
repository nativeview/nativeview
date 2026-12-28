//! CLI subcommand tests for `nv run --route`, `nv add`, `nv debug export`, `nv theme import`,
//! and cross-platform Android/apksim route forwarding (split from `subcommands.rs` to stay
//! under the 650-line ceiling).

use std::path::{Path, PathBuf};

use clap::Parser;

use crate::{Cli, Commands};

#[test]
fn cli_parses_add_debug_theme_and_run_route_subcommands() {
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

    match Cli::try_parse_from([
        "nv",
        "run",
        "-p",
        "nativeview-docs-site",
        "--route",
        "nv://open?route=%2Fdocs%2Fmodules%2Fcamera%23install",
    ])
    .unwrap()
    .command
    {
        Commands::Run(args) => {
            assert_eq!(args.package.as_deref(), Some("nativeview-docs-site"));
            assert_eq!(
                args.route.as_deref(),
                Some("nv://open?route=%2Fdocs%2Fmodules%2Fcamera%23install")
            );
        }
        _ => panic!("expected Run with --route"),
    }
}

#[test]
fn normalize_run_route_and_android_route_intent_extras() {
    use crate::build::android::apksim::apksim_launch_args_with_route;
    use crate::build::android::run::android_am_start_args;
    use crate::build::plan_format::normalize_run_route;

    assert_eq!(normalize_run_route("docs/modules/camera").unwrap(), "/docs/modules/camera");
    assert_eq!(
        normalize_run_route("nv://open?route=%2Fdocs%2Fmodules%2Fcamera%23install").unwrap(),
        "/docs/modules/camera#install"
    );
    assert_eq!(
        normalize_run_route("nv://open?route=/docs/guides/routing&anchor=params").unwrap(),
        "/docs/guides/routing#params"
    );
    assert!(normalize_run_route("javascript:alert(1)").is_err());
    assert!(normalize_run_route("nv://open?route=javascript:alert(1)").is_err());
    assert!(normalize_run_route("日本語://open?route=/a").is_err());
    assert!(normalize_run_route("/docs/../secret").is_err());

    let apksim = apksim_launch_args_with_route(
        Path::new("app.apk"),
        None,
        true,
        None,
        Some("/docs/modules/camera"),
        &[],
    );
    let sep = apksim.iter().rposition(|a| a == "--").expect("intent separator");
    assert_eq!(&apksim[sep + 1..], &["--es", "route", "/docs/modules/camera"]);

    let am = android_am_start_args("emu-5554", "org.nv/.Main", None, Some("/docs/modules/camera"));
    assert!(am.windows(3).any(|w| w == ["--es", "route", "'/docs/modules/camera'"]));
}
