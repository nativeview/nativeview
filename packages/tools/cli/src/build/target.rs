//! Target resolution, CLI build/run options, output paths, and Cargo artifact specs for `nv build`/`nv run`.

use std::collections::BTreeMap;
use std::env;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{AndroidShell, NvManifest};

use super::host_cache::HostShell;
use super::signing::SigningCliArgs;
use crate::cargo_env::{
    absolutize_path_from, host_target_triple, AppContext, ArtifactKind, BuildArtifactSpec,
};

pub(crate) const WASM_TARGET: &str = "wasm32-unknown-unknown";

/// First-class `nv build` / `nv run` target platforms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuildTarget {
    Macos,
    Linux,
    Windows,
    Web,
    IosSim,
    Ios,
    Android,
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
            ("ios-sim", BuildTarget::IosSim),
            ("ios", BuildTarget::Ios),
            ("android", BuildTarget::Android),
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
                    "unknown --target '{trimmed}' (expected one of: macos, linux, windows, web, ios-sim, ios, android, web-pkg, rn-pkg, nitro-ui-pkg)"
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
            Self::IosSim => "ios-sim",
            Self::Ios => "ios",
            Self::Android => "android",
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
    pub kit: Option<String>,
    pub platforms: Option<String>,
    pub release: bool,
    pub out: Option<PathBuf>,
    pub sdk_root: Option<PathBuf>,
    pub team: Option<String>,
    pub pair_only: bool,
    pub xcode_only: bool,
    pub open: bool,
    pub dry_run: bool,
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
    pub dry_run: bool,
    pub shell_args: Vec<String>,
    pub signing: SigningCliArgs,
}

/// Resolved target + shell + output directory for a build or run invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedBuildPlan {
    pub target: BuildTarget,
    pub shell: Option<HostShell>,
    pub out_dir: PathBuf,
    pub release: bool,
    pub signing: SigningCliArgs,
}

/// Concrete artifacts emitted by a live `nv build`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BuiltAppArtifact {
    MacosApp { app_bundle: PathBuf, executable: PathBuf, dylib: PathBuf, bundle_id: String },
    IosSimApp {
        app_bundle: PathBuf,
        executable: PathBuf,
        dylib: Option<PathBuf>,
        bundle_id: String,
    },
    IosDeviceApp {
        xcodeproj_dir: PathBuf,
        app_bundle: Option<PathBuf>,
        framework_dir: Option<PathBuf>,
        bundle_id: String,
        team_id: Option<String>,
    },
    DesktopStaged { shell_binary: PathBuf, app_dylib: PathBuf, shell: HostShell },
    WebBundle { pwa_dir: PathBuf, extension_dir: Option<PathBuf> },
    AndroidApk { apk_path: PathBuf, app_id: String, shell: AndroidShell },
}

pub(crate) fn filter_platform_for_target(target: BuildTarget) -> Option<&'static str> {
    match target {
        BuildTarget::Web | BuildTarget::WebPkg => Some(WASM_TARGET),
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
        BuildTarget::Android => Some("aarch64-linux-android"),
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
        BuildTarget::Android => Some(select(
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

pub(crate) fn app_cdylib_spec(app: &AppContext, release: bool, suffix: &str) -> BuildArtifactSpec {
    BuildArtifactSpec {
        manifest_path: Some(app.manifest_path.clone()),
        working_dir: app.manifest_dir.clone(),
        package: app.package_name.clone(),
        package_id: app.package_id.clone(),
        artifact_name: app.lib_name.clone(),
        kind: ArtifactKind::Cdylib,
        crate_type_override: None,
        target_triple: None,
        no_default_features: false,
        features: Vec::new(),
        release,
        locked: app.has_lockfile,
        target_dir: Some(app.target_directory.clone()),
        env: BTreeMap::new(),
        expected_suffix: suffix.to_owned(),
    }
}

pub(crate) fn app_wasm_spec(app: &AppContext, release: bool) -> BuildArtifactSpec {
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
        features: vec!["web".to_owned()],
        release,
        locked: app.has_lockfile,
        target_dir: Some(app.target_directory.clone()),
        env: BTreeMap::new(),
        expected_suffix: ".wasm".to_owned(),
    }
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
        BuiltAppArtifact::MacosApp { app_bundle, executable, dylib, bundle_id } => {
            summary.push_str(&format!(
                "    bundle:    {}\n    bundle_id: {bundle_id}\n    binary:    {}\n    dylib:     {}\n",
                app_bundle.display(),
                executable.display(),
                dylib.display(),
            ));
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
        }
        BuiltAppArtifact::DesktopStaged { shell_binary, app_dylib, .. } => {
            summary.push_str(&format!(
                "    shell: {}\n    dylib: {}\n",
                shell_binary.display(),
                app_dylib.display(),
            ));
        }
        BuiltAppArtifact::WebBundle { pwa_dir, extension_dir } => {
            summary.push_str(&format!("    pwa: {}\n", pwa_dir.display()));
            if let Some(ext) = extension_dir {
                summary.push_str(&format!("    ext: {}\n", ext.display()));
            }
        }
        BuiltAppArtifact::AndroidApk { apk_path, app_id, shell } => {
            summary.push_str(&format!(
                "    apk:    {}\n    app_id: {app_id}\n    shell:  {}\n",
                apk_path.display(),
                shell.as_str(),
            ));
        }
    }
    summary
}
