//! CLI parser tests for `nv package` and `nv release *`.

use std::path::PathBuf;

use clap::Parser;

use crate::args_release::{
    ReleaseDeltaArgs, ReleaseKeygenArgs, ReleaseManifestArgs, ReleaseOtaArgs, ReleaseSignArgs,
};
use crate::{Cli, Commands, PackageArgs, ReleaseAction};

#[test]
fn cli_parses_package_defaults_and_flags() {
    match Cli::try_parse_from(["nv", "package"]).unwrap().command {
        Commands::Package(args) => {
            assert!(args.effective_release(), "`nv package` defaults to release");
            assert!(!args.debug);
            assert!(args.formats.is_empty());
            assert!(args.abis.is_empty());
            assert!(!args.universal);
            assert!(!args.companion);
            assert!(!args.app_clip);
            assert!(!args.dry_run);
        }
        _ => panic!("expected Package"),
    }

    match Cli::try_parse_from([
        "nv", "package", "examples/my-app", "-p", "my-app", "-t", "macos",
        "--shell", "skia", "--format", "app,dmg", "--format", "pkg,tar.zst",
        "--universal", "--abis", "arm64-v8a,x86_64", "--app-clip", "--companion",
        "--build-number", "42", "--sequence", "99", "--debug", "--from-build", "target/staged",
        "--out", "dist/macos", "--sdk-root", "/opt/nv-sdk", "--team", "ABCDE12345",
        "--dry-run",
    ])
    .unwrap()
    .command
    {
        Commands::Package(PackageArgs {
            app_path, package, target, shell, formats, universal, abis, app_clip,
            companion, build_number, sequence, debug, from_build, out, sdk_root, team, dry_run, ..
        }) => {
            assert_eq!(app_path, Some(PathBuf::from("examples/my-app")));
            assert_eq!(package.as_deref(), Some("my-app"));
            assert_eq!(target.as_deref(), Some("macos"));
            assert_eq!(shell.as_deref(), Some("skia"));
            assert_eq!(formats, vec!["app", "dmg", "pkg", "tar.zst"]);
            assert!(universal);
            assert_eq!(abis, vec!["arm64-v8a", "x86_64"]);
            assert!(app_clip);
            assert!(companion);
            assert_eq!(build_number.as_deref(), Some("42"));
            assert_eq!(sequence, Some(99));
            assert!(debug);
            assert_eq!(from_build, Some(PathBuf::from("target/staged")));
            assert_eq!(out, Some(PathBuf::from("dist/macos")));
            assert_eq!(sdk_root, Some(PathBuf::from("/opt/nv-sdk")));
            assert_eq!(team.as_deref(), Some("ABCDE12345"));
            assert!(dry_run);
        }
        _ => panic!("expected Package"),
    }

    match Cli::try_parse_from(["nv", "package", "--target", "linux", "--release", "--out", "dist/linux"])
        .unwrap()
        .command
    {
        Commands::Package(args) => {
            assert!(args.effective_release());
            assert_eq!(args.target.as_deref(), Some("linux"));
            assert_eq!(args.out, Some(PathBuf::from("dist/linux")));
        }
        _ => panic!("expected Package"),
    }

    assert!(Cli::try_parse_from(["nv", "package", "--release", "--debug"]).is_err());
}

#[test]
fn cli_parses_release_subcommands() {
    match Cli::try_parse_from([
        "nv", "release", "keygen", "--out-private", "keys/rel.pem", "--out-public", "keys/rel.pub",
        "--write-manifest", "--key-id", "prod-2026", "--force",
    ])
    .unwrap()
    .command
    {
        Commands::Release {
            action: ReleaseAction::Keygen(ReleaseKeygenArgs {
                out_private, out_public, write_manifest, key_id, force, ..
            }),
        } => {
            assert_eq!(out_private, PathBuf::from("keys/rel.pem"));
            assert_eq!(out_public, Some(PathBuf::from("keys/rel.pub")));
            assert_eq!(write_manifest, Some(PathBuf::from("nativeview.toml")));
            assert_eq!(key_id.as_deref(), Some("prod-2026"));
            assert!(force);
        }
        _ => panic!("expected Release::Keygen"),
    }

    match Cli::try_parse_from([
        "nv", "release", "sign", "dist/a.tar.zst", "dist/b.deb",
        "--checksums", "dist/SHA256SUMS.txt", "--private-key", "keys/rel.pem",
        "--verify", "keys/rel.pub", "--force",
    ])
    .unwrap()
    .command
    {
        Commands::Release {
            action: ReleaseAction::Sign(ReleaseSignArgs {
                files, checksums, private_key, verify, force, ..
            }),
        } => {
            assert_eq!(files, vec![PathBuf::from("dist/a.tar.zst"), PathBuf::from("dist/b.deb")]);
            assert_eq!(checksums, Some(PathBuf::from("dist/SHA256SUMS.txt")));
            assert_eq!(private_key.as_deref(), Some("keys/rel.pem"));
            assert_eq!(verify.as_deref(), Some("keys/rel.pub"));
            assert!(force);
        }
        _ => panic!("expected Release::Sign"),
    }

    match Cli::try_parse_from(["nv", "release", "sign", "--dir", "dist"]).unwrap().command {
        Commands::Release { action: ReleaseAction::Sign(ReleaseSignArgs { dir, .. }) } => {
            assert_eq!(dir, Some(PathBuf::from("dist")));
        }
        _ => panic!("expected Release::Sign"),
    }

    match Cli::try_parse_from([
        "nv", "release", "delta", "--from", "v1.tar.zst", "--to", "v2.tar.zst",
        "--out", "v1-v2.nvdelta", "--from-dir", "dist-v1", "--to-dir", "dist-v2",
        "--out-dir", "deltas", "--level", "12", "--sign", "--private-key", "keys/rel.pem", "--verify",
    ])
    .unwrap()
    .command
    {
        Commands::Release {
            action: ReleaseAction::Delta(ReleaseDeltaArgs {
                from, to, out, from_dir, to_dir, out_dir, level, sign, private_key, verify, ..
            }),
        } => {
            assert_eq!(from, Some(PathBuf::from("v1.tar.zst")));
            assert_eq!(to, Some(PathBuf::from("v2.tar.zst")));
            assert_eq!(out, Some(PathBuf::from("v1-v2.nvdelta")));
            assert_eq!(from_dir, Some(PathBuf::from("dist-v1")));
            assert_eq!(to_dir, Some(PathBuf::from("dist-v2")));
            assert_eq!(out_dir, Some(PathBuf::from("deltas")));
            assert_eq!(level, 12);
            assert!(sign);
            assert_eq!(private_key.as_deref(), Some("keys/rel.pem"));
            assert!(verify);
        }
        _ => panic!("expected Release::Delta"),
    }

    match Cli::try_parse_from([
        "nv", "release", "manifest", "--artifacts", "dist/macos/package-artifacts.json",
        "--artifacts", "dist/linux", "--version", "2.0.0", "--sequence", "4",
        "--build-number", "402", "--channel", "beta", "--base-url", "https://releases.example.com/v2.0.0",
        "--notes", "Release notes", "--rollout-percent", "25", "--mandatory",
        "--expires-hours", "72", "--key-id", "prod-2026", "--private-key", "keys/rel.pem",
        "--delta-dir", "deltas", "--sparkle", "--appinstaller", "--appinstaller-arch", "arm64",
        "--sw-manifest", "dist/web/pwa", "--out-dir", "release-out", "--dry-run",
    ])
    .unwrap()
    .command
    {
        Commands::Release {
            action: ReleaseAction::Manifest(ReleaseManifestArgs {
                artifacts, version, app_id, sequence, build_number, channel, base_url, notes, rollout_percent,
                mandatory, expires_hours, key_id, private_key, delta_dir, sparkle,
                appinstaller, appinstaller_arch, sw_manifest, out_dir, dry_run,
            }),
        } => {
            assert_eq!(
                artifacts,
                vec![PathBuf::from("dist/macos/package-artifacts.json"), PathBuf::from("dist/linux")]
            );
            assert_eq!(version.as_deref(), Some("2.0.0"));
            assert_eq!(app_id, None);
            assert_eq!(sequence, 4);
            assert_eq!(build_number.as_deref(), Some("402"));
            assert_eq!(channel.as_deref(), Some("beta"));
            assert_eq!(base_url.as_deref(), Some("https://releases.example.com/v2.0.0"));
            assert_eq!(notes.as_deref(), Some("Release notes"));
            assert_eq!(rollout_percent, 25);
            assert!(mandatory);
            assert_eq!(expires_hours, 72);
            assert_eq!(key_id.as_deref(), Some("prod-2026"));
            assert_eq!(private_key.as_deref(), Some("keys/rel.pem"));
            assert_eq!(delta_dir, Some(PathBuf::from("deltas")));
            assert_eq!(sparkle, Some(PathBuf::from("auto")));
            assert_eq!(appinstaller, Some(PathBuf::from("auto")));
            assert_eq!(appinstaller_arch.as_deref(), Some("arm64"));
            assert_eq!(sw_manifest, Some(PathBuf::from("dist/web/pwa")));
            assert_eq!(out_dir, PathBuf::from("release-out"));
            assert!(dry_run);
        }
        _ => panic!("expected Release::Manifest"),
    }

    match Cli::try_parse_from([
        "nv", "release", "ota", "--wasm-meta", "dist/wasm-guest-meta.json",
        "--wasm", "dist/app.wasm", "--assets-manifest", "dist/assets.nvmanifest",
        "--assets-dir", "dist/assets", "--external-assets", "--app-id", "com.acme.studio",
        "--version", "2.0.1", "--sequence", "5",
        "--channel", "stable", "--base-url", "https://cdn.example.com/ota/2.0.1",
        "--min-native-version", "2.0.0", "--max-native-version", "2.9.9",
        "--key-id", "prod-2026", "--private-key", "keys/rel.pem",
        "--out", "dist/ota-manifest.json", "--dry-run",
    ])
    .unwrap()
    .command
    {
        Commands::Release {
            action: ReleaseAction::Ota(ReleaseOtaArgs {
                wasm_meta, wasm, assets_manifest, assets_dir, external_assets, app_id,
                version, sequence, channel,
                base_url, min_native_version, max_native_version, key_id, private_key,
                out, dry_run, ..
            }),
        } => {
            assert_eq!(wasm_meta, PathBuf::from("dist/wasm-guest-meta.json"));
            assert_eq!(wasm, Some(PathBuf::from("dist/app.wasm")));
            assert_eq!(assets_manifest, Some(PathBuf::from("dist/assets.nvmanifest")));
            assert_eq!(assets_dir, Some(PathBuf::from("dist/assets")));
            assert!(external_assets);
            assert_eq!(app_id.as_deref(), Some("com.acme.studio"));
            assert_eq!(version, "2.0.1");
            assert_eq!(sequence, 5);
            assert_eq!(channel.as_deref(), Some("stable"));
            assert_eq!(base_url, "https://cdn.example.com/ota/2.0.1");
            assert_eq!(min_native_version, "2.0.0");
            assert_eq!(max_native_version.as_deref(), Some("2.9.9"));
            assert_eq!(key_id.as_deref(), Some("prod-2026"));
            assert_eq!(private_key.as_deref(), Some("keys/rel.pem"));
            assert_eq!(out, PathBuf::from("dist/ota-manifest.json"));
            assert!(dry_run);
        }
        _ => panic!("expected Release::Ota"),
    }
}
