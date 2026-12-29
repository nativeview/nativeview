//! Shared build-profile, feature-selection, wire-mode resolution, and plan preparation helpers
//! for `nv build` and `nv run`.

use std::collections::BTreeMap;
use std::path::Path;

use clap::Args;
use nativeview_cli::manifest::{
    AppPresenceConfig, LinkMode, NvManifest, SizeProfileMode, WebEngine, WireMode,
};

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
    /// Override `[build].link` (`auto`, `static`, or `dynamic`) for app-to-host linking.
    #[arg(long, value_name = "MODE")]
    pub link: Option<String>,
    /// Force the `nv-size` / `MinSizeRel` size-optimized profile on release builds.
    #[arg(long, default_value_t = false)]
    pub size_opt: bool,
    /// Mark iOS App Store Connect / TestFlight exports as internal-testing-only (`testFlightInternalTestingOnly = true`; `--target ios`).
    #[arg(long, default_value_t = false)]
    pub internal_only: bool,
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
    pub route: Option<&'a str>,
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
    dylib_path: Option<&Path>,
    manifest: &NvManifest,
    extra_args: &[String],
) -> Vec<String> {
    let mut args = Vec::new();
    if let Some(dylib) = dylib_path {
        args.push("--dylib".to_owned());
        args.push(dylib.display().to_string());
    }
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

/// Outcome of resolving `[build].link` + `--link` against target, profile, runtime sources, and
/// app `crate-type`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedLinkPolicy {
    pub mode: LinkMode,
    pub static_link: bool,
    pub warning: Option<String>,
}

/// Returns `true` when `(target, shell)` links against `nativeview::runtime` via CMake and can
/// embed a unified `staticlib` app archive (`NV_STATIC_APP=1`).
pub(crate) const fn target_shell_supports_static_link(
    target: BuildTarget,
    shell: Option<HostShell>,
) -> bool {
    match target {
        BuildTarget::IosSim | BuildTarget::Ios | BuildTarget::Android | BuildTarget::AndroidSim => true,
        BuildTarget::Macos => matches!(shell, Some(HostShell::Macos)),
        BuildTarget::Linux => matches!(shell, Some(HostShell::Gtk | HostShell::Qt)),
        BuildTarget::Windows => matches!(shell, Some(HostShell::Windows)),
        BuildTarget::Web
        | BuildTarget::WasmGuest
        | BuildTarget::WebPkg
        | BuildTarget::RnPkg
        | BuildTarget::NitroUiPkg => false,
    }
}

/// Resolves whether the app crate is statically linked with `nativeview-runtime` into a single
/// `staticlib` archive (`NV_STATIC_APP=1`), returning an optional fallback warning in `auto` mode
/// or an actionable error when explicit `static` linking cannot be satisfied.
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_link_policy(
    cli_link: Option<&str>,
    manifest_link: LinkMode,
    target: BuildTarget,
    shell: Option<HostShell>,
    release: bool,
    is_pair: bool,
    has_runtime_sources: bool,
    has_rlib: bool,
    app_package_name: &str,
    app_manifest_path: &Path,
) -> Result<ResolvedLinkPolicy, String> {
    let mode = match cli_link {
        Some(raw) => LinkMode::parse_cli(raw)?,
        None => manifest_link,
    };
    if mode == LinkMode::Dynamic {
        return Ok(ResolvedLinkPolicy { mode, static_link: false, warning: None });
    }

    let supported = target_shell_supports_static_link(target, shell);
    match mode {
        LinkMode::Dynamic => unreachable!(),
        LinkMode::Auto => {
            if !release || is_pair || !supported || !has_runtime_sources {
                return Ok(ResolvedLinkPolicy { mode, static_link: false, warning: None });
            }
            if !has_rlib {
                return Ok(ResolvedLinkPolicy {
                    mode,
                    static_link: false,
                    warning: Some(format!(
                        "package '{app_package_name}' ({}) only declares `crate-type = [\"cdylib\"]` without `\"rlib\"`; falling back to dynamic linking. Add `crate-type = [\"cdylib\", \"rlib\"]` under `[lib]` to enable unified static release linking (or pass `--link dynamic` to silence this warning).",
                        app_manifest_path.display()
                    )),
                });
            }
            Ok(ResolvedLinkPolicy { mode, static_link: true, warning: None })
        }
        LinkMode::Static => {
            if is_pair {
                return Err(
                    "--link static cannot be combined with --pair-only / --pair-uri / --pair-dev (pass --link dynamic)"
                        .to_owned(),
                );
            }
            if !supported {
                let shell_desc =
                    shell.map(|s| format!(" (shell={})", s.as_str())).unwrap_or_default();
                return Err(format!(
                    "--link static is not supported for --target {}{shell_desc} (supported: macos, ios-sim, ios, android, android-sim, linux --shell gtk|qt, windows --shell windows)",
                    target.as_str()
                ));
            }
            if !has_runtime_sources {
                return Err(
                    "--link static requires a source SDK checkout containing `packages/core/runtime/Cargo.toml` (packaged prebuilt SDKs require `--link dynamic`)"
                        .to_owned(),
                );
            }
            if !has_rlib {
                return Err(format!(
                    "--link static requires an `rlib` library target on package '{app_package_name}', but {} does not declare `\"rlib\"` under `[lib] crate-type`; update `[lib]` to `crate-type = [\"cdylib\", \"rlib\"]` or pass `--link dynamic`",
                    app_manifest_path.display()
                ));
            }
            Ok(ResolvedLinkPolicy { mode, static_link: true, warning: None })
        }
    }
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

/// Linker flag appended to `wasm32-unknown-unknown` release/size builds so `nativeview-web-pack`
/// can partition `elem[0]` indirect function-table slots during `wasm-split`.
const WASM_EMIT_RELOCS_FLAG: &str = "-C link-arg=--emit-relocs";
pub(crate) const WASM_TARGET_RUSTFLAGS_ENV: &str = "CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS";

/// Appends `flag` to an existing `RUSTFLAGS` string unless `needle` is already present.
pub(crate) fn append_wasm_rustflag(existing: Option<&str>, flag: &str, needle: &str) -> String {
    let Some(trimmed) = existing.map(str::trim).filter(|s| !s.is_empty()) else {
        return flag.to_owned();
    };
    if trimmed.contains(needle) {
        trimmed.to_owned()
    } else {
        format!("{trimmed} {flag}")
    }
}

/// Appends `-C link-arg=--emit-relocs` to an existing `RUSTFLAGS` string without duplicating it.
pub(crate) fn append_wasm_emit_relocs_flag(existing: Option<&str>) -> String {
    append_wasm_rustflag(existing, WASM_EMIT_RELOCS_FLAG, "--emit-relocs")
}

/// Builds the Cargo [`BuildArtifactSpec`] for an app's `wasm32-unknown-unknown` web `cdylib`
/// using explicit `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS` / `RUSTFLAGS` inputs.
pub(crate) fn app_wasm_spec_with_env(
    app: &AppContext,
    profile: BuildProfile,
    extra_features: &[String],
    target_rustflags: Option<&str>,
    rustflags: Option<&str>,
) -> BuildArtifactSpec {
    let mut features = vec!["web".to_owned()];
    for f in extra_features {
        if !features.iter().any(|existing| existing == f) {
            features.push(f.clone());
        }
    }
    let mut env = BTreeMap::new();
    if profile.is_release() {
        env.insert(
            WASM_TARGET_RUSTFLAGS_ENV.to_owned(),
            append_wasm_emit_relocs_flag(target_rustflags),
        );
        if let Some(rf) = rustflags.map(str::trim).filter(|s| !s.is_empty()) {
            env.insert("RUSTFLAGS".to_owned(), append_wasm_emit_relocs_flag(Some(rf)));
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
        env,
        expected_suffix: ".wasm".to_owned(),
    }
}

/// Builds the Cargo [`BuildArtifactSpec`] for an app's `wasm32-unknown-unknown` web `cdylib`.
pub(crate) fn app_wasm_spec(
    app: &AppContext,
    profile: BuildProfile,
    extra_features: &[String],
) -> BuildArtifactSpec {
    let target_rustflags = std::env::var(WASM_TARGET_RUSTFLAGS_ENV).ok();
    let rustflags = std::env::var("RUSTFLAGS").ok();
    app_wasm_spec_with_env(
        app,
        profile,
        extra_features,
        target_rustflags.as_deref(),
        rustflags.as_deref(),
    )
}

/// Resolves `AppContext`, optional `NvSdkRoot`, `NvManifest`, and `ResolvedBuildPlan` for
/// `nv build` and `nv run`, ensuring `nativeview.toml` is loaded before resolving `wire`,
/// `size_profile`, and `link` settings.
#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_build_plan(
    selector: &AppSelector,
    target_opt: Option<&str>,
    shell_opt: Option<&str>,
    web_engine_opt: Option<&str>,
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
    let manifest = app.load_manifest()?;
    let (target, shell) = resolve_target_and_shell(target_opt, shell_opt, &manifest)?;
    let web_engine = web_engine_opt.map(WebEngine::parse).transpose()?.unwrap_or(manifest.web.engine);
    let wire_enabled =
        resolve_wire_enabled(profile_cli.wire.as_deref(), manifest.build.wire, release, is_pair)?;
    let has_runtime_sources = sdk_root.as_ref().is_some_and(|sdk| {
        !sdk.is_packaged_sdk()
            && sdk.path().join("packages").join("core").join("runtime").join("Cargo.toml").is_file()
    });
    if !target.is_export_package() {
        app.apply_manifest_host_modules(&manifest);
    }
    let clip_crate = if matches!(target, BuildTarget::IosSim | BuildTarget::Ios)
        && (target == BuildTarget::Ios || app_clip)
        && let Some(clip) = manifest.apple.app_clip.as_ref()
    {
        Some(super::apple::clip::resolve_app_clip_crate(
            &app,
            &manifest,
            clip,
            target,
            AppFeatureSelection { no_default_features, features: &features },
            sdk_root_opt,
            cwd,
        )?)
    } else {
        None
    };

    let (link_has_rlib, link_pkg, link_manifest) =
        if target == BuildTarget::IosSim && app_clip
            && let Some(ref cc) = clip_crate
        {
            (cc.has_rlib, cc.package_name.as_str(), cc.manifest_path.as_path())
        } else {
            (app.has_rlib, app.package_name.as_str(), app.manifest_path.as_path())
        };
    let mut link_policy = resolve_link_policy(
        profile_cli.link.as_deref(),
        manifest.build.link,
        target,
        shell,
        release,
        is_pair,
        has_runtime_sources,
        link_has_rlib,
        link_pkg,
        link_manifest,
    )?;
    if let Some(warning) = link_policy.warning.take() {
        eprintln!("warning: {warning}");
    }
    // Physical iOS projects share static vs dynamic linking across the main app and embedded App Clip
    // target; validate the App Clip crate's `has_rlib` with the same auto-fallback / explicit-error
    // semantics whenever it builds a distinct Rust artifact.
    if target == BuildTarget::Ios
        && link_policy.static_link
        && let Some(ref cc) = clip_crate
        && let Some(clip) = manifest.apple.app_clip.as_ref()
        && super::apple::clip::app_clip_has_distinct_rust_config(
            clip,
            AppFeatureSelection { no_default_features, features: &features },
        )
        && !cc.has_rlib
    {
        let mut clip_link = resolve_link_policy(
            profile_cli.link.as_deref(),
            manifest.build.link,
            target,
            shell,
            release,
            is_pair,
            has_runtime_sources,
            cc.has_rlib,
            &cc.package_name,
            &cc.manifest_path,
        )?;
        if let Some(warning) = clip_link.warning.take() {
            eprintln!("warning: {warning}");
        }
        link_policy = clip_link;
    }
    let (profile, clip_profile) = if target == BuildTarget::Ios {
        let main_profile = resolve_build_profile(
            release,
            profile_cli.size_opt,
            manifest.build.size_profile,
            target,
            false,
        );
        let clip_prof = manifest.apple.app_clip.as_ref().map(|_| {
            resolve_build_profile(
                release,
                profile_cli.size_opt,
                manifest.build.size_profile,
                target,
                true,
            )
        });
        (main_profile, clip_prof)
    } else {
        let p = resolve_build_profile(
            release,
            profile_cli.size_opt,
            manifest.build.size_profile,
            target,
            app_clip,
        );
        let clip_prof = (target == BuildTarget::IosSim
            && app_clip
            && manifest.apple.app_clip.is_some())
        .then_some(p);
        (p, clip_prof)
    };

    if app_clip
        && target == BuildTarget::IosSim
        && let Some(ref cc) = clip_crate
    {
        app.host_modules = cc.host_modules.clone();
    }
    let out_dir =
        resolved_out_dir(&app.target_directory, &app.lib_name, target, shell, out_opt, cwd);
    let plan = ResolvedBuildPlan {
        target, shell, web_engine, out_dir, release, profile, clip_profile, wire_enabled,
        link_mode: link_policy.mode, static_link: link_policy.static_link,
        no_default_features, features, clip_crate, companion: false, dmg: false, signing,
    };
    if matches!(target, BuildTarget::Android | BuildTarget::AndroidSim) {
        manifest.resolved_android_id(&app.manifest_app_info()).map_err(|e| e.to_string())?;
    }
    Ok((app, sdk_root, manifest, plan))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn sample_web_app() -> AppContext {
        AppContext {
            manifest_path: PathBuf::from("/opt/app/Cargo.toml"),
            manifest_dir: PathBuf::from("/opt/app"),
            workspace_root: PathBuf::from("/opt/app"),
            target_directory: PathBuf::from("/opt/app/target"),
            package_id: "demo@0.1.0".into(),
            package_name: "demo".into(),
            package_version: "0.1.0".into(),
            lib_name: "demo".into(),
            has_rlib: false,
            has_web_feature: true,
            has_wasm_guest_feature: false,
            dev_features: Vec::new(), dev_feature_packages: Vec::new(),
            has_lockfile: true,
            host_modules: Vec::new(), module_permissions: Vec::new(),
            path_deps: Vec::new(), library_roots: Vec::new(),
        }
    }

    #[test]
    fn app_wasm_spec_emits_relocs_on_release_and_size_builds_without_duplication() {
        let app = sample_web_app();

        // Debug builds do not inject --emit-relocs.
        let dbg = app_wasm_spec_with_env(&app, BuildProfile::Debug, &[], None, None);
        assert!(!dbg.env.contains_key(WASM_TARGET_RUSTFLAGS_ENV));
        assert!(!dbg.env.contains_key("RUSTFLAGS"));

        // Release and NvSize builds inject `-C link-arg=--emit-relocs`.
        for profile in [BuildProfile::Release, BuildProfile::NvSize] {
            let spec = app_wasm_spec_with_env(&app, profile, &[], None, None);
            assert_eq!(
                spec.env.get(WASM_TARGET_RUSTFLAGS_ENV).map(String::as_str),
                Some("-C link-arg=--emit-relocs")
            );
            assert!(!spec.env.contains_key("RUSTFLAGS"));
        }

        // Preserves existing target/global RUSTFLAGS and never duplicates `--emit-relocs`.
        let merged = app_wasm_spec_with_env(
            &app,
            BuildProfile::Release,
            &[],
            Some("-C target-feature=+simd128"),
            Some("-C opt-level=s"),
        );
        assert_eq!(
            merged.env.get(WASM_TARGET_RUSTFLAGS_ENV).map(String::as_str),
            Some("-C target-feature=+simd128 -C link-arg=--emit-relocs")
        );
        assert_eq!(
            merged.env.get("RUSTFLAGS").map(String::as_str),
            Some("-C opt-level=s -C link-arg=--emit-relocs")
        );

        let dedup = app_wasm_spec_with_env(
            &app,
            BuildProfile::Release,
            &[],
            Some("-C target-feature=+simd128 -C link-arg=--emit-relocs"),
            Some("-Clink-arg=--emit-relocs"),
        );
        assert_eq!(
            dedup.env.get(WASM_TARGET_RUSTFLAGS_ENV).map(String::as_str),
            Some("-C target-feature=+simd128 -C link-arg=--emit-relocs")
        );
        assert_eq!(dedup.env.get("RUSTFLAGS").map(String::as_str), Some("-Clink-arg=--emit-relocs"));
    }
}
