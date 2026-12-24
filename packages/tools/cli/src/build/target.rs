//! Target resolution, CLI build/run options, output paths, and Cargo artifact specs for `nv build`/`nv run`.

use std::env;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{AndroidShell, LinkMode, NvManifest, WebEngine};

use super::apple::ios_device::{
    resolve_asc_auth_from, validate_build_number, AscAuthKey, IosExportMethod,
};
use super::host_cache::HostShell;
use super::options::{AppFeatureSelection, BuildProfileCliArgs};
use super::signing::{EnvLookup, OsEnv, SigningCliArgs};
use crate::cargo_env::{absolutize_path_from, host_target_triple, BuildProfile};

pub(crate) const WASM_TARGET: &str = "wasm32-unknown-unknown";

/// First-class `nv build` / `nv run` target platforms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuildTarget {
    Macos,
    Linux,
    Windows,
    Web,
    WasmGuest,
    IosSim,
    Ios,
    Android,
    AndroidSim,
    WebPkg,
    RnPkg,
    NitroUiPkg,
}

impl BuildTarget {
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        const TARGETS: &[(&str, BuildTarget)] = &[
            ("macos", BuildTarget::Macos),
            ("linux", BuildTarget::Linux),
            ("windows", BuildTarget::Windows),
            ("web", BuildTarget::Web),
            ("wasm-guest", BuildTarget::WasmGuest),
            ("ios-sim", BuildTarget::IosSim),
            ("ios", BuildTarget::Ios),
            ("android", BuildTarget::Android),
            ("android-sim", BuildTarget::AndroidSim),
            ("web-pkg", BuildTarget::WebPkg),
            ("rn-pkg", BuildTarget::RnPkg),
            ("nitro-ui-pkg", BuildTarget::NitroUiPkg),
        ];
        let trimmed = raw.trim();
        TARGETS
            .iter()
            .find_map(|(name, target)| trimmed.eq_ignore_ascii_case(name).then_some(*target))
            .ok_or_else(|| {
                format!(
                    "unknown --target '{trimmed}' (expected one of: macos, linux, windows, web, wasm-guest, ios-sim, ios, android, android-sim, web-pkg, rn-pkg, nitro-ui-pkg)"
                )
            })
    }

    pub(crate) const fn is_export_package(self) -> bool {
        matches!(self, Self::WebPkg | Self::RnPkg | Self::NitroUiPkg)
    }

    pub(crate) fn host_default() -> Result<Self, String> {
        match env::consts::OS {
            "macos" => Ok(Self::Macos),
            "linux" => Ok(Self::Linux),
            "windows" => Ok(Self::Windows),
            other => Err(format!(
                "unsupported host OS '{other}' for default target; pass --target <macos|linux|windows|web>"
            )),
        }
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Macos => "macos",
            Self::Linux => "linux",
            Self::Windows => "windows",
            Self::Web => "web",
            Self::WasmGuest => "wasm-guest",
            Self::IosSim => "ios-sim",
            Self::Ios => "ios",
            Self::Android => "android",
            Self::AndroidSim => "android-sim",
            Self::WebPkg => "web-pkg",
            Self::RnPkg => "rn-pkg",
            Self::NitroUiPkg => "nitro-ui-pkg",
        }
    }
}

/// CLI options for `nv build`.
#[derive(Debug, Default, Clone)]
pub(crate) struct AppBuildOptions {
    pub app_path: Option<PathBuf>,
    pub package: Option<String>,
    pub target: Option<String>,
    pub shell: Option<String>,
    pub web_engine: Option<String>,
    pub kit: Option<String>,
    pub platforms: Option<String>,
    pub release: bool,
    pub out: Option<PathBuf>,
    pub sdk_root: Option<PathBuf>,
    pub team: Option<String>,
    pub pair_only: bool,
    pub xcode_only: bool,
    pub open: bool,
    pub dmg: bool,
    pub dry_run: bool,
    pub companion: bool,
    pub app_clip: bool,
    pub build_number: Option<String>,
    pub archive: bool,
    pub export: Option<String>,
    pub upload: bool,
    pub submit: bool,
    pub asc_key_path: Option<PathBuf>,
    pub asc_key_id: Option<String>,
    pub asc_issuer_id: Option<String>,
    pub profile_args: BuildProfileCliArgs,
    pub signing: SigningCliArgs,
}

/// CLI options for `nv run`.
#[derive(Debug, Default, Clone)]
pub(crate) struct AppRunOptions {
    pub app_path: Option<PathBuf>,
    pub package: Option<String>,
    pub target: Option<String>,
    pub shell: Option<String>,
    pub release: bool,
    pub sdk_root: Option<PathBuf>,
    pub http_port: u16,
    pub direct: bool,
    pub device: Option<String>,
    pub team: Option<String>,
    pub headless: bool,
    pub pair_only: bool,
    pub pair_uri: Option<String>,
    pub pair_dev: bool,
    pub app_clip: bool,
    pub clip_url: Option<String>,
    pub dry_run: bool,
    pub shell_args: Vec<String>,
    pub profile_args: BuildProfileCliArgs,
    pub signing: SigningCliArgs,
}

/// Resolved target + shell + output directory for a build or run invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedBuildPlan {
    pub target: BuildTarget,
    pub shell: Option<HostShell>,
    pub web_engine: WebEngine,
    pub out_dir: PathBuf,
    pub release: bool,
    pub profile: BuildProfile,
    pub clip_profile: Option<BuildProfile>,
    pub wire_enabled: bool,
    pub link_mode: LinkMode,
    pub static_link: bool,
    pub no_default_features: bool,
    pub features: Vec<String>,
    pub clip_crate: Option<super::apple::clip::ResolvedAppClipCrate>,
    pub companion: bool,
    pub dmg: bool,
    pub signing: SigningCliArgs,
}

impl ResolvedBuildPlan {
    pub(crate) fn feature_selection(&self) -> AppFeatureSelection<'_> {
        AppFeatureSelection {
            no_default_features: self.no_default_features,
            features: &self.features,
        }
    }
}

/// Concrete artifacts emitted by a live `nv build`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BuiltAppArtifact {
    MacosApp {
        app_bundle: PathBuf,
        executable: PathBuf,
        dylib: Option<PathBuf>,
        bundle_id: String,
        dmg_path: Option<PathBuf>,
    },
    IosSimApp {
        app_bundle: PathBuf,
        executable: PathBuf,
        dylib: Option<PathBuf>,
        bundle_id: String,
    },
    IosDeviceApp {
        xcodeproj_dir: PathBuf,
        app_bundle: Option<PathBuf>,
        archive_path: Option<PathBuf>,
        export_dir: Option<PathBuf>,
        ipa_path: Option<PathBuf>,
        uploaded: bool,
        submission_id: Option<String>,
        framework_dir: Option<PathBuf>,
        bundle_id: String,
        team_id: Option<String>,
    },
    DesktopStaged { shell_binary: PathBuf, app_dylib: Option<PathBuf>, shell: HostShell },
    WebBundle { pwa_dir: PathBuf, extension_dir: Option<PathBuf> },
    WasmGuest {
        wasm_path: PathBuf,
        brotli_path: Option<PathBuf>,
        meta_path: PathBuf,
        sha256: String,
        size_bytes: u64,
        brotli_size_bytes: Option<u64>,
        optimized: bool,
    },
    AndroidApk { apk_path: PathBuf, app_id: String, shell: AndroidShell },
    CompanionPackage {
        target: BuildTarget,
        primary_artifact: PathBuf,
        secondary_artifacts: Vec<PathBuf>,
        signed: bool,
        signing_summary: String,
    },
}

pub(crate) fn filter_platform_for_target(target: BuildTarget) -> Option<&'static str> {
    match target {
        BuildTarget::Web | BuildTarget::WasmGuest | BuildTarget::WebPkg => Some(WASM_TARGET),
        BuildTarget::Macos => {
            if env::consts::OS == "macos" { host_target_triple() } else { Some("aarch64-apple-darwin") }
        }
        BuildTarget::Linux => {
            if env::consts::OS == "linux" { host_target_triple() } else { Some("x86_64-unknown-linux-gnu") }
        }
        BuildTarget::Windows => {
            if env::consts::OS == "windows" { host_target_triple() } else { Some("x86_64-pc-windows-msvc") }
        }
        BuildTarget::IosSim => Some("aarch64-apple-ios-sim"),
        BuildTarget::Ios => Some("aarch64-apple-ios"),
        BuildTarget::Android | BuildTarget::AndroidSim => Some("aarch64-linux-android"),
        BuildTarget::RnPkg | BuildTarget::NitroUiPkg => None,
    }
}

use nativeview_abi::num::starts_with_ignore_ascii_case;

fn classify_linux_de_token(raw: &str) -> Option<HostShell> {
    let token = raw.trim();
    if token.is_empty() {
        return None;
    }
    const QT_EXACT: &[&str] = &["kde", "plasma", "plasma5", "plasma6", "lxqt", "trinity"];
    if QT_EXACT.iter().any(|k| token.eq_ignore_ascii_case(k))
        || starts_with_ignore_ascii_case(token, "plasma")
        || starts_with_ignore_ascii_case(token, "kde")
    {
        return Some(HostShell::Qt);
    }
    const GTK_EXACT: &[&str] = &[
        "gnome",
        "ubuntu",
        "cinnamon",
        "x-cinnamon",
        "mate",
        "xfce",
        "xfce4",
        "pantheon",
        "budgie",
        "budgie-desktop",
        "unity",
        "lxde",
    ];
    if GTK_EXACT.iter().any(|k| token.eq_ignore_ascii_case(k))
        || starts_with_ignore_ascii_case(token, "gnome-")
    {
        return Some(HostShell::Gtk);
    }
    None
}

/// Pure, race-free Linux desktop-environment default shell detection:
/// parses colon-separated `XDG_CURRENT_DESKTOP` tokens left-to-right, then falls back to
/// `DESKTOP_SESSION` (stripping any leading path via `rsplit('/').next()`).
/// Maps Qt DEs (`kde`/`plasma*`/`lxqt`/`trinity`) -> [`HostShell::Qt`], GTK DEs
/// (`gnome*`/`ubuntu`/`cinnamon`/`mate`/`xfce*`/`pantheon`/`budgie*`/`unity`/`lxde`) ->
/// [`HostShell::Gtk`], and all others (Hyprland, sway, i3, headless CI, SSH, unknown) ->
/// [`HostShell::Skia`].
pub(crate) fn detect_linux_default_shell_from(
    xdg_current_desktop: Option<&str>,
    desktop_session: Option<&str>,
) -> HostShell {
    if let Some(xdg) = xdg_current_desktop {
        for token in xdg.split(':') {
            if let Some(shell) = classify_linux_de_token(token) {
                return shell;
            }
        }
    }
    if let Some(session) = desktop_session {
        let leaf = session.rsplit('/').next().unwrap_or(session);
        if let Some(shell) = classify_linux_de_token(leaf) {
            return shell;
        }
    }
    HostShell::Skia
}

/// Lazily reads `XDG_CURRENT_DESKTOP` and `DESKTOP_SESSION` to select the default Linux shell.
pub(crate) fn detect_linux_default_shell() -> HostShell {
    let xdg = env::var("XDG_CURRENT_DESKTOP").ok();
    let session = env::var("DESKTOP_SESSION").ok();
    detect_linux_default_shell_from(xdg.as_deref(), session.as_deref())
}

/// Resolves the target shell (explicit CLI `--shell` > `nativeview.toml [app.shell]` > OS/DE default)
/// and validates target/shell compatibility.
pub(crate) fn resolve_target_and_shell(
    target_opt: Option<&str>,
    shell_opt: Option<&str>,
    manifest: &NvManifest,
) -> Result<(BuildTarget, Option<HostShell>), String> {
    resolve_target_and_shell_with_linux_default(
        target_opt,
        shell_opt,
        manifest,
        detect_linux_default_shell,
    )
}

pub(crate) fn resolve_target_and_shell_with_linux_default(
    target_opt: Option<&str>,
    shell_opt: Option<&str>,
    manifest: &NvManifest,
    linux_default: impl FnOnce() -> HostShell,
) -> Result<(BuildTarget, Option<HostShell>), String> {
    let target = match target_opt {
        Some(raw) => BuildTarget::parse(raw)?,
        None => BuildTarget::host_default()?,
    };
    let explicit_shell = shell_opt.map(HostShell::parse).transpose()?;

    fn select(
        target: BuildTarget,
        explicit_shell: Option<HostShell>,
        manifest_default: Option<HostShell>,
        fallback: impl FnOnce() -> HostShell,
        allowed: &[HostShell],
        expected: &str,
    ) -> Result<HostShell, String> {
        let chosen = explicit_shell.or(manifest_default).unwrap_or_else(fallback);
        if !allowed.contains(&chosen) {
            return Err(format!(
                "--shell '{}' is not valid for --target {} (expected: {expected})",
                chosen.as_str(),
                target.as_str()
            ));
        }
        Ok(chosen)
    }

    let shell = match target {
        BuildTarget::Macos => Some(select(
            target,
            explicit_shell,
            manifest.app.shell.macos.as_deref().map(HostShell::parse).transpose()?,
            || HostShell::Macos,
            &[HostShell::Macos, HostShell::Skia, HostShell::Tui],
            "macos, skia, tui",
        )?),
        BuildTarget::Linux => Some(select(
            target,
            explicit_shell,
            manifest.app.shell.linux.as_deref().map(HostShell::parse).transpose()?,
            linux_default,
            &[HostShell::Gtk, HostShell::Qt, HostShell::Skia, HostShell::Tui],
            "gtk, qt, skia, tui",
        )?),
        BuildTarget::Windows => Some(select(
            target,
            explicit_shell,
            manifest.app.shell.windows.as_deref().map(HostShell::parse).transpose()?,
            || HostShell::Windows,
            &[HostShell::Windows, HostShell::Skia, HostShell::Tui],
            "windows, skia, tui",
        )?),
        BuildTarget::Android | BuildTarget::AndroidSim => Some(select(
            target,
            explicit_shell,
            manifest.app.shell.android.map(|s| match s {
                AndroidShell::View => HostShell::View,
                AndroidShell::Compose => HostShell::Compose,
            }),
            || HostShell::View,
            &[HostShell::View, HostShell::Compose],
            "view, compose",
        )?),
        BuildTarget::Web
        | BuildTarget::WasmGuest
        | BuildTarget::IosSim
        | BuildTarget::Ios
        | BuildTarget::WebPkg
        | BuildTarget::RnPkg
        | BuildTarget::NitroUiPkg => {
            if let Some(s) = explicit_shell {
                return Err(format!(
                    "--shell '{}' is not applicable for --target {}",
                    s.as_str(),
                    target.as_str()
                ));
            }
            None
        }
    };
    Ok((target, shell))
}

/// Computes the per-app output directory (`--out` or `<target_dir>/nv-{apps,packages}/<lib_name>/<seg>/`).
pub(crate) fn resolved_out_dir(
    target_dir: &Path,
    lib_name: &str,
    target: BuildTarget,
    shell: Option<HostShell>,
    out_override: Option<&Path>,
    cwd: &Path,
) -> PathBuf {
    if let Some(custom) = out_override {
        return absolutize_path_from(custom, cwd);
    }
    let root = if target.is_export_package() { "nv-packages" } else { "nv-apps" };
    let seg = match shell {
        Some(s) => format!("{}-{}", target.as_str(), s.as_str()),
        None => target.as_str().to_owned(),
    };
    target_dir.join(root).join(lib_name).join(seg)
}

/// Validated Apple build-number and iOS archive/export/upload/ASC options returned by
/// [`validate_build_target_flags`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ValidatedIosBuildFlags {
    pub build_number: Option<String>,
    pub archive: bool,
    pub export_method: Option<IosExportMethod>,
    pub upload: bool,
    pub submit: bool,
    pub asc_auth: Option<AscAuthKey>,
}

pub(crate) fn validate_build_target_flags(
    target: BuildTarget,
    opts: &AppBuildOptions,
) -> Result<ValidatedIosBuildFlags, String> {
    validate_build_target_flags_with_env(target, opts, &OsEnv)
}

pub(crate) fn validate_build_target_flags_with_env(
    target: BuildTarget,
    opts: &AppBuildOptions,
    env: &dyn EnvLookup,
) -> Result<ValidatedIosBuildFlags, String> {
    if opts.platforms.is_some() {
        return Err(format!(
            "--platforms is only supported with --target rn-pkg or --target nitro-ui-pkg (got --target {})",
            target.as_str()
        ));
    }
    if opts.web_engine.is_some() && target != BuildTarget::Web {
        return Err(format!(
            "--web-engine is only supported with --target web (got --target {})",
            target.as_str()
        ));
    }
    if (opts.xcode_only || opts.open) && target != BuildTarget::Ios {
        return Err(format!(
            "--xcode-only and --open are only supported with --target ios (got --target {})",
            target.as_str()
        ));
    }
    if opts.team.is_some()
        && !matches!(target, BuildTarget::Ios | BuildTarget::Macos | BuildTarget::IosSim)
    {
        return Err(format!(
            "--team is only supported with Apple targets ios, ios-sim, or macos (got --target {})",
            target.as_str()
        ));
    }
    if opts.pair_only
        && !matches!(target, BuildTarget::Ios | BuildTarget::IosSim | BuildTarget::Android | BuildTarget::AndroidSim)
    {
        return Err(format!(
            "--pair-only is only supported with --target ios, --target ios-sim, --target android, or --target android-sim (got --target {})",
            target.as_str()
        ));
    }
    if opts.dmg && target != BuildTarget::Macos {
        return Err(format!(
            "--dmg is only supported with --target macos (got --target {})",
            target.as_str()
        ));
    }
    if opts.app_clip && !matches!(target, BuildTarget::Ios | BuildTarget::IosSim) {
        return Err(format!(
            "--app-clip is only supported with --target ios or --target ios-sim (got --target {})",
            target.as_str()
        ));
    }
    let build_number = match opts.build_number.as_deref() {
        Some(raw) => {
            if !matches!(target, BuildTarget::Ios | BuildTarget::IosSim | BuildTarget::Macos) {
                return Err(format!(
                    "--build-number is only supported with Apple targets ios, ios-sim, or macos (got --target {})",
                    target.as_str()
                ));
            }
            Some(validate_build_number(raw)?)
        }
        None => None,
    };

    let has_asc_cli = opts.asc_key_path.is_some()
        || opts.asc_key_id.is_some()
        || opts.asc_issuer_id.is_some();
    let has_ios_release_flag =
        opts.archive || opts.export.is_some() || opts.upload || opts.submit || has_asc_cli;
    if has_ios_release_flag && target != BuildTarget::Ios {
        return Err(format!(
            "--archive, --export, --upload, --submit, and --asc-* are only supported with --target ios (got --target {})",
            target.as_str()
        ));
    }
    if opts.xcode_only && (opts.archive || opts.export.is_some() || opts.upload || opts.submit) {
        return Err(
            "--xcode-only cannot be combined with --archive, --export, --upload, or --submit"
                .to_owned(),
        );
    }

    let effective_upload = opts.upload || opts.submit;
    let parsed_export = match opts.export.as_deref() {
        Some(raw) => {
            let method = IosExportMethod::parse(raw)?;
            if effective_upload && method != IosExportMethod::AppStoreConnect {
                let flag = if opts.submit { "--submit" } else { "--upload" };
                return Err(format!(
                    "{flag} requires --export app-store-connect (cannot be combined with --export '{}')",
                    method.as_str()
                ));
            }
            Some(method)
        }
        None if effective_upload => Some(IosExportMethod::AppStoreConnect),
        None => None,
    };
    let archive = opts.archive || parsed_export.is_some() || effective_upload;

    let asc_auth = if target == BuildTarget::Ios {
        resolve_asc_auth_from(
            opts.asc_key_path.as_deref(),
            opts.asc_key_id.as_deref(),
            opts.asc_issuer_id.as_deref(),
            env,
        )?
    } else {
        None
    };

    if opts.submit && asc_auth.is_none() {
        return Err(
            "--submit requires App Store Connect API credentials (--asc-key-path, --asc-key-id, --asc-issuer-id or NV_ASC_* / APP_STORE_CONNECT_* env vars)"
                .to_owned(),
        );
    }

    Ok(ValidatedIosBuildFlags {
        build_number,
        archive,
        export_method: parsed_export,
        upload: effective_upload,
        submit: opts.submit,
        asc_auth,
    })
}

pub(crate) fn validate_run_target_flags(
    target: BuildTarget,
    opts: &AppRunOptions,
) -> Result<(), String> {
    if target.is_export_package() {
        return Err(format!(
            "--target {} builds an embeddable package and cannot be launched with `nv run`; use `nv build --target {}`",
            target.as_str(),
            target.as_str()
        ));
    }
    if target == BuildTarget::WasmGuest {
        return Err(
            "--target wasm-guest builds a Companion guest .wasm module and cannot be launched directly with `nv run`; use `nv build --target wasm-guest`"
                .to_owned(),
        );
    }
    if opts.device.is_some()
        && !matches!(target, BuildTarget::IosSim | BuildTarget::Ios | BuildTarget::Android | BuildTarget::AndroidSim)
    {
        return Err(format!(
            "--device is only supported with --target ios, --target ios-sim, --target android, or --target android-sim (got --target {})",
            target.as_str()
        ));
    }
    if (opts.app_clip || opts.clip_url.is_some())
        && !matches!(target, BuildTarget::IosSim | BuildTarget::Ios)
    {
        return Err(format!(
            "--app-clip and --clip-url are only supported with --target ios or --target ios-sim (got --target {})",
            target.as_str()
        ));
    }
    if opts.team.is_some()
        && !matches!(target, BuildTarget::Ios | BuildTarget::Macos | BuildTarget::IosSim)
    {
        return Err(format!(
            "--team is only supported with Apple targets ios, ios-sim, or macos (got --target {})",
            target.as_str()
        ));
    }
    if opts.headless && !matches!(target, BuildTarget::IosSim | BuildTarget::AndroidSim) {
        return Err(format!(
            "--headless is only supported with --target ios-sim or --target android-sim (got --target {})",
            target.as_str()
        ));
    }
    if !matches!(target, BuildTarget::IosSim | BuildTarget::Ios | BuildTarget::Android | BuildTarget::AndroidSim)
        && (opts.pair_only || opts.pair_uri.is_some() || opts.pair_dev)
    {
        return Err(format!(
            "--pair-only, --pair-uri, and --pair-dev are only supported with --target ios, --target ios-sim, --target android, or --target android-sim (got --target {})",
            target.as_str()
        ));
    }
    Ok(())
}

pub(crate) fn ensure_matching_host_os(target: BuildTarget) -> Result<(), String> {
    let required = match target {
        BuildTarget::Macos | BuildTarget::IosSim | BuildTarget::Ios => "macos",
        BuildTarget::Linux => "linux",
        BuildTarget::Windows => "windows",
        _ => return Ok(()),
    };
    if env::consts::OS != required {
        return Err(format!(
            "cannot build native --target {} on host OS '{}' (use --dry-run to inspect the plan)",
            target.as_str(),
            env::consts::OS
        ));
    }
    Ok(())
}

/// Formats the post-build artifact summary for non-export app targets.
pub(crate) fn format_built_app_summary(built: &BuiltAppArtifact) -> String {
    let mut summary = String::from("==> Build complete:\n");
    match built {
        BuiltAppArtifact::MacosApp { app_bundle, executable, dylib, bundle_id, dmg_path } => {
            summary.push_str(&format!(
                "    bundle:    {}\n    bundle_id: {bundle_id}\n    binary:    {}\n",
                app_bundle.display(),
                executable.display(),
            ));
            if let Some(d) = dylib {
                summary.push_str(&format!("    dylib:     {}\n", d.display()));
            } else {
                summary.push_str("    link:      static (embedded in binary)\n");
            }
            if let Some(dmg) = dmg_path {
                summary.push_str(&format!("    dmg:       {}\n", dmg.display()));
            }
        }
        BuiltAppArtifact::IosSimApp { app_bundle, executable, dylib, bundle_id } => {
            summary.push_str(&format!(
                "    bundle:    {}\n    bundle_id: {bundle_id}\n    binary:    {}\n",
                app_bundle.display(),
                executable.display(),
            ));
            if let Some(d) = dylib {
                summary.push_str(&format!("    dylib:     {}\n", d.display()));
            }
        }
        BuiltAppArtifact::IosDeviceApp {
            xcodeproj_dir,
            app_bundle,
            archive_path,
            export_dir,
            ipa_path,
            uploaded,
            submission_id,
            framework_dir,
            bundle_id,
            team_id,
        } => {
            summary.push_str(&format!(
                "    xcodeproj: {}\n    bundle_id: {bundle_id}\n",
                xcodeproj_dir.display(),
            ));
            if let Some(t) = team_id {
                summary.push_str(&format!("    team_id:   {t}\n"));
            }
            if let Some(fw) = framework_dir {
                summary.push_str(&format!("    framework: {}\n", fw.display()));
            }
            if let Some(b) = app_bundle {
                summary.push_str(&format!("    bundle:    {}\n", b.display()));
            }
            if let Some(arch) = archive_path {
                summary.push_str(&format!("    archive:   {}\n", arch.display()));
            }
            if let Some(exp) = export_dir {
                summary.push_str(&format!("    export:    {}\n", exp.display()));
            }
            if let Some(ipa) = ipa_path {
                summary.push_str(&format!("    ipa:       {}\n", ipa.display()));
            }
            if *uploaded {
                summary.push_str("    upload:    App Store Connect (uploaded)\n");
            }
            if let Some(sub_id) = submission_id {
                summary.push_str(&format!(
                    "    submit:    App Store Review (submission {sub_id})\n"
                ));
            }
        }
        BuiltAppArtifact::DesktopStaged { shell_binary, app_dylib, .. } => {
            summary.push_str(&format!("    shell: {}\n", shell_binary.display()));
            if let Some(d) = app_dylib {
                summary.push_str(&format!("    dylib: {}\n", d.display()));
            } else {
                summary.push_str("    link:  static (embedded in shell)\n");
            }
        }
        BuiltAppArtifact::WebBundle { pwa_dir, extension_dir } => {
            summary.push_str(&format!("    pwa: {}\n", pwa_dir.display()));
            if let Some(ext) = extension_dir {
                summary.push_str(&format!("    ext: {}\n", ext.display()));
            }
        }
        BuiltAppArtifact::WasmGuest {
            wasm_path,
            brotli_path,
            meta_path,
            sha256,
            size_bytes,
            brotli_size_bytes,
            optimized,
        } => {
            summary.push_str(&format!(
                "    wasm:      {} ({size_bytes} B, optimized={optimized})\n    sha256:    {sha256}\n",
                wasm_path.display(),
            ));
            if let (Some(br), Some(br_bytes)) = (brotli_path, brotli_size_bytes) {
                summary.push_str(&format!("    brotli:    {} ({br_bytes} B)\n", br.display()));
            }
            summary.push_str(&format!("    metadata:  {}\n", meta_path.display()));
        }
        BuiltAppArtifact::AndroidApk { apk_path, app_id, shell } => {
            summary.push_str(&format!(
                "    apk:    {}\n    app_id: {app_id}\n    shell:  {}\n",
                apk_path.display(),
                shell.as_str(),
            ));
        }
        BuiltAppArtifact::CompanionPackage {
            target,
            primary_artifact,
            secondary_artifacts,
            signed,
            signing_summary,
        } => {
            summary.push_str(&format!(
                "    target:   {} (companion)\n    artifact: {}\n    signed:   {signed} ({signing_summary})\n",
                target.as_str(),
                primary_artifact.display(),
            ));
            for extra in secondary_artifacts {
                summary.push_str(&format!("    extra:    {}\n", extra.display()));
            }
        }
    }
    summary
}
