//! CLI parser tests for `nv deploy *`.

use std::path::PathBuf;

use clap::Parser;

use crate::args_release::{
    DeployAllArgs, DeployAppleArgs, DeployGithubArgs, DeployGooglePlayArgs, DeployInitArgs,
    DeployMicrosoftStoreArgs, DeployS3Args,
};
use crate::{Cli, Commands, DeployAction};

#[test]
fn cli_parses_deploy_subcommands() {
    match Cli::try_parse_from([
        "nv", "deploy", "github", "--tag", "v2.0.0", "--artifacts", "dist",
        "--repo", "acme/studio", "--draft", "--prerelease", "--notes", "Notes",
        "--no-clobber", "--dry-run",
    ])
    .unwrap()
    .command
    {
        Commands::Deploy {
            action: DeployAction::Github(DeployGithubArgs {
                tag, artifacts, repo, draft, prerelease, notes, no_clobber, dry_run, ..
            }),
        } => {
            assert_eq!(tag.as_deref(), Some("v2.0.0"));
            assert_eq!(artifacts, PathBuf::from("dist"));
            assert_eq!(repo.as_deref(), Some("acme/studio"));
            assert!(draft);
            assert!(prerelease);
            assert_eq!(notes.as_deref(), Some("Notes"));
            assert!(no_clobber);
            assert!(dry_run);
        }
        _ => panic!("expected Deploy::Github"),
    }

    match Cli::try_parse_from([
        "nv", "deploy", "s3", "--artifacts", "dist", "--version", "2.0.0",
        "--endpoint", "https://r2.example.invalid", "--bucket", "releases",
        "--region", "auto", "--prefix", "acme", "--path-style", "--dry-run",
    ])
    .unwrap()
    .command
    {
        Commands::Deploy {
            action: DeployAction::S3(DeployS3Args {
                artifacts, version, endpoint, bucket, region, prefix, path_style, dry_run,
            }),
        } => {
            assert_eq!(artifacts, PathBuf::from("dist"));
            assert_eq!(version.as_deref(), Some("2.0.0"));
            assert_eq!(endpoint.as_deref(), Some("https://r2.example.invalid"));
            assert_eq!(bucket.as_deref(), Some("releases"));
            assert_eq!(region.as_deref(), Some("auto"));
            assert_eq!(prefix.as_deref(), Some("acme"));
            assert!(path_style);
            assert!(dry_run);
        }
        _ => panic!("expected Deploy::S3"),
    }

    match Cli::try_parse_from([
        "nv", "deploy", "apple", "--artifact", "dist/Acme.ipa", "--artifacts", "dist",
        "--platform", "ios", "--version", "2.0.0", "--build-number", "42", "--submit",
        "--asc-key-path", "/tmp/key.p8", "--asc-key-id", "KEY123",
        "--asc-issuer-id", "00000000-0000-0000-0000-000000000000", "--dry-run",
    ])
    .unwrap()
    .command
    {
        Commands::Deploy {
            action: DeployAction::Apple(DeployAppleArgs {
                artifact, artifacts, platform, version, build_number, submit,
                asc_key_path, asc_key_id, asc_issuer_id, dry_run,
            }),
        } => {
            assert_eq!(artifact, Some(PathBuf::from("dist/Acme.ipa")));
            assert_eq!(artifacts, Some(PathBuf::from("dist")));
            assert_eq!(platform.as_deref(), Some("ios"));
            assert_eq!(version.as_deref(), Some("2.0.0"));
            assert_eq!(build_number.as_deref(), Some("42"));
            assert!(submit);
            assert_eq!(asc_key_path, Some(PathBuf::from("/tmp/key.p8")));
            assert_eq!(asc_key_id.as_deref(), Some("KEY123"));
            assert_eq!(asc_issuer_id.as_deref(), Some("00000000-0000-0000-0000-000000000000"));
            assert!(dry_run);
        }
        _ => panic!("expected Deploy::Apple"),
    }

    match Cli::try_parse_from([
        "nv", "deploy", "google-play", "--artifact", "dist/Acme.aab",
        "--package-name", "com.acme.studio", "--track", "production",
        "--status", "inProgress", "--version-code", "101", "--version-code", "102",
        "--rollout", "0.25", "--notes", "Bug fixes", "--dry-run",
    ])
    .unwrap()
    .command
    {
        Commands::Deploy {
            action: DeployAction::GooglePlay(DeployGooglePlayArgs {
                artifact, package_name, track, status, version_codes, rollout, notes, dry_run, ..
            }),
        } => {
            assert_eq!(artifact, Some(PathBuf::from("dist/Acme.aab")));
            assert_eq!(package_name.as_deref(), Some("com.acme.studio"));
            assert_eq!(track.as_deref(), Some("production"));
            assert_eq!(status.as_deref(), Some("inProgress"));
            assert_eq!(version_codes, vec![101, 102]);
            assert_eq!(rollout, Some(0.25));
            assert_eq!(notes.as_deref(), Some("Bug fixes"));
            assert!(dry_run);
        }
        _ => panic!("expected Deploy::GooglePlay"),
    }

    match Cli::try_parse_from([
        "nv", "deploy", "microsoft-store", "--artifact", "dist/Acme.msix",
        "--app-id", "9NBLGGH42THS", "--flight-id", "flight-1", "--no-commit",
        "--replace-pending", "--dry-run",
    ])
    .unwrap()
    .command
    {
        Commands::Deploy {
            action: DeployAction::MicrosoftStore(DeployMicrosoftStoreArgs {
                artifact, app_id, flight_id, no_commit, replace_pending, dry_run, ..
            }),
        } => {
            assert_eq!(artifact, Some(PathBuf::from("dist/Acme.msix")));
            assert_eq!(app_id.as_deref(), Some("9NBLGGH42THS"));
            assert_eq!(flight_id.as_deref(), Some("flight-1"));
            assert!(no_commit);
            assert!(replace_pending);
            assert!(dry_run);
        }
        _ => panic!("expected Deploy::MicrosoftStore"),
    }

    match Cli::try_parse_from([
        "nv", "deploy", "all", "--artifacts", "dist", "--version", "2.0.0",
        "--tag", "v2.0.0", "--channels", "github,s3", "--dry-run",
    ])
    .unwrap()
    .command
    {
        Commands::Deploy {
            action: DeployAction::All(DeployAllArgs { artifacts, version, tag, channels, dry_run }),
        } => {
            assert_eq!(artifacts, PathBuf::from("dist"));
            assert_eq!(version.as_deref(), Some("2.0.0"));
            assert_eq!(tag.as_deref(), Some("v2.0.0"));
            assert_eq!(channels, vec!["github", "s3"]);
            assert!(dry_run);
        }
        _ => panic!("expected Deploy::All"),
    }

    match Cli::try_parse_from([
        "nv", "deploy", "init", "--out", ".github/workflows/release.yml",
        "--platforms", "macos,linux,web", "--channels", "github,s3", "--force",
    ])
    .unwrap()
    .command
    {
        Commands::Deploy {
            action: DeployAction::Init(DeployInitArgs { out, platforms, channels, force }),
        } => {
            assert_eq!(out, Some(PathBuf::from(".github/workflows/release.yml")));
            assert_eq!(platforms, vec!["macos", "linux", "web"]);
            assert_eq!(channels, vec!["github", "s3"]);
            assert!(force);
        }
        _ => panic!("expected Deploy::Init"),
    }
}
