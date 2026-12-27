//! Dispatcher for `nv release <keygen|sign|delta|manifest|ota>`.

use std::env;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::NvManifest;
use nativeview_cli::net::{EnvLookup, OsEnv};
use nativeview_cli::release::{
    run_delta, run_keygen, run_manifest, run_ota_manifest, run_sign, run_verify,
    AppInstallerEmitConfig, DeltaMode, DeltaOptions, KeygenOptions, ManifestOptions,
    OtaManifestOptions, PrivateKeySource, SignOptions, SparkleEmitConfig, SwManifestEmitConfig,
    VerifyOptions, SHA256SUMS_FILENAME,
};

use crate::args_release::{
    ReleaseAction, ReleaseDeltaArgs, ReleaseKeygenArgs, ReleaseManifestArgs, ReleaseOtaArgs,
    ReleaseSignArgs,
};

const DEFAULT_SIGNING_KEY_ENV: &str = "NV_RELEASE_SIGNING_KEY";

pub(crate) fn cmd_release(action: ReleaseAction) {
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    match run_release_command(action, &cwd, &OsEnv) {
        Ok(report) => print!("{report}"),
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
    }
}

fn resolve_key_source(
    explicit: Option<&str>,
    env: &dyn EnvLookup,
    fallback_default_env: bool,
) -> Option<PrivateKeySource> {
    if let Some(raw) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(var) = raw.strip_prefix("env:") {
            return Some(PrivateKeySource::EnvVar(var.trim().to_owned()));
        }
        let path = Path::new(raw);
        if path.exists() || raw.contains('/') || raw.contains('\\') || raw.contains('.') {
            return Some(PrivateKeySource::File(path.to_path_buf()));
        }
        if raw.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_') {
            return Some(PrivateKeySource::EnvVar(raw.to_owned()));
        }
        return Some(PrivateKeySource::File(path.to_path_buf()));
    }
    if fallback_default_env && env.get_var(DEFAULT_SIGNING_KEY_ENV).is_some() {
        return Some(PrivateKeySource::EnvVar(DEFAULT_SIGNING_KEY_ENV.to_owned()));
    }
    None
}

struct InferredManifestDefaults {
    base_url: Option<String>,
    channel: Option<String>,
    ota_channel: Option<String>,
    app_id: Option<String>,
    sw_cache_prefix: Option<String>,
}

fn infer_manifest_defaults(cwd: &Path) -> Result<InferredManifestDefaults, String> {
    let manifest = NvManifest::load_for_dir(cwd)
        .map_err(|e| format!("failed to parse nativeview.toml: {e}"))?;
    let base_url = manifest
        .updater
        .endpoints
        .first()
        .or_else(|| manifest.updater.ota.endpoints.first())
        .and_then(|endpoint| {
            let (parent, _) = endpoint.rsplit_once('/')?;
            (parent.starts_with("https://") || parent.starts_with("http://"))
                .then(|| parent.to_owned())
        });
    let has_manifest_file = cwd.join("nativeview.toml").is_file();
    let app_id = manifest
        .app
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let channel = has_manifest_file.then(|| manifest.updater.channel.clone());
    let ota_channel = has_manifest_file.then(|| {
        manifest
            .updater
            .ota
            .channel
            .clone()
            .unwrap_or_else(|| manifest.updater.channel.clone())
    });
    let sw_cache_prefix = manifest
        .package
        .web
        .sw_cache_prefix
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    Ok(InferredManifestDefaults { base_url, channel, ota_channel, app_id, sw_cache_prefix })
}

fn find_web_pwa_dir(inputs: &[PathBuf]) -> Option<PathBuf> {
    for p in inputs {
        if p.is_dir() {
            if p.join("pwa").is_dir() {
                return Some(p.join("pwa"));
            }
            if p.join("index.html").is_file() || p.join("sw-manifest.json").is_file() {
                return Some(p.clone());
            }
        }
    }
    None
}

pub(crate) fn run_release_command(
    action: ReleaseAction,
    cwd: &Path,
    env: &dyn EnvLookup,
) -> Result<String, String> {
    match action {
        ReleaseAction::Keygen(ReleaseKeygenArgs {
            out_private,
            out_public,
            write_manifest,
            key_id,
            rotate,
            force,
            dry_run,
        }) => {
            let mut opts = KeygenOptions::new(out_private);
            opts.public_key_out = out_public;
            opts.write_manifest = write_manifest;
            opts.key_id = key_id;
            opts.rotate = rotate;
            opts.force = force;
            opts.dry_run = dry_run;
            let report = run_keygen(&opts)?;
            let mut out = format!(
                "Generated Ed25519 release keypair (key_id={})\n  private  {}\n  public   {}\n  pubkey   {}\n",
                report.key_id,
                report.private_key_path.display(),
                report.public_key_path.display(),
                report.public_key_base64,
            );
            if let Some(ref mp) = report.manifest_path {
                out.push_str(&format!("  manifest {}\n", mp.display()));
            }
            Ok(out)
        }
        ReleaseAction::Sign(ReleaseSignArgs {
            mut files,
            dir,
            checksums,
            private_key,
            verify,
            force,
            dry_run,
        }) => {
            if let Some(d) = dir {
                files.push(d);
            }
            if let Some(pubkey) = verify {
                let target = files.into_iter().next().unwrap_or_else(|| {
                    checksums.unwrap_or_else(|| cwd.join(SHA256SUMS_FILENAME))
                });
                let report = run_verify(&VerifyOptions {
                    target,
                    public_key: pubkey,
                    require_sums_signature: true,
                })?;
                return Ok(format!(
                    "Verified {} artifact(s) against '{}' (sums_sig={})\n",
                    report.artifacts.len(),
                    report.sums_path.display(),
                    report.sums_signature_verified,
                ));
            }
            if files.is_empty() {
                return Err("`nv release sign` requires at least one file/directory (or `--dir <DIR>`)".to_owned());
            }
            let key_source = resolve_key_source(private_key.as_deref(), env, true);
            let report = run_sign(
                &SignOptions {
                    inputs: files,
                    sums_out: checksums,
                    private_key: key_source,
                    force,
                    dry_run,
                },
                env,
            )?;
            let mut out = format!(
                "Signed {} artifact(s)\n  checksums {}\n",
                report.artifacts.len(),
                report.sums_path.display(),
            );
            if let Some(ref sig) = report.sums_signature_path {
                out.push_str(&format!("  sums_sig  {}\n", sig.display()));
            }
            Ok(out)
        }
        ReleaseAction::Delta(ReleaseDeltaArgs {
            from,
            to,
            out,
            from_dir,
            to_dir,
            out_dir,
            from_version,
            to_version,
            level,
            sign,
            private_key,
            verify,
            public_key,
            dry_run,
        }) => {
            let mode = if let (Some(fd), Some(td)) = (from_dir, to_dir) {
                let od = out_dir.ok_or_else(|| {
                    "`nv release delta --from-dir ... --to-dir ...` requires `--out-dir <DIR>`"
                        .to_owned()
                })?;
                DeltaMode::Batch {
                    from_dir: fd,
                    to_dir: td,
                    out_dir: od,
                    from_version,
                    to_version,
                }
            } else if verify && to.is_none() {
                let f = from.ok_or_else(|| {
                    "`nv release delta --verify` requires `--from <BASE>` and `--out <PATCH>`"
                        .to_owned()
                })?;
                let delta = out.ok_or_else(|| {
                    "`nv release delta --verify` requires `--out <PATCH>`".to_owned()
                })?;
                DeltaMode::Verify { from: f, delta, expected_to: None, public_key }
            } else {
                let f = from.ok_or_else(|| {
                    "`nv release delta` requires either `--from`/`--to`/`--out` or `--from-dir`/`--to-dir`/`--out-dir`"
                        .to_owned()
                })?;
                let t = to.ok_or_else(|| "`nv release delta --from` requires `--to <TARGET>`".to_owned())?;
                let o = out.ok_or_else(|| "`nv release delta --from --to` requires `--out <PATCH>`".to_owned())?;
                DeltaMode::Single { from: f, to: t, out: o, from_version }
            };

            let key_source = if sign || private_key.is_some() {
                let src = resolve_key_source(private_key.as_deref(), env, true).ok_or_else(|| {
                    "`--sign` requires `--private-key <KEY>` or `NV_RELEASE_SIGNING_KEY`".to_owned()
                })?;
                Some(src)
            } else {
                None
            };

            let summary = run_delta(
                &DeltaOptions {
                    mode,
                    level,
                    private_key: key_source,
                    verify,
                    dry_run,
                },
                env,
            )?;
            let mut txt = format!(
                "Delta complete: {} patch(es), {} -> {} bytes ({:.1}% saved)\n",
                summary.patches.len(),
                summary.total_target_bytes,
                summary.total_delta_bytes,
                summary.total_savings_percent,
            );
            for p in &summary.patches {
                txt.push_str(&format!(
                    "  - {} ({} bytes, wlog={}, verified={}, signed={})\n",
                    p.delta_path.display(),
                    p.delta_bytes,
                    p.window_log,
                    p.verified,
                    p.signed,
                ));
            }
            if let Some(ref idx) = summary.index_path {
                txt.push_str(&format!("  index {}\n", idx.display()));
            }
            Ok(txt)
        }
        ReleaseAction::Manifest(ReleaseManifestArgs {
            artifacts,
            version,
            app_id,
            sequence,
            build_number,
            channel,
            base_url,
            notes,
            rollout_percent,
            mandatory,
            expires_hours,
            key_id,
            private_key,
            delta_dir,
            sparkle,
            appinstaller,
            appinstaller_arch,
            sw_manifest,
            out_dir,
            dry_run,
        }) => {
            if artifacts.is_empty() {
                return Err(
                    "`nv release manifest` requires at least one `--artifacts <PATH>` (a `package-artifacts.json` file or artifact directory)"
                        .to_owned(),
                );
            }
            let mut package_manifests = Vec::new();
            let mut artifact_dirs = Vec::new();
            for item in &artifacts {
                if item.is_file() {
                    package_manifests.push(item.clone());
                } else if item.is_dir() {
                    let pkg_json = item.join("package-artifacts.json");
                    if pkg_json.is_file() {
                        package_manifests.push(pkg_json);
                    } else {
                        artifact_dirs.push(item.clone());
                    }
                } else {
                    return Err(format!("artifact input does not exist: '{}'", item.display()));
                }
            }
            let defaults = infer_manifest_defaults(cwd)?;
            let resolved_base_url = match base_url {
                Some(u) if u.trim().is_empty() => {
                    return Err(
                        "`--base-url` must not be empty; omit it for web/mobile-only publication plans or pass an https:// URL"
                            .to_owned(),
                    );
                }
                Some(u) => u,
                None => defaults.base_url.unwrap_or_default(),
            };
            // When `package-artifacts.json` inputs are present, keep `channel` and `app_id` as
            // `None` unless explicitly passed so `run_manifest` inherits the inventory values and
            // rejects any explicit flag contradiction.
            let resolved_channel = match channel {
                Some(explicit) => Some(explicit),
                None if package_manifests.is_empty() => defaults.channel,
                None => None,
            };
            let resolved_app_id = match app_id {
                Some(explicit) => Some(explicit),
                None if package_manifests.is_empty() => defaults.app_id,
                None => None,
            };
            let key_source = resolve_key_source(private_key.as_deref(), env, true);

            let sparkle_cfg = sparkle.map(|p| {
                let out = if p == Path::new("auto") { out_dir.join("appcast.xml") } else { p };
                SparkleEmitConfig {
                    out,
                    title: None,
                    link: None,
                    minimum_system_version: None,
                    build_number: build_number.clone(),
                }
            });
            let appinstaller_cfg = appinstaller.map(|p| {
                let out = if p == Path::new("auto") {
                    out_dir.join("app.appinstaller")
                } else {
                    p
                };
                AppInstallerEmitConfig {
                    out,
                    appinstaller_uri: None,
                    msix_uri: None,
                    identity_name: None,
                    publisher: None,
                    processor_architecture: appinstaller_arch.clone(),
                    hours_between_checks: 24,
                }
            });
            let sw_cfg = match sw_manifest {
                Some(p) => {
                    let web_dir = if p == Path::new("auto") {
                        find_web_pwa_dir(&artifacts).ok_or_else(|| {
                            "`--sw-manifest` could not locate a web `pwa/` directory; pass `--sw-manifest <WEB_DIR>`"
                                .to_owned()
                        })?
                    } else {
                        p
                    };
                    Some(SwManifestEmitConfig {
                        out: out_dir.join("sw-manifest.json"),
                        web_dir,
                        base_url: None,
                        cache_prefix: defaults.sw_cache_prefix,
                    })
                }
                None => None,
            };

            let report = run_manifest(
                &ManifestOptions {
                    package_manifests,
                    artifact_dirs,
                    version,
                    app_id: resolved_app_id,
                    sequence,
                    channel: resolved_channel,
                    base_url: resolved_base_url,
                    notes,
                    rollout_percent,
                    mandatory,
                    expires_hours,
                    published_at: None,
                    key_id,
                    delta_dir,
                    private_key: key_source,
                    out: out_dir.join("latest.json"),
                    sparkle: sparkle_cfg,
                    appinstaller: appinstaller_cfg,
                    sw_manifest: sw_cfg,
                    dry_run,
                },
                env,
            )?;

            let mut out = if report.manifest_json.is_empty() {
                format!(
                    "Emitted release publication plan v{} (seq={}, platforms=0)\n",
                    report.payload.version, report.payload.sequence,
                )
            } else {
                format!(
                    "Emitted release manifest v{} (seq={}, signed={}, platforms={})\n  latest       {}\n",
                    report.payload.version,
                    report.payload.sequence,
                    report.signed,
                    report.payload.platforms.len(),
                    report.manifest_path.display(),
                )
            };
            if let Some(ref sp) = report.sparkle_path {
                out.push_str(&format!("  sparkle      {}\n", sp.display()));
            }
            if let Some(ref ai) = report.appinstaller_path {
                out.push_str(&format!("  appinstaller {}\n", ai.display()));
            }
            if let Some(ref sw) = report.sw_manifest_path {
                out.push_str(&format!("  sw_manifest  {}\n", sw.display()));
            }
            Ok(out)
        }
        ReleaseAction::Ota(ReleaseOtaArgs {
            wasm_meta,
            wasm,
            assets_manifest,
            assets_dir,
            external_assets,
            app_id,
            version,
            sequence,
            channel,
            base_url,
            min_native_version,
            max_native_version,
            notes,
            rollout_percent,
            mandatory,
            expires_hours,
            key_id,
            private_key,
            out,
            dry_run,
        }) => {
            let defaults = infer_manifest_defaults(cwd)?;
            let resolved_ota_channel = channel.or(defaults.ota_channel);
            let resolved_app_id = app_id
                .or(defaults.app_id)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    "`nv release ota` requires a non-empty app ID via `--app-id <APP_ID>` or `[app].id` in nativeview.toml"
                        .to_owned()
                })?;
            let key_source = resolve_key_source(private_key.as_deref(), env, true);
            let report = run_ota_manifest(
                &OtaManifestOptions {
                    app_id: resolved_app_id,
                    guest_meta_path: wasm_meta,
                    wasm_path: wasm,
                    assets_manifest_path: assets_manifest,
                    assets_dir,
                    external_assets,
                    version,
                    sequence,
                    channel: resolved_ota_channel,
                    base_url,
                    min_native_version,
                    max_native_version,
                    nv_abi_version: None,
                    guest_abi_version: None,
                    extra_required_modules: Vec::new(),
                    notes,
                    mandatory,
                    rollout_percent,
                    expires_hours,
                    published_at: None,
                    fallback_store_url: None,
                    key_id,
                    private_key: key_source,
                    out,
                    dry_run,
                },
                env,
            )?;
            Ok(format!(
                "Emitted OTA manifest v{} (seq={}, signed={}, audited_assets={})\n  ota_manifest {}\n",
                report.payload.version,
                report.payload.sequence,
                report.signed,
                report.audited_asset_count,
                report.manifest_path.display(),
            ))
        }
    }
}
