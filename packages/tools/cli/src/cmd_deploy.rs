//! Dispatcher for `nv deploy <github|s3|apple|google-play|microsoft-store|all|init>`.

use std::collections::BTreeMap;
use std::env;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{DeployChannel, NvManifest};
use nativeview_cli::net::{CurlHttpTransport, EnvLookup, HttpTransport, OsEnv};

use crate::args_release::{
    DeployAction, DeployAllArgs, DeployAppleArgs, DeployGithubArgs, DeployGooglePlayArgs,
    DeployInitArgs, DeployMicrosoftStoreArgs, DeployS3Args,
};
use crate::build::package::{PackageManifest, PACKAGE_ARTIFACTS_FILENAME};
use crate::deploy::apple::AppleDeployProvider;
use crate::deploy::github::GithubDeployProvider;
use crate::deploy::google_play::track::parse_play_rollout_bps;
use crate::deploy::google_play::GooglePlayDeployProvider;
use crate::deploy::init::{write_release_workflow, DeployInitOptions};
use crate::deploy::microsoft_store::MicrosoftStoreDeployProvider;
use crate::deploy::s3::S3DeployProvider;
use crate::deploy::{
    collect_deploy_artifacts, run_deploy_all_default, DeployArtifact, DeployOptions, DeployOutcome,
    DeployProvider, PlayReleaseStatus,
};
use crate::release::{ReleasePublicationPlan, RELEASE_PLAN_FILENAME};

struct OverlayEnv<'a> {
    overrides: BTreeMap<String, String>,
    base: &'a dyn EnvLookup,
}

impl<'a> OverlayEnv<'a> {
    fn new(base: &'a dyn EnvLookup) -> Self {
        Self { overrides: BTreeMap::new(), base }
    }

    fn set(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.overrides.insert(key.into(), value.into());
    }
}

impl EnvLookup for OverlayEnv<'_> {
    fn get_var(&self, name: &str) -> Option<String> {
        self.overrides
            .get(name)
            .cloned()
            .or_else(|| self.base.get_var(name))
    }
}

pub(crate) fn cmd_deploy(action: DeployAction) {
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut transport = CurlHttpTransport::default();
    match run_deploy_command(action, &cwd, &OsEnv, &mut transport) {
        Ok(report) => print!("{report}"),
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
    }
}

fn read_cargo_package_version(cwd: &Path) -> Result<Option<String>, String> {
    let cargo_toml = cwd.join("Cargo.toml");
    if !cargo_toml.is_file() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(&cargo_toml)
        .map_err(|e| format!("failed to read '{}': {e}", cargo_toml.display()))?;
    let doc: toml::Table = toml::from_str(&raw)
        .map_err(|e| format!("failed to parse '{}': {e}", cargo_toml.display()))?;
    if let Some(ver) = doc
        .get("package")
        .and_then(toml::Value::as_table)
        .and_then(|p| p.get("version"))
        .and_then(toml::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Ok(Some(ver.to_owned()));
    }
    if let Some(ver) = doc
        .get("workspace")
        .and_then(toml::Value::as_table)
        .and_then(|w| w.get("package"))
        .and_then(toml::Value::as_table)
        .and_then(|p| p.get("version"))
        .and_then(toml::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Ok(Some(ver.to_owned()));
    }
    Ok(None)
}

fn load_base_deploy_options(
    cwd: &Path,
    artifacts_dir: Option<&Path>,
    single_artifact: Option<&Path>,
    version_override: Option<&str>,
    tag_hint: Option<&str>,
) -> Result<DeployOptions, String> {
    let manifest = NvManifest::load_for_dir(cwd)
        .map_err(|e| format!("failed to parse nativeview.toml: {e}"))?;
    let pkg_manifest = artifacts_dir
        .map(|d| d.join(PACKAGE_ARTIFACTS_FILENAME))
        .filter(|p| p.is_file())
        .map(|p| PackageManifest::read_file(&p))
        .transpose()?;
    let release_plan = artifacts_dir
        .map(|d| d.join(RELEASE_PLAN_FILENAME))
        .filter(|p| p.is_file())
        .map(|p| ReleasePublicationPlan::read_file(&p))
        .transpose()?;

    if let (Some(pkg), Some(plan)) = (pkg_manifest.as_ref(), release_plan.as_ref()) {
        if pkg.version != plan.version {
            return Err(format!(
                "conflicting versions between {PACKAGE_ARTIFACTS_FILENAME} ('{}') and {RELEASE_PLAN_FILENAME} ('{}')",
                pkg.version, plan.version
            ));
        }
        if !pkg.channel.eq_ignore_ascii_case(&plan.channel) {
            return Err(format!(
                "conflicting channels between {PACKAGE_ARTIFACTS_FILENAME} ('{}') and {RELEASE_PLAN_FILENAME} ('{}')",
                pkg.channel, plan.channel
            ));
        }
        if !plan.app_id.is_empty() && pkg.app_id != plan.app_id {
            return Err(format!(
                "conflicting app_id between {PACKAGE_ARTIFACTS_FILENAME} ('{}') and {RELEASE_PLAN_FILENAME} ('{}')",
                pkg.app_id, plan.app_id
            ));
        }
    }

    let mut artifacts = Vec::new();
    if let Some(dir) = artifacts_dir {
        if dir.is_dir() {
            artifacts.extend(collect_deploy_artifacts(dir)?);
        } else if dir.is_file() {
            artifacts.push(DeployArtifact::from_path(dir)?);
        } else {
            return Err(format!("artifacts path does not exist: '{}'", dir.display()));
        }
    }
    if let Some(file) = single_artifact {
        if !file.is_file() {
            return Err(format!("artifact file does not exist: '{}'", file.display()));
        }
        artifacts.push(DeployArtifact::from_path(file)?);
    }

    let app_id = pkg_manifest
        .as_ref()
        .map(|m| m.app_id.clone())
        .or_else(|| release_plan.as_ref().filter(|p| !p.app_id.is_empty()).map(|p| p.app_id.clone()))
        .or_else(|| manifest.app.id.clone())
        .unwrap_or_else(|| "com.example.app".to_owned());
    let app_name = pkg_manifest
        .as_ref()
        .map(|m| m.app_name.clone())
        .or_else(|| manifest.app.name.clone())
        .unwrap_or_else(|| "App".to_owned());

    let inventory_version = release_plan
        .as_ref()
        .map(|p| p.version.as_str())
        .or_else(|| pkg_manifest.as_ref().map(|m| m.version.as_str()));
    let clean_override = version_override.map(str::trim).filter(|s| !s.is_empty());
    if let (Some(explicit), Some(inv_ver)) = (clean_override, inventory_version)
        && explicit != inv_ver
    {
        return Err(format!(
            "conflicting version override: --version '{explicit}' does not match release/package inventory version '{inv_ver}'"
        ));
    }
    let tag_version = tag_hint
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|t| t.strip_prefix('v').unwrap_or(t).to_owned());
    let version = clean_override
        .map(str::to_owned)
        .or_else(|| inventory_version.map(str::to_owned))
        .or(tag_version)
        .or(read_cargo_package_version(cwd)?)
        .ok_or_else(|| {
            format!(
                "cannot resolve release version: pass `--version <SEMVER>`, provide `{PACKAGE_ARTIFACTS_FILENAME}` / `{RELEASE_PLAN_FILENAME}`, or run from a directory with `Cargo.toml`"
            )
        })?;

    let channel = release_plan
        .as_ref()
        .map(|p| p.channel.clone())
        .or_else(|| pkg_manifest.as_ref().map(|m| m.channel.clone()))
        .unwrap_or_else(|| manifest.updater.channel.clone());

    let mut opts = DeployOptions::new(manifest, app_id, app_name, version);
    opts.channel = channel;
    opts.artifacts = artifacts;
    Ok(opts)
}

fn apply_tag_override(opts: &mut DeployOptions, tag: Option<&str>, version_given: bool) {
    let Some(raw_tag) = tag.map(str::trim).filter(|s| !s.is_empty()) else {
        return;
    };
    let gh = opts.manifest.deploy.github.get_or_insert_with(Default::default);
    if !version_given {
        if let Some(stripped) = raw_tag.strip_prefix('v') {
            gh.tag_prefix = "v".to_owned();
            opts.version = stripped.to_owned();
        } else {
            gh.tag_prefix = String::new();
            opts.version = raw_tag.to_owned();
        }
    } else if let Some(prefix) = raw_tag.strip_suffix(&opts.version) {
        gh.tag_prefix = prefix.to_owned();
    } else {
        gh.tag_prefix = String::new();
        opts.version = raw_tag.to_owned();
    }
}

fn run_single_provider(
    provider: &dyn DeployProvider,
    opts: &DeployOptions,
    env: &dyn EnvLookup,
    transport: &mut dyn HttpTransport,
) -> Result<DeployOutcome, String> {
    if opts.dry_run {
        let plan = provider.plan(opts, env)?;
        Ok(DeployOutcome {
            channel: provider.channel(),
            dry_run: true,
            uploaded: Vec::new(),
            release_url: None,
            external_id: None,
            notes: std::iter::once(plan.summary).chain(plan.actions).collect(),
        })
    } else {
        provider.deploy(opts, env, transport)
    }
}

fn format_outcomes(outcomes: &[DeployOutcome]) -> String {
    let mut out = String::new();
    for outcome in outcomes {
        let mode = if outcome.dry_run { "dry-run" } else { "deployed" };
        out.push_str(&format!("[deploy:{} ({mode})]\n", outcome.channel.as_str()));
        if let Some(ref url) = outcome.release_url {
            out.push_str(&format!("  url       {url}\n"));
        }
        if let Some(ref id) = outcome.external_id {
            out.push_str(&format!("  id        {id}\n"));
        }
        for item in &outcome.uploaded {
            out.push_str(&format!("  uploaded  {item}\n"));
        }
        for note in &outcome.notes {
            out.push_str(&format!("  {note}\n"));
        }
    }
    out
}

pub(crate) fn run_deploy_command(
    action: DeployAction,
    cwd: &Path,
    env: &dyn EnvLookup,
    transport: &mut dyn HttpTransport,
) -> Result<String, String> {
    match action {
        DeployAction::Github(DeployGithubArgs {
            tag,
            artifacts,
            repo,
            draft,
            prerelease,
            notes,
            no_clobber,
            version,
            dry_run,
        }) => {
            let mut opts = load_base_deploy_options(
                cwd,
                Some(&artifacts),
                None,
                version.as_deref(),
                tag.as_deref(),
            )?;
            apply_tag_override(&mut opts, tag.as_deref(), version.is_some());
            let gh = opts.manifest.deploy.github.get_or_insert_with(Default::default);
            if let Some(r) = repo {
                gh.repo = Some(r);
            }
            if prerelease {
                gh.prerelease = true;
            }
            if draft {
                opts.draft_override = Some(true);
            }
            opts.clobber = !no_clobber;
            opts.release_notes =
                crate::release::manifest::resolve_notes_input(notes.as_deref())?;
            opts.dry_run = dry_run;
            let outcome = run_single_provider(&GithubDeployProvider, &opts, env, transport)?;
            Ok(format_outcomes(&[outcome]))
        }
        DeployAction::S3(DeployS3Args {
            artifacts,
            version,
            endpoint,
            bucket,
            region,
            prefix,
            path_style,
            dry_run,
        }) => {
            let mut opts = load_base_deploy_options(
                cwd,
                Some(&artifacts),
                None,
                version.as_deref(),
                None,
            )?;
            let mut ov = OverlayEnv::new(env);
            let s3_cfg = opts.manifest.deploy.s3.get_or_insert_with(Default::default);
            if let Some(b) = bucket {
                let key = s3_cfg.bucket_env.clone().unwrap_or_else(|| "NV_S3_BUCKET".to_owned());
                ov.set(key, b);
            }
            if let Some(ep) = endpoint {
                let key = s3_cfg.endpoint_env.clone().unwrap_or_else(|| "NV_S3_ENDPOINT".to_owned());
                ov.set(key, ep);
            }
            if let Some(reg) = region {
                s3_cfg.region = Some(reg.clone());
                if let Some(ref reg_env) = s3_cfg.region_env {
                    ov.set(reg_env.clone(), reg);
                }
            }
            if let Some(pfx) = prefix {
                s3_cfg.prefix = Some(pfx);
            }
            if path_style {
                s3_cfg.path_style = true;
            }
            opts.dry_run = dry_run;
            let provider = S3DeployProvider::new();
            let outcome = run_single_provider(&provider, &opts, &ov, transport)?;
            Ok(format_outcomes(&[outcome]))
        }
        DeployAction::Apple(DeployAppleArgs {
            artifact,
            artifacts,
            platform,
            version,
            build_number,
            submit,
            asc_key_path,
            asc_key_id,
            asc_issuer_id,
            dry_run,
        }) => {
            let dir_fallback = if artifact.is_none() && artifacts.is_none() {
                Some(PathBuf::from("dist"))
            } else {
                artifacts
            };
            let mut opts = load_base_deploy_options(
                cwd,
                dir_fallback.as_deref(),
                artifact.as_deref(),
                version.as_deref(),
                None,
            )?;
            let mut ov = OverlayEnv::new(env);
            let ap = opts.manifest.deploy.apple.get_or_insert_with(Default::default);
            if let Some(p) = platform {
                ap.platforms = vec![p];
            }
            if submit {
                ap.submit_for_review = true;
            }
            if let Some(kp) = asc_key_path {
                let key = ap.api_key_path_env.clone().unwrap_or_else(|| "NV_ASC_KEY_PATH".to_owned());
                ov.set(key, kp.display().to_string());
            }
            if let Some(kid) = asc_key_id {
                let key = ap.api_key_id_env.clone().unwrap_or_else(|| "NV_ASC_KEY_ID".to_owned());
                ov.set(key, kid);
            }
            if let Some(iss) = asc_issuer_id {
                let key = ap.api_issuer_env.clone().unwrap_or_else(|| "NV_ASC_ISSUER_ID".to_owned());
                ov.set(key, iss);
            }
            opts.build_number = build_number;
            opts.dry_run = dry_run;
            let provider = AppleDeployProvider::new();
            let outcome = run_single_provider(&provider, &opts, &ov, transport)?;
            Ok(format_outcomes(&[outcome]))
        }
        DeployAction::GooglePlay(DeployGooglePlayArgs {
            artifact,
            artifacts,
            package_name,
            track,
            status,
            version_codes,
            rollout,
            notes,
            version,
            dry_run,
        }) => {
            let parsed_status = status
                .as_deref()
                .map(PlayReleaseStatus::parse)
                .transpose()?;
            let dir_fallback = if artifact.is_none()
                && artifacts.is_none()
                && parsed_status != Some(PlayReleaseStatus::Halted)
            {
                Some(PathBuf::from("dist"))
            } else {
                artifacts
            };
            let mut opts = load_base_deploy_options(
                cwd,
                dir_fallback.as_deref(),
                artifact.as_deref(),
                version.as_deref(),
                None,
            )?;
            if let Some(pkg) = package_name {
                opts.app_id = pkg;
            }
            let gp = opts.manifest.deploy.google_play.get_or_insert_with(Default::default);
            if let Some(t) = track {
                gp.track = t;
            }
            opts.play_status_override = parsed_status;
            opts.play_version_codes = version_codes;
            if let Some(frac) = rollout {
                gp.rollout_bps = Some(parse_play_rollout_bps(frac)?);
            }
            opts.release_notes =
                crate::release::manifest::resolve_notes_input(notes.as_deref())?;
            opts.dry_run = dry_run;
            let provider = GooglePlayDeployProvider::new();
            let outcome = run_single_provider(&provider, &opts, env, transport)?;
            Ok(format_outcomes(&[outcome]))
        }
        DeployAction::MicrosoftStore(DeployMicrosoftStoreArgs {
            artifact,
            artifacts,
            app_id,
            flight_id,
            no_commit,
            replace_pending,
            version,
            dry_run,
        }) => {
            let dir_fallback = if artifact.is_none() && artifacts.is_none() {
                Some(PathBuf::from("dist"))
            } else {
                artifacts
            };
            let mut opts = load_base_deploy_options(
                cwd,
                dir_fallback.as_deref(),
                artifact.as_deref(),
                version.as_deref(),
                None,
            )?;
            let mut ov = OverlayEnv::new(env);
            let ms = opts.manifest.deploy.microsoft_store.get_or_insert_with(Default::default);
            if let Some(aid) = app_id {
                let key = ms.app_id_env.clone().unwrap_or_else(|| "NV_MS_STORE_APP_ID".to_owned());
                ov.set(key, aid);
            }
            if let Some(fid) = flight_id {
                let key = ms.flight_id_env.clone().unwrap_or_else(|| "NV_MS_STORE_FLIGHT_ID".to_owned());
                ov.set(key, fid);
            }
            opts.no_commit = no_commit;
            opts.replace_pending = replace_pending;
            opts.dry_run = dry_run;
            let provider = MicrosoftStoreDeployProvider::new();
            let outcome = run_single_provider(&provider, &opts, &ov, transport)?;
            Ok(format_outcomes(&[outcome]))
        }
        DeployAction::All(DeployAllArgs {
            artifacts,
            version,
            tag,
            channels,
            dry_run,
        }) => {
            let mut opts = load_base_deploy_options(
                cwd,
                Some(&artifacts),
                None,
                version.as_deref(),
                tag.as_deref(),
            )?;
            apply_tag_override(&mut opts, tag.as_deref(), version.is_some());
            if !channels.is_empty() {
                let parsed = channels
                    .iter()
                    .map(|c| DeployChannel::parse(c).map_err(|e| e.to_string()))
                    .collect::<Result<Vec<_>, _>>()?;
                opts.manifest.deploy.channels = parsed;
            }
            opts.dry_run = dry_run;
            let outcomes = run_deploy_all_default(&opts, env, transport)?;
            Ok(format_outcomes(&outcomes))
        }
        DeployAction::Init(DeployInitArgs {
            out,
            platforms,
            channels,
            force,
        }) => {
            let manifest = NvManifest::load_for_dir(cwd)
                .map_err(|e| format!("failed to parse nativeview.toml: {e}"))?;
            let parsed_channels = if channels.is_empty() {
                manifest.deploy.channels.clone()
            } else {
                channels
                    .iter()
                    .map(|c| DeployChannel::parse(c).map_err(|e| e.to_string()))
                    .collect::<Result<Vec<_>, _>>()?
            };
            let dest = write_release_workflow(
                cwd,
                &DeployInitOptions {
                    platforms,
                    channels: parsed_channels,
                    force,
                    app_name: manifest.app.name,
                    output_path: out,
                },
            )?;
            Ok(format!("Generated release workflow at '{}'\n", dest.display()))
        }
    }
}
