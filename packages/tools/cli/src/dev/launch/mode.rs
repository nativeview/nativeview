//! `nv dev` target parsing ([`DevLaunchTarget`]) and resolution of the dev mode (desktop shell,
//! web, paired device) for the host OS.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use nativeview_cli::manifest::{AndroidShell, NvManifest};

use crate::build::android::apksim::spawn_android_apksim_detached;
use crate::build::android::bundle::build_android_apk;
use crate::build::android::run::run_android_apk;
use crate::build::apple::devicectl::launch_ios_device_app;
use crate::build::apple::ios_bundle::{build_ios_sim_app, launch_ios_sim_app};
use crate::build::apple::ios_device::{build_ios_device_app, IosDeviceBuildOptions};
use crate::build::host_cache::HostShell;
use crate::build::pipeline::{detect_linux_default_shell, resolved_out_dir, BuildTarget};
use crate::build::signing::SigningCliArgs;
use crate::build::options::AppFeatureSelection;
use crate::cargo_env::{AppContext, BuildProfile, NvSdkRoot};

use crate::dev::session::{discover_live_session, DevSessionInfo};
use crate::dev::shutdown::DevShutdownCoordinator;
use crate::dev::skia::run_desktop_shell_subprocess;
use crate::dev::tty::DevLogSink;
use crate::dev::tui::{run_tui_dev_session, TuiSessionConfig};

/// Target platform launched directly from `nv dev -t <target>` or interactive TTY shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DevLaunchTarget {
    Ios,
    IosSim,
    Android,
    AndroidSim,
    Desktop,
    Macos,
    Windows,
    Gtk,
    Qt,
    Skia,
    Tui,
    Web,
}

impl DevLaunchTarget {
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("ios") || s.eq_ignore_ascii_case("iphone") {
            Ok(Self::Ios)
        } else if s.eq_ignore_ascii_case("ios-sim")
            || s.eq_ignore_ascii_case("sim")
            || s.eq_ignore_ascii_case("simulator")
        {
            Ok(Self::IosSim)
        } else if s.eq_ignore_ascii_case("android") || s.eq_ignore_ascii_case("apk") {
            Ok(Self::Android)
        } else if s.eq_ignore_ascii_case("android-sim") || s.eq_ignore_ascii_case("apksim") {
            Ok(Self::AndroidSim)
        } else if s.eq_ignore_ascii_case("desktop") {
            Ok(Self::Desktop)
        } else if s.eq_ignore_ascii_case("macos") {
            Ok(Self::Macos)
        } else if s.eq_ignore_ascii_case("windows") {
            Ok(Self::Windows)
        } else if s.eq_ignore_ascii_case("gtk") {
            Ok(Self::Gtk)
        } else if s.eq_ignore_ascii_case("qt") {
            Ok(Self::Qt)
        } else if s.eq_ignore_ascii_case("skia") {
            Ok(Self::Skia)
        } else if s.eq_ignore_ascii_case("tui") {
            Ok(Self::Tui)
        } else if s.eq_ignore_ascii_case("web") {
            Ok(Self::Web)
        } else {
            Err(format!(
                "unknown `nv dev --target` '{raw}' (expected one of: ios, ios-sim, android, android-sim, desktop, macos, windows, gtk, qt, skia, tui, web)"
            ))
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Ios => "iPhone (ios)",
            Self::IosSim => "iOS Simulator (ios-sim)",
            Self::Android => "Android (android)",
            Self::AndroidSim => "Android apksim (android-sim)",
            Self::Desktop => "Desktop (OS-native)",
            Self::Macos => "macOS Desktop (macos)",
            Self::Windows => "Windows Desktop (windows)",
            Self::Gtk => "GTK4 Desktop (gtk)",
            Self::Qt => "Qt6 Desktop (qt)",
            Self::Skia => "Skia Desktop (skia)",
            Self::Tui => "Terminal (tui)",
            Self::Web => "Web browser (web)",
        }
    }

    pub(crate) const fn uses_pairing(self) -> bool {
        matches!(self, Self::Ios | Self::IosSim | Self::Android | Self::AndroidSim)
    }

    pub(crate) const fn is_desktop(self) -> bool {
        matches!(
            self,
            Self::Desktop
                | Self::Macos
                | Self::Windows
                | Self::Gtk
                | Self::Qt
                | Self::Skia
                | Self::Tui
        )
    }

    pub(crate) const fn explicit_desktop_shell(self) -> Option<HostShell> {
        match self {
            Self::Macos => Some(HostShell::Macos),
            Self::Windows => Some(HostShell::Windows),
            Self::Gtk => Some(HostShell::Gtk),
            Self::Qt => Some(HostShell::Qt),
            Self::Skia => Some(HostShell::Skia),
            Self::Tui => Some(HostShell::Tui),
            _ => None,
        }
    }

    /// Resolves a desktop target to a concrete [`HostShell`] for `host_os` (`Desktop` uses the
    /// manifest's `[app.shell]` override when set, else `Macos` / `Windows` / `linux_default()`).
    pub(crate) fn resolve_desktop_shell_for_os(
        self,
        host_os: &str,
        manifest: &NvManifest,
        linux_default: impl FnOnce() -> HostShell,
    ) -> Option<HostShell> {
        if let Some(explicit) = self.explicit_desktop_shell() {
            return Some(explicit);
        }
        if self == Self::Desktop {
            return Some(default_desktop_shell_for_os(host_os, manifest, linux_default));
        }
        None
    }
}

/// Resolves the host OS default desktop shell (honoring `nativeview.toml [app.shell]` if set):
/// `Macos` on macOS, `Windows` on Windows, `linux_default()` on Linux, `Skia` otherwise.
pub(crate) fn default_desktop_shell_for_os(
    host_os: &str,
    manifest: &NvManifest,
    linux_default: impl FnOnce() -> HostShell,
) -> HostShell {
    match host_os {
        "macos" => manifest
            .app
            .shell
            .macos
            .as_deref()
            .and_then(|s| HostShell::parse(s).ok())
            .filter(|s| matches!(s, HostShell::Macos | HostShell::Skia | HostShell::Tui))
            .unwrap_or(HostShell::Macos),
        "windows" => manifest
            .app
            .shell
            .windows
            .as_deref()
            .and_then(|s| HostShell::parse(s).ok())
            .filter(|s| matches!(s, HostShell::Windows | HostShell::Skia | HostShell::Tui))
            .unwrap_or(HostShell::Windows),
        "linux" => manifest
            .app
            .shell
            .linux
            .as_deref()
            .and_then(|s| HostShell::parse(s).ok())
            .filter(|s| matches!(s, HostShell::Gtk | HostShell::Qt | HostShell::Skia | HostShell::Tui))
            .unwrap_or_else(linux_default),
        _ => HostShell::Skia,
    }
}

/// Validates that `shell` can run natively on `host_os`.
pub(crate) fn validate_desktop_shell_for_host_os(
    shell: HostShell,
    host_os: &str,
) -> Result<(), String> {
    let required = match shell {
        HostShell::Macos => "macos",
        HostShell::Windows => "windows",
        HostShell::Gtk | HostShell::Qt => "linux",
        HostShell::Skia | HostShell::Tui => return Ok(()),
        HostShell::View | HostShell::Compose => {
            return Err(format!("`--shell {}` is an Android shell, not a desktop shell", shell.as_str()));
        }
    };
    if host_os != required {
        return Err(format!(
            "cannot launch desktop shell '{}' on host OS '{host_os}' (use `--shell skia`, `--shell tui`, or a native '{host_os}' shell)",
            shell.as_str()
        ));
    }
    Ok(())
}

/// Resolved `nv dev` desktop preview + optional Android shell selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResolvedDevMode {
    pub desktop_shell: Option<HostShell>,
    pub android_shell: Option<AndroidShell>,
    pub explicit_desktop: bool,
}

/// Validates `nv dev` flag combinations and resolves the active desktop preview shell (pure,
/// deterministic, and race-free).
///
/// Compatibility rules for `--companion` / `--companion-target`:
/// - Incompatible with `--no-pair` (pairing is required to emit the `nv://pair?...` URI).
/// - Suppresses compiling the default OS-native desktop host shell unless an explicit desktop
///   preview flag (`--skia`, `--shell`, or desktop `--target`) is also passed.
/// - Combining `--companion` with daemon-startup flags (`--skia`, `--shell`, `--web`,
///   `--pair-token`, explicit port/host flags, `--auto-ports`, `--watch`, `--no-mdns`) starts a
///   fresh daemon instead of reusing an existing running session.
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_dev_mode_for_os(
    skia: bool,
    shell_opt: Option<&str>,
    parsed_target: Option<DevLaunchTarget>,
    headless: bool,
    web: bool,
    pair: bool,
    no_pair: bool,
    companion: bool,
    manifest: &NvManifest,
    has_sdk_root: bool,
    host_os: &str,
    linux_default: impl FnOnce() -> HostShell,
) -> Result<ResolvedDevMode, String> {
    if no_pair && parsed_target.is_some_and(DevLaunchTarget::uses_pairing) {
        return Err(
            "`--no-pair` cannot be combined with `--target ios`, `--target ios-sim`, or `--target android`"
                .to_owned(),
        );
    }
    if no_pair && companion {
        return Err(
            "`--no-pair` cannot be combined with `--companion` or `--companion-target`".to_owned(),
        );
    }

    let mut explicit_desktop_shell: Option<HostShell> = None;
    let mut android_shell: Option<AndroidShell> = None;
    if let Some(raw_shell) = shell_opt {
        let parsed = HostShell::parse(raw_shell)?;
        if matches!(parsed_target, Some(DevLaunchTarget::Android | DevLaunchTarget::AndroidSim)) {
            match parsed {
                HostShell::View => android_shell = Some(AndroidShell::View),
                HostShell::Compose => android_shell = Some(AndroidShell::Compose),
                other => {
                    return Err(format!(
                        "`--shell {}` is not valid with `--target android`/`android-sim` (expected: view, compose)",
                        other.as_str()
                    ));
                }
            }
        } else {
            match parsed {
                HostShell::Macos
                | HostShell::Windows
                | HostShell::Gtk
                | HostShell::Qt
                | HostShell::Skia
                | HostShell::Tui => explicit_desktop_shell = Some(parsed),
                other => {
                    return Err(format!(
                        "`--shell {}` is only valid with `--target android` (expected desktop shell: macos, windows, gtk, qt, skia, tui)",
                        other.as_str()
                    ));
                }
            }
        }
    }

    let tui_requested =
        explicit_desktop_shell == Some(HostShell::Tui) || parsed_target == Some(DevLaunchTarget::Tui);
    if headless && skia {
        return Err("`--headless` cannot be combined with `--skia`".to_owned());
    }
    if headless && explicit_desktop_shell.is_some() && !tui_requested {
        return Err("`--headless` cannot be combined with `--shell`".to_owned());
    }
    if headless && parsed_target.is_some_and(DevLaunchTarget::is_desktop) && !tui_requested {
        return Err("`--headless` cannot be combined with a desktop `--target`".to_owned());
    }
    if skia
        && let Some(s) = explicit_desktop_shell
        && s != HostShell::Skia
    {
        return Err(format!(
            "`--skia` conflicts with `--shell {}` (omit `--skia` or pass `--shell skia`)",
            s.as_str()
        ));
    }
    if skia
        && let Some(t) = parsed_target
        && let Some(ts) = t.explicit_desktop_shell()
        && ts != HostShell::Skia
    {
        return Err(format!("`--skia` conflicts with `--target {}`", t.label()));
    }
    if let Some(s) = explicit_desktop_shell
        && let Some(t) = parsed_target
    {
        if !t.is_desktop() {
            return Err(format!(
                "`--shell {}` cannot be combined with `--target {}`",
                s.as_str(),
                t.label()
            ));
        }
        if let Some(ts) = t.explicit_desktop_shell()
            && ts != s
        {
            return Err(format!(
                "`--shell {}` conflicts with `--target {}`",
                s.as_str(),
                t.label()
            ));
        }
    }

    let (desktop_shell, explicit_desktop) = if headless && !tui_requested {
        (None, false)
    } else if skia {
        (Some(HostShell::Skia), true)
    } else if let Some(s) = explicit_desktop_shell {
        (Some(s), true)
    } else if let Some(t) = parsed_target {
        if let Some(s) = t.resolve_desktop_shell_for_os(host_os, manifest, linux_default) {
            (Some(s), true)
        } else {
            (None, false)
        }
    } else if web || pair || companion {
        (None, false)
    } else if has_sdk_root {
        (
            Some(default_desktop_shell_for_os(host_os, manifest, linux_default)),
            false,
        )
    } else {
        (None, false)
    };

    if let Some(shell) = desktop_shell {
        validate_desktop_shell_for_host_os(shell, host_os)?;
    }

    Ok(ResolvedDevMode {
        desktop_shell,
        android_shell,
        explicit_desktop,
    })
}
