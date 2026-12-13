//! Shared iOS App Clip helpers bridging `[apple.app_clip]` with Phase 1 (`nv-size`,
//! feature-scoped `-DNV_MODULES` auto-pruning) and Phase 2 (unified static release linking).

use std::collections::BTreeMap;
use std::path::Path;

use nativeview_cli::manifest::{AppleAppClipSection, NvManifest};

use crate::build::options::AppFeatureSelection;
use crate::build::static_leaf::StaticLeafSpec;
use crate::build::target::{filter_platform_for_target, BuildTarget};
use crate::cargo_env::{
    resolve_app_and_optional_sdk_with_features, AppContext, AppMetadataFeatures, AppSelector,
    BuildProfile,
};

/// Merges `[apple.app_clip]` Cargo feature settings with any CLI `--no-default-features` /
/// `--features` flags, deduplicating feature names in first-seen order.
pub(crate) fn merge_app_clip_features(
    clip: &AppleAppClipSection,
    cli: AppFeatureSelection<'_>,
) -> (bool, Vec<String>) {
    let no_default_features = clip.no_default_features || cli.no_default_features;
    let mut features = Vec::with_capacity(clip.features.len() + cli.features.len());
    for feat in clip.features.iter().chain(cli.features.iter()) {
        let trimmed = feat.trim();
        if !trimmed.is_empty() && !features.iter().any(|existing| existing == trimmed) {
            features.push(trimmed.to_owned());
        }
    }
    (no_default_features, features)
}

/// Returns `true` when the App Clip target requires a distinct Rust artifact from the main app
/// (different package, feature set, or custom release profile).
pub(crate) fn app_clip_has_distinct_rust_config(
    clip: &AppleAppClipSection,
    cli: AppFeatureSelection<'_>,
) -> bool {
    if clip.package.is_some() || clip.profile.is_some() {
        return true;
    }
    let (merged_ndf, merged_features) = merge_app_clip_features(clip, cli);
    merged_ndf != cli.no_default_features || merged_features != cli.features
}

/// Constructs a [`StaticLeafSpec`] for an iOS App Clip target, forwarding the merged App Clip
/// features, optional package override, and optional `[apple.app_clip].profile`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn app_clip_static_leaf_spec<'a>(
    app: &'a AppContext,
    sdk_root: &'a Path,
    clip: &'a AppleAppClipSection,
    wire_enabled: bool,
    merged_no_default_features: bool,
    merged_features: &'a [String],
    profile: BuildProfile,
    target_triple: &'a str,
    env: BTreeMap<String, String>,
) -> StaticLeafSpec<'a> {
    let mut leaf = StaticLeafSpec::for_app(
        app,
        sdk_root,
        wire_enabled,
        AppFeatureSelection {
            no_default_features: merged_no_default_features,
            features: merged_features,
        },
        profile,
        Some(target_triple),
        env,
        false,
    );
    if let Some(pkg) = clip.package.as_deref() {
        leaf.app_package_name = pkg;
    }
    leaf.custom_profile = clip.profile.as_deref();
    leaf
}

/// Resolves the `-DNV_MODULES` host module list for an App Clip target:
/// - If `[apple.app_clip].modules` is explicitly set, returns that list verbatim as an override.
/// - Otherwise, re-runs `cargo metadata` scoped to the App Clip's effective features (and optional
///   `[apple.app_clip].package`) so unused host modules are automatically pruned without manual
///   module lists.
pub(crate) fn resolve_app_clip_host_modules(
    app: &AppContext,
    manifest: &NvManifest,
    clip: &AppleAppClipSection,
    target: BuildTarget,
    cli: AppFeatureSelection<'_>,
    sdk_root_opt: Option<&Path>,
    cwd: &Path,
) -> Result<Vec<String>, String> {
    if let Some(explicit) = clip.modules.as_deref() {
        return Ok(explicit.to_vec());
    }
    let (eff_ndf, eff_features) = merge_app_clip_features(clip, cli);
    if clip.package.is_none()
        && eff_ndf == cli.no_default_features
        && eff_features == cli.features
    {
        return Ok(app.host_modules.clone());
    }
    let selector = if let Some(pkg) = clip.package.as_ref() {
        AppSelector { app_path: None, package: Some(pkg.clone()) }
    } else {
        AppSelector { app_path: Some(app.manifest_path.clone()), package: None }
    };
    let meta_cwd = if clip.package.is_some() { app.manifest_dir.as_path() } else { cwd };
    let meta_features = if !eff_ndf && eff_features.is_empty() {
        AppMetadataFeatures::Default
    } else {
        AppMetadataFeatures::Explicit {
            no_default_features: eff_ndf,
            features: eff_features,
        }
    };
    let (mut clip_app, _) = resolve_app_and_optional_sdk_with_features(
        &selector,
        sdk_root_opt,
        meta_cwd,
        filter_platform_for_target(target),
        meta_features,
    )?;
    clip_app.apply_manifest_host_modules(manifest);
    Ok(clip_app.host_modules)
}
