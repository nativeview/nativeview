//! Desktop host shell (`nv_macos_shell`, `nv_windows_shell`, `nv_gtk_shell`, `nv_qt_shell`,
//! and `nativeview-skia-shell`) subprocess launch, `NvSdkRoot` binary resolution, `NvManifest`
//! args, cached macOS `.app` TCC wrapping, and RAII child cleanup for `nv dev`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;

use crossbeam_channel::Receiver;
use nativeview_cli::manifest::NvManifest;

use crate::build::apple::macos_bundle::{macos_bundle_id, package_or_reuse_macos_dev_bundle};
use crate::build::host_cache::{ensure_host_shell, HostShell};
use crate::build::pipeline::append_manifest_shell_args;
use crate::cargo_env::{AppContext, NvSdkRoot};

/// How `nv dev` executes a desktop preview host shell for the active app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SkiaLaunchMode {
    /// Launch the host shell binary directly with `--dylib` + `--ws` + manifest flags.
    Direct,
    /// Assemble (or reuse cached) a signed Mach-O macOS `.app` bundle under
    /// `<target_dir>/nv-dev/bundles/` (isolated from `nv build`'s `nv-apps/`) for TCC usage
    /// descriptions, entitlements, or non-standard `LSUIElement` presence, then exec
    /// `Contents/MacOS/<Executable>` directly (retaining `ChildProcessGuard` PID/stdio control)
    /// with explicit `--dylib <live_target_dylib>` and `--ws <ws_url>`.
    MacosAppBundle {
        out_dir: PathBuf,
        bundle_id: String,
    },
}

/// Deterministic launch plan computed for `nv dev` desktop preview (unit-testable without spawning).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SkiaDevLaunchPlan {
    pub mode: SkiaLaunchMode,
    pub args: Vec<OsString>,
}

pub(crate) fn wait_for_skia_launch_ready(
    initial_ok: bool,
    ready_rx: &Receiver<()>,
) -> Result<(), &'static str> {
    if initial_ok {
        return Ok(());
    }
    ready_rx
        .recv()
        .map_err(|_| "watch loop terminated before first successful rebuild")
}

pub(crate) fn resolve_explicit_skia_shell_bin(
    explicit: &std::ffi::OsStr,
) -> Result<PathBuf, String> {
    let p = PathBuf::from(explicit);
    if !p.as_os_str().is_empty() && p.is_file() {
        Ok(p)
    } else {
        Err(format!(
            "NV_SKIA_SHELL_BIN='{}' does not exist or is not a regular file",
            p.display()
        ))
    }
}

fn resolve_desktop_shell_binary(
    sdk_root: &NvSdkRoot,
    target_dir: &Path,
    shell: HostShell,
    host_modules: &[String],
) -> Result<PathBuf, String> {
    if shell == HostShell::Skia {
        if let Some(explicit) = std::env::var_os("NV_SKIA_SHELL_BIN") {
            return resolve_explicit_skia_shell_bin(&explicit);
        }
        println!("[dev] ensuring binary-only host `nativeview-skia-shell` is up to date...");
        let host = ensure_host_shell(sdk_root, target_dir, HostShell::Skia, false, &[])?;
        return Ok(host.binary_path);
    }
    let target_name = shell.cmake_target_name().unwrap_or(shell.as_str());
    println!("[dev] ensuring native host shell `{target_name}` is up to date...");
    let host = ensure_host_shell(sdk_root, target_dir, shell, false, host_modules)?;
    Ok(host.binary_path)
}

/// Computes CLI arguments for desktop host shells in `nv dev`, sharing manifest flag formatting
/// (`--presence`, `--width`, `--height`) with `build::pipeline`.
pub(crate) fn skia_shell_args(
    dylib_path: &Path,
    ws_url: &str,
    manifest: &NvManifest,
) -> Vec<OsString> {
    let mut args = vec![
        OsString::from("--dylib"),
        dylib_path.as_os_str().to_os_string(),
        OsString::from("--ws"),
        OsString::from(ws_url),
    ];
    let mut manifest_args = Vec::new();
    append_manifest_shell_args(&mut manifest_args, manifest);
    args.extend(manifest_args.into_iter().map(OsString::from));
    args
}

/// Computes the deterministic `nv dev` desktop launch mode and CLI arguments for `shell`.
pub(crate) fn plan_desktop_dev_launch(
    shell: HostShell,
    app: &AppContext,
    manifest: &NvManifest,
    dylib_path: &Path,
    ws_url: &str,
    is_macos: bool,
) -> SkiaDevLaunchPlan {
    let args = skia_shell_args(dylib_path, ws_url, manifest);
    let mode = if is_macos
        && matches!(shell, HostShell::Macos | HostShell::Skia)
        && manifest.requires_macos_app_bundle()
    {
        let info = app.manifest_app_info();
        let bundle_dir = if shell == HostShell::Skia {
            app.target_directory
                .join("nv-dev")
                .join("bundles")
                .join(&app.lib_name)
        } else {
            app.target_directory
                .join("nv-dev")
                .join("bundles")
                .join(format!("{}-{}", app.lib_name, shell.as_str()))
        };
        SkiaLaunchMode::MacosAppBundle {
            out_dir: bundle_dir,
            bundle_id: macos_bundle_id(manifest, &info, shell),
        }
    } else {
        SkiaLaunchMode::Direct
    };
    SkiaDevLaunchPlan { mode, args }
}

/// Computes the deterministic `nv dev --skia` launch mode and CLI arguments.
#[cfg(test)]
pub(crate) fn plan_skia_dev_launch(
    app: &AppContext,
    manifest: &NvManifest,
    dylib_path: &Path,
    ws_url: &str,
    is_macos: bool,
) -> SkiaDevLaunchPlan {
    plan_desktop_dev_launch(HostShell::Skia, app, manifest, dylib_path, ws_url, is_macos)
}

pub(crate) struct ChildProcessGuard(pub(crate) Option<std::process::Child>);

impl ChildProcessGuard {
    fn wait(mut self) -> std::io::Result<std::process::ExitStatus> {
        let res = self.0.as_mut().expect("ChildProcessGuard active").wait();
        if res.is_ok() {
            self.0 = None;
        }
        res
    }
}

impl Drop for ChildProcessGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Launches the resolved desktop preview host shell (`macos`, `windows`, `gtk`, `qt`, or `skia`)
/// connected to `ws_url`, with cached macOS `.app` wrapping when required by `manifest`.
pub(crate) fn run_desktop_shell_subprocess(
    shell: HostShell,
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    dylib_path: &Path,
    ws_url: &str,
) -> Result<(), String> {
    let plan = plan_desktop_dev_launch(
        shell,
        app,
        manifest,
        dylib_path,
        ws_url,
        cfg!(target_os = "macos"),
    );
    let shell_bin =
        resolve_desktop_shell_binary(sdk_root, &app.target_directory, shell, &app.host_modules)?;
    let launch_bin = match &plan.mode {
        SkiaLaunchMode::Direct => shell_bin,
        SkiaLaunchMode::MacosAppBundle { out_dir, bundle_id } => {
            let info = app.manifest_app_info();
            let (executable_path, reused) = package_or_reuse_macos_dev_bundle(
                out_dir,
                &app.manifest_dir,
                manifest,
                &info,
                shell,
                &shell_bin,
            )?;
            if reused {
                println!("[dev] reusing cached macOS `.app` bundle ({bundle_id})");
            } else {
                println!("[dev] packaged signed macOS `.app` bundle ({bundle_id}) for TCC/presence");
            }
            executable_path
        }
    };
    // Spawn `Contents/MacOS/<Executable>` directly so `ChildProcessGuard` kills the preview
    // cleanly on exit and terminal stdio stays attached while inheriting `.app` Info.plist +
    // entitlements.
    let child = ProcessCommand::new(&launch_bin)
        .args(&plan.args)
        .spawn()
        .map_err(|e| format!("failed to launch '{}': {e}", launch_bin.display()))?;
    let guard = ChildProcessGuard(Some(child));
    let status = guard
        .wait()
        .map_err(|e| format!("failed waiting for '{}': {e}", launch_bin.display()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`{}` exited with status {status}", launch_bin.display()))
    }
}
