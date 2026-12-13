//! Shared build-profile, feature-selection, wire-mode resolution, and plan preparation helpers
//! for `nv build` and `nv run`.

use std::collections::BTreeMap;
use std::path::Path;

use clap::Args;
use nativeview_cli::manifest::{AppPresenceConfig, NvManifest, SizeProfileMode, WireMode};

use super::host_cache::HostShell;
use super::signing::SigningCliArgs;
use super::target::{
    filter_platform_for_target, resolve_target_and_shell, resolved_out_dir, BuildTarget,
    ResolvedBuildPlan, WASM_TARGET,
};
use super::wasm_guest::WASM_GUEST_FEATURE;
use crate::cargo_env::{
    resolve_app_and_optional_sdk_with_features, AppContext, AppMetadataFeatures, AppSelector,
    ArtifactKind, BuildArtifactSpec, BuildProfile, NvSdkRoot,
};

/// Shared Cargo feature, wire-pairing, and size-optimization CLI flags for `nv build` and `nv run`.
#[derive(Debug, Default, Clone, PartialEq, Eq, Args)]
pub(crate) struct BuildProfileCliArgs {
    /// Comma-separated or repeatable Cargo feature names forwarded to `cargo metadata` and app builds.
    #[arg(long, value_name = "FEATURES", value_delimiter = ',')]
    pub features: Vec<String>,
    /// Disable default Cargo features for the app crate (also prunes `-DNV_MODULES`).
    #[arg(long, default_value_t = false)]
    pub no_default_features: bool,
    /// Override `[build].wire` (`auto`, `on`, or `off`) for embedded `nativeview-runtime` wire pairing.
    #[arg(long, value_name = "MODE")]
    pub wire: Option<String>,
    /// Force the `nv-size` / `MinSizeRel` size-optimized profile on release builds.
    #[arg(long, default_value_t = false)]
    pub size_opt: bool,
}

/// Borrowed Cargo feature selection forwarded into app `cdylib` build specs.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AppFeatureSelection<'a> {
    pub no_default_features: bool,
    pub features: &'a [String],
}

/// Launch-specific options rendered in `[run]` sections of `nv run --dry-run`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlanRunOptions<'a> {
    pub http_port: u16,
    pub direct: bool,
    pub device: Option<&'a str>,
    pub headless: bool,
    pub pair_only: bool,
    pub pair_uri: Option<&'a str>,
    pub shell_args: &'a [String],
}

/// Appends manifest-configured desktop shell flags (`--presence`, `--width`, `--height`).
pub(crate) fn append_manifest_shell_args(args: &mut Vec<String>, manifest: &NvManifest) {
    if manifest.app.presence != AppPresenceConfig::Standard {
        args.push("--presence".to_owned());
        args.push(manifest.app.presence.as_str().to_owned());
    }
    if let Some(w) = manifest.app.width {
        args.push("--width".to_owned());
        args.push(w.to_string());
    }
    if let Some(h) = manifest.app.height {
        args.push("--height".to_owned());
        args.push(h.to_string());
    }
}

/// Computes CLI launch arguments passed to a Linux/Windows/TUI host shell binary.
pub(crate) fn desktop_shell_launch_args(
    shell: HostShell,
    dylib_path: &Path,
    manifest: &NvManifest,
    extra_args: &[String],
) -> Vec<String> {
    let mut args = vec!["--dylib".to_owned(), dylib_path.display().to_string()];
    if shell != HostShell::Tui {
        append_manifest_shell_args(&mut args, manifest);
    }
    if matches!(shell, HostShell::Skia | HostShell::Tui) {
        args.push("--no-ws".to_owned());
    }
    args.extend(extra_args.iter().cloned());
    args
}

/// Normalizes CLI `--features` entries (splits commas, trims whitespace, drops empties, deduplicates
/// in first-seen order).
pub(crate) fn normalize_cli_features(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for entry in raw {
        for token in entry.split(',') {
            let trimmed = token.trim();
            if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
                out.push(trimmed.to_owned());
            }
        }
    }
    out
}

/// Resolves whether `nativeview-runtime` compiles with its default `wire` feature.
pub(crate) fn resolve_wire_enabled(
    cli_wire: Option<&str>,
    manifest_wire: WireMode,
    release: bool,
    is_dev_or_pair: bool,
) -> Result<bool, String> {
    let mode = match cli_wire {
        Some(raw) => WireMode::parse_cli(raw)?,
        None => manifest_wire,
    };
    Ok(mode.resolve(release, is_dev_or_pair))
}

/// Resolves the Cargo/CMake [`BuildProfile`] from `--release`, `--size-opt`, `[build].size_profile`,
/// and the target platform (`wasm-guest` and iOS `--app-clip` default to `NvSize` under `Auto`).
pub(crate) fn resolve_build_profile(
    release: bool,
    cli_size_opt: bool,
    manifest_size_profile: SizeProfileMode,
    target: BuildTarget,
    app_clip: bool,
) -> BuildProfile {
    let auto_min_size = matches!(target, BuildTarget::WasmGuest) || app_clip;
    let size_opt = manifest_size_profile.resolve_size_opt(release, cli_size_opt, auto_min_size);
    BuildProfile::from_release(release, size_opt)
}

/// Computes the `cargo metadata` feature policy for resolving `app.host_modules`.
pub(crate) fn metadata_features_for_build(
    target: BuildTarget,
    no_default_features: bool,
    features: &[String],
) -> AppMetadataFeatures<'static> {
    if target == BuildTarget::WasmGuest {
        return if features.is_empty() {
            AppMetadataFeatures::NoDefaultWithOptional(WASM_GUEST_FEATURE)
        } else {
            AppMetadataFeatures::Explicit {
                no_default_features: true,
                features: features.to_vec(),
            }
        };
    }
    if !no_default_features && features.is_empty() {
        AppMetadataFeatures::Default
    } else {
        AppMetadataFeatures::Explicit {
            no_default_features,
            features: features.to_vec(),
        }
    }
}

/// Builds the Cargo [`BuildArtifactSpec`] for an app's native `cdylib`.
pub(crate) fn app_cdylib_spec(
    app: &AppContext,
    profile: BuildProfile,
    features: AppFeatureSelection<'_>,
    suffix: &str,
) -> BuildArtifactSpec {
    BuildArtifactSpec {
        manifest_path: Some(app.manifest_path.clone()),
        working_dir: app.manifest_dir.clone(),
        package: app.package_name.clone(),
        package_id: app.package_id.clone(),
        artifact_name: app.lib_name.clone(),
        kind: ArtifactKind::Cdylib,
        crate_type_override: None,
        target_triple: None,
        no_default_features: features.no_default_features,
        features: features.features.to_vec(),
        profile,
        custom_profile: None,
        locked: app.has_lockfile,
        target_dir: Some(app.target_directory.clone()),
        env: BTreeMap::new(),
        expected_suffix: suffix.to_owned(),
    }
}

/// Builds the Cargo [`BuildArtifactSpec`] for an app's `wasm32-unknown-unknown` web `cdylib`.
pub(crate) fn app_wasm_spec(
    app: &AppContext,
    profile: BuildProfile,
    extra_features: &[String],
) -> BuildArtifactSpec {
    let mut features = vec!["web".to_owned()];
    for f in extra_features {
        if !features.iter().any(|existing| existing == f) {
            features.push(f.clone());
        }
    }
    BuildArtifactSpec {
        manifest_path: Some(app.manifest_path.clone()),
        working_dir: app.manifest_dir.clone(),
        package: app.package_name.clone(),
        package_id: app.package_id.clone(),
        artifact_name: app.lib_name.clone(),
        kind: ArtifactKind::Cdylib,
        crate_type_override: None,
        target_triple: Some(WASM_TARGET.to_owned()),
        no_default_features: true,
        features,
        profile,
        custom_profile: None,
        locked: app.has_lockfile,
        target_dir: Some(app.target_directory.clone()),
        env: BTreeMap::new(),
        expected_suffix: ".wasm".to_owned(),
    }
}

/// Resolves `AppContext`, optional `NvSdkRoot`, `NvManifest`, and `ResolvedBuildPlan` for
/// `nv build` and `nv run`, ensuring `nativeview.toml` is loaded before resolving `wire`,
/// `size_profile`, and `link` settings.
#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_build_plan(
    selector: &AppSelector,
    target_opt: Option<&str>,
    shell_opt: Option<&str>,
    sdk_root_opt: Option<&Path>,
    out_opt: Option<&Path>,
    release: bool,
    is_pair: bool,
    app_clip: bool,
    profile_cli: &BuildProfileCliArgs,
    signing: SigningCliArgs,
    cwd: &Path,
) -> Result<(AppContext, Option<NvSdkRoot>, NvManifest, ResolvedBuildPlan), String> {
    let target_pre = match target_opt {
        Some(raw) => BuildTarget::parse(raw)?,
        None => BuildTarget::host_default()?,
    };
    let features = normalize_cli_features(&profile_cli.features);
    let no_default_features = profile_cli.no_default_features;
    let meta_features = metadata_features_for_build(target_pre, no_default_features, &features);

    let (mut app, sdk_root) = resolve_app_and_optional_sdk_with_features(
        selector,
        sdk_root_opt,
        cwd,
        filter_platform_for_target(target_pre),
        meta_features,
    )?;
    if !matches!(target_pre, BuildTarget::Web | BuildTarget::WasmGuest) && sdk_root.is_none() {
        return Err(
            "could not locate NV SDK root; run `nv sdk install`, pass --sdk-root <DIR>, or set NV_SDK_ROOT"
                .to_owned(),
        );
    }

    // Load `nativeview.toml` before resolving `[build]` wire/profile/link policy and target shell.
    let manifest = NvManifest::load_for_dir(&app.manifest_dir).map_err(|e| e.to_string())?;
    let (target, shell) = resolve_target_and_shell(target_opt, shell_opt, &manifest)?;
    let wire_enabled =
        resolve_wire_enabled(profile_cli.wire.as_deref(), manifest.build.wire, release, is_pair)?;
    let profile = resolve_build_profile(
        release,
        profile_cli.size_opt,
        manifest.build.size_profile,
        target,
        app_clip,
    );

    if !target.is_export_package() {
        app.apply_manifest_host_modules(&manifest);
    }
    let out_dir =
        resolved_out_dir(&app.target_directory, &app.lib_name, target, shell, out_opt, cwd);
    let plan = ResolvedBuildPlan {
        target,
        shell,
        out_dir,
        release,
        profile,
        wire_enabled,
        link_mode: manifest.build.link,
        no_default_features,
        features,
        companion: false,
        signing,
    };
    if target == BuildTarget::Android {
        manifest.resolved_android_id(&app.manifest_app_info()).map_err(|e| e.to_string())?;
    }
    Ok((app, sdk_root, manifest, plan))
}
