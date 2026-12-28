//! Apple macOS `.app`, iOS Simulator `.app`, physical iOS `.xcodeproj`/`.app`, Tier-3 staticlibs, and `.xcframework` build support.

pub(crate) mod asc_api;
pub(crate) mod assets;
pub(crate) mod clip;
#[cfg(test)]
mod clip_tests;
pub(crate) mod devicectl;
pub(crate) mod ios_bundle;
pub(crate) mod ios_device;
pub(crate) mod macos_bundle;
pub(crate) mod macos_dmg;
pub(crate) mod tier3;
pub(crate) mod xcode_proj;
pub(crate) mod xcode_script;
pub(crate) mod xcframework;

use std::path::Path;
use std::process::Command;

/// Ensures `rpath` (e.g. `@executable_path/Frameworks` or `@executable_path/../Frameworks`) is
/// present on Mach-O `executable_path`, ignoring headerpad failures when no `@rpath/` libraries
/// are linked.
pub(crate) fn ensure_frameworks_rpath(executable_path: &Path, rpath: &str) -> Result<(), String> {
    let exe_str = executable_path.display().to_string();
    let out = Command::new("otool")
        .args(["-l", &exe_str])
        .output()
        .map_err(|e| format!("failed to run `otool -l`: {e}"))?;
    if !out.status.success() || String::from_utf8_lossy(&out.stdout).contains(rpath) {
        return Ok(());
    }
    let add = Command::new("install_name_tool")
        .args(["-add_rpath", rpath, &exe_str])
        .output()
        .map_err(|e| format!("failed to run `install_name_tool`: {e}"))?;
    if add.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&add.stderr);
    if stderr.contains("larger updated load commands do not fit") {
        let deps = Command::new("otool").args(["-L", &exe_str]).output().ok();
        let needs_rpath = deps.is_some_and(|d| {
            d.status.success() && String::from_utf8_lossy(&d.stdout).contains("@rpath/")
        });
        if !needs_rpath {
            return Ok(());
        }
    }
    Err(format!(
        "`install_name_tool -add_rpath {rpath} {exe_str}` failed with {}: {}",
        add.status,
        stderr.trim()
    ))
}
