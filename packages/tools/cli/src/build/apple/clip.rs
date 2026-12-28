//! Shared iOS App Clip helpers bridging `[apple.app_clip]` with Phase 1 (`nv-size`,
//! feature-scoped `-DNV_MODULES` auto-pruning) and Phase 2 (unified static release linking).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{AppleAppClipSection, ModulePermission, NvManifest};

use crate::build::options::AppFeatureSelection;
use crate::build::static_leaf::StaticLeafSpec;
use crate::build::target::{filter_platform_for_target, BuildTarget};
use crate::cargo_env::{
    resolve_app_and_optional_sdk_with_features, AppContext, AppMetadataFeatures, AppSelector,
    BuildProfile,
};

/// Resolved Cargo crate metadata for an iOS App Clip target (which may name a separate workspace
/// crate via `[apple.app_clip].package` or reuse the main app crate).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedAppClipCrate {
    pub package_name: String,
    pub manifest_path: PathBuf,
    pub manifest_dir: PathBuf,
    pub lib_name: String,
    pub has_rlib: bool,
    pub host_modules: Vec<String>,
    pub module_permissions: Vec<ModulePermission>,
}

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

fn same_feature_set(a: &[String], b: &[String]) -> bool {
    let set_a: BTreeSet<&str> = a.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    let set_b: BTreeSet<&str> = b.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    set_a == set_b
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
    merged_ndf != cli.no_default_features || !same_feature_set(&merged_features, cli.features)
}

/// Constructs a [`StaticLeafSpec`] for an iOS App Clip target, forwarding the merged App Clip
/// features, optional resolved `[apple.app_clip].package` manifest dir/name, and optional
/// `[apple.app_clip].profile`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn app_clip_static_leaf_spec<'a>(
    app: &'a AppContext,
    clip_crate: Option<&'a ResolvedAppClipCrate>,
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
    if let Some(resolved) = clip_crate {
        leaf.app_package_name = &resolved.package_name;
        leaf.app_manifest_dir = &resolved.manifest_dir;
    } else if let Some(pkg) = clip.package.as_deref() {
        leaf.app_package_name = pkg;
    }
    leaf.custom_profile = clip.profile.as_deref();
    leaf
}

/// Resolves the App Clip crate's Cargo metadata (`manifest_dir`, `manifest_path`, `has_rlib`,
/// `lib_name`, and `-DNV_MODULES` host module list):
/// - When `[apple.app_clip].package` names a separate workspace crate, resolves that package via
///   `cargo metadata` so its actual `manifest_dir` and `has_rlib` are used in static builds.
/// - When `[apple.app_clip].modules` is explicitly set, uses that list verbatim as an override
///   while still resolving `clip.package`'s `manifest_dir` and `has_rlib` when needed.
pub(crate) fn resolve_app_clip_crate(
    app: &AppContext,
    manifest: &NvManifest,
    clip: &AppleAppClipSection,
    target: BuildTarget,
    cli: AppFeatureSelection<'_>,
    sdk_root_opt: Option<&Path>,
    cwd: &Path,
) -> Result<ResolvedAppClipCrate, String> {
    let (eff_ndf, eff_features) = merge_app_clip_features(clip, cli);
    let features_differ =
        eff_ndf != cli.no_default_features || !same_feature_set(&eff_features, cli.features);
    let needs_metadata = clip.package.is_some() || features_differ;

    if !needs_metadata {
        let host_modules = clip
            .modules
            .as_deref()
            .map(<[String]>::to_vec)
            .unwrap_or_else(|| app.host_modules.clone());
        let module_permissions = if clip.modules.is_some() {
            crate::build::hygiene::permissions::filter_module_permissions_for_modules(
                &app.module_permissions,
                &host_modules,
            )
        } else {
            app.module_permissions.clone()
        };
        return Ok(ResolvedAppClipCrate {
            package_name: app.package_name.clone(),
            manifest_path: app.manifest_path.clone(),
            manifest_dir: app.manifest_dir.clone(),
            lib_name: app.lib_name.clone(),
            has_rlib: app.has_rlib,
            host_modules,
            module_permissions,
        });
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
    let host_modules = if let Some(explicit) = clip.modules.as_deref() {
        explicit.to_vec()
    } else {
        clip_app.apply_manifest_host_modules(manifest);
        clip_app.host_modules
    };
    let module_permissions = if clip.modules.is_some() {
        crate::build::hygiene::permissions::filter_module_permissions_for_modules(
            &clip_app.module_permissions,
            &host_modules,
        )
    } else {
        clip_app.module_permissions
    };
    Ok(ResolvedAppClipCrate {
        package_name: clip_app.package_name,
        manifest_path: clip_app.manifest_path,
        manifest_dir: clip_app.manifest_dir,
        lib_name: clip_app.lib_name,
        has_rlib: clip_app.has_rlib,
        host_modules,
        module_permissions,
    })
}

/// Resolves the effective [`ModulePermission`] slice for an iOS App Clip target directly from its
/// feature+platform-resolved [`ResolvedAppClipCrate`] (falling back to filtering `app.module_permissions`
/// against `clip_mods` only when no distinct [`ResolvedAppClipCrate`] was resolved).
pub(crate) fn effective_app_clip_module_permissions<'a>(
    app: &'a AppContext,
    clip_mods: &[String],
    clip_crate: Option<&'a ResolvedAppClipCrate>,
) -> std::borrow::Cow<'a, [ModulePermission]> {
    if let Some(cc) = clip_crate {
        return std::borrow::Cow::Borrowed(&cc.module_permissions);
    }
    std::borrow::Cow::Owned(
        crate::build::hygiene::permissions::filter_module_permissions_for_modules(
            &app.module_permissions,
            clip_mods,
        ),
    )
}

/// Resolves the `-DNV_MODULES` host module list for an App Clip target.
pub(crate) fn resolve_app_clip_host_modules(
    app: &AppContext,
    manifest: &NvManifest,
    clip: &AppleAppClipSection,
    target: BuildTarget,
    cli: AppFeatureSelection<'_>,
    sdk_root_opt: Option<&Path>,
    cwd: &Path,
) -> Result<Vec<String>, String> {
    resolve_app_clip_crate(app, manifest, clip, target, cli, sdk_root_opt, cwd)
        .map(|resolved| resolved.host_modules)
}
