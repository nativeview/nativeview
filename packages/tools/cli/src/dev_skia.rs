//! `nve-skia-shell` subprocess launch, binary resolution, and RAII child cleanup for `nve dev`.

use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;

use crossbeam_channel::Receiver;

use crate::cargo_env::{self, CargoMetadata};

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

pub(crate) fn resolve_explicit_skia_shell_bin(explicit: &std::ffi::OsStr) -> Result<PathBuf, String> {
    let p = PathBuf::from(explicit);
    if !p.as_os_str().is_empty() && p.is_file() {
        Ok(p)
    } else {
        Err(format!(
            "NVE_SKIA_SHELL_BIN='{}' does not exist or is not a regular file",
            p.display()
        ))
    }
}

fn resolve_skia_shell_binary(meta: Option<&CargoMetadata>) -> Result<PathBuf, String> {
    if let Some(explicit) = std::env::var_os("NVE_SKIA_SHELL_BIN") {
        return resolve_explicit_skia_shell_bin(&explicit);
    }
    println!("[dev] ensuring binary-only host `nve-skia-shell` is up to date...");
    let owned_meta;
    let resolved_meta = match meta {
        Some(m) => m,
        None => {
            owned_meta = cargo_env::load_cargo_metadata(None)?;
            &owned_meta
        }
    };
    cargo_env::build_workspace_bin_in(resolved_meta, "nve-skia-shell", "nve-skia-shell", false)
}

pub(crate) fn skia_shell_args(dylib_path: &Path, ws_url: &str) -> [std::ffi::OsString; 4] {
    [
        "--dylib".into(),
        dylib_path.as_os_str().to_os_string(),
        "--ws".into(),
        ws_url.into(),
    ]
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

pub(crate) fn run_skia_shell_subprocess(
    meta: Option<&CargoMetadata>,
    dylib_path: &Path,
    ws_url: &str,
) -> Result<(), String> {
    let bin = resolve_skia_shell_binary(meta)?;
    let child = ProcessCommand::new(&bin)
        .args(skia_shell_args(dylib_path, ws_url))
        .spawn()
        .map_err(|e| format!("failed to launch '{}': {e}", bin.display()))?;
    let guard = ChildProcessGuard(Some(child));
    let status = guard
        .wait()
        .map_err(|e| format!("failed waiting for '{}': {e}", bin.display()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "`{}` exited with status {status}",
            bin.display()
        ))
    }
}
