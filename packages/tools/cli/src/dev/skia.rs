//! Desktop host shell (`nv_macos_shell`, `nv_windows_shell`, `nv_gtk_shell`, `nv_qt_shell`,
//! and `nativeview-skia-shell`) subprocess launch, `NvSdkRoot` binary resolution, `NvManifest`
//! args, cached macOS `.app` TCC wrapping, and RAII child cleanup for `nv dev`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::Arc;

use crossbeam_channel::Receiver;
use nativeview_cli::manifest::NvManifest;

use crate::build::apple::macos_bundle::{macos_bundle_id, package_or_reuse_macos_dev_bundle};
use crate::build::host_cache::{HostShell, ensure_host_shell};
use crate::build::pipeline::append_manifest_shell_args;
use crate::cargo_env::{AppContext, BuildProfile, NvSdkRoot};

use super::shutdown::{DevShutdownCoordinator, emit_tui_terminal_reset};
use super::tui::tui_shell_args;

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
    MacosAppBundle { out_dir: PathBuf, bundle_id: String },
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

pub(crate) fn resolve_explicit_shell_bin(
    env_var: &str,
    explicit: &std::ffi::OsStr,
) -> Result<PathBuf, String> {
    let p = PathBuf::from(explicit);
    if !p.as_os_str().is_empty() && p.is_file() {
        Ok(p)
    } else {
        Err(format!(
            "{env_var}='{}' does not exist or is not a regular file",
            p.display()
        ))
    }
}

#[cfg(test)]
pub(crate) fn resolve_explicit_skia_shell_bin(
    explicit: &std::ffi::OsStr,
) -> Result<PathBuf, String> {
    resolve_explicit_shell_bin("NV_SKIA_SHELL_BIN", explicit)
}

pub(crate) fn resolve_desktop_shell_binary(
    sdk_root: &NvSdkRoot,
    target_dir: &Path,
    shell: HostShell,
    host_modules: &[String],
) -> Result<PathBuf, String> {
    if let Some(pkg) = shell.cargo_shell_package() {
        let env_var = if shell == HostShell::Tui {
            "NV_TUI_SHELL_BIN"
        } else {
            "NV_SKIA_SHELL_BIN"
        };
        if let Some(explicit) = std::env::var_os(env_var) {
            return resolve_explicit_shell_bin(env_var, &explicit);
        }
        println!("[dev] ensuring binary-only host `{pkg}` is up to date...");
        let host = ensure_host_shell(
            sdk_root,
            target_dir,
            shell,
            BuildProfile::Debug,
            true,
            &[],
            None,
        )?;
        return Ok(host.binary_path);
    }
    let target_name = shell.cmake_target_name().unwrap_or(shell.as_str());
    println!("[dev] ensuring native host shell `{target_name}` is up to date...");
    let host = ensure_host_shell(
        sdk_root,
        target_dir,
        shell,
        BuildProfile::Debug,
        true,
        host_modules,
        None,
    )?;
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

/// Computes the deterministic `nv dev` desktop/TUI launch mode and CLI arguments for `shell`.
pub(crate) fn plan_desktop_dev_launch(
    shell: HostShell,
    app: &AppContext,
    manifest: &NvManifest,
    dylib_path: &Path,
    ws_url: &str,
    is_macos: bool,
) -> SkiaDevLaunchPlan {
    if shell == HostShell::Tui {
        return SkiaDevLaunchPlan {
            mode: SkiaLaunchMode::Direct,
            args: tui_shell_args(dylib_path, Some(ws_url), None, None, None),
        };
    }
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

/// Spawns a host shell binary with `args`, registers it with `shutdown` (when provided) so
/// signals wait for clean teardown, manages lifetime via [`ChildProcessGuard`], and verifies exit
/// status.
pub(crate) fn spawn_and_wait_shell_with_shutdown(
    launch_bin: &Path,
    args: &[OsString],
    shutdown: Option<&Arc<DevShutdownCoordinator>>,
    is_tui: bool,
) -> Result<(), String> {
    if shutdown.is_some_and(|coord| coord.is_shutdown_requested()) {
        return Ok(());
    }
    let child = ProcessCommand::new(launch_bin)
        .args(args)
        .spawn()
        .map_err(|e| format!("failed to launch '{}': {e}", launch_bin.display()))?;
    let _fg_reg = shutdown.map(|coord| coord.register_foreground_child(child.id(), is_tui));
    let guard = ChildProcessGuard(Some(child));
    if shutdown.is_some_and(|coord| coord.is_shutdown_requested()) {
        drop(guard);
        if is_tui {
            if let Some(coord) = shutdown {
                coord.restore_tui_terminal();
            } else {
                emit_tui_terminal_reset();
            }
        }
        return Ok(());
    }
    let status = guard
        .wait()
        .map_err(|e| format!("failed waiting for '{}': {e}", launch_bin.display()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "`{}` exited with status {status}",
            launch_bin.display()
        ))
    }
}

/// Spawns a host shell binary with `args`, manages lifetime via [`ChildProcessGuard`], and
/// verifies exit status.
pub(crate) fn spawn_and_wait_shell(launch_bin: &Path, args: &[OsString]) -> Result<(), String> {
    spawn_and_wait_shell_with_shutdown(launch_bin, args, None, false)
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
    shutdown: Option<&Arc<DevShutdownCoordinator>>,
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
                println!(
                    "[dev] packaged signed macOS `.app` bundle ({bundle_id}) for TCC/presence"
                );
            }
            executable_path
        }
    };
    // Spawn `Contents/MacOS/<Executable>` directly so `ChildProcessGuard` kills the preview
    // cleanly on exit and terminal stdio stays attached while inheriting `.app` Info.plist +
    // entitlements.
    spawn_and_wait_shell_with_shutdown(&launch_bin, &plan.args, shutdown, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_desktop_dev_launch_tui_stays_direct_and_omits_gui_manifest_flags() {
        let root = crate::cargo_env::find_workspace_root();
        let cam_dir = root.join("packages/modules/camera/example");
        let manifest = NvManifest::load_for_dir(&cam_dir).expect("camera manifest");
        assert!(manifest.requires_macos_app_bundle());
        let app = AppContext {
            package_name: "nativeview-example-camera-demo".into(),
            package_id: "cam".into(),
            package_version: "0.1.0".into(),
            lib_name: "nativeview_camera_demo".into(),
            has_rlib: false,
            manifest_path: cam_dir.join("Cargo.toml"),
            manifest_dir: cam_dir,
            workspace_root: root.clone(),
            target_directory: root.join("target"),
            has_lockfile: true,
            has_web_feature: true,
            has_wasm_guest_feature: false,
            dev_features: Vec::new(),
            dev_feature_packages: Vec::new(),
            host_modules: Vec::new(),
            module_permissions: Vec::new(),
            path_deps: Vec::new(),
            library_roots: Vec::new(),
        };
        let dylib = root.join("target/debug/libdemo.dylib");
        let plan = plan_desktop_dev_launch(
            HostShell::Tui,
            &app,
            &manifest,
            &dylib,
            "ws://127.0.0.1:8089",
            true,
        );
        assert_eq!(plan.mode, SkiaLaunchMode::Direct);
        assert_eq!(
            plan.args,
            vec![
                OsString::from("--dylib"),
                dylib.as_os_str().to_os_string(),
                OsString::from("--ws"),
                OsString::from("ws://127.0.0.1:8089"),
            ]
        );
    }
}
