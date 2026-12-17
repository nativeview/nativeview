//! Fresh Cargo workspace `cdylib` artifact resolution for integration tests.
//!
//! Avoids stale pre-existing `target/debug/...` libraries and broken `exists()`/`mtime` checks by
//! always invoking Cargo (an incremental no-op when up to date) with the active test profile and
//! inherited `CARGO_TARGET_DIR`, then extracting the exact built artifact path from Cargo's
//! `--message-format=json-render-diagnostics` stream.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};

use nativeview_cargo::artifact::{ArtifactOwner, parse_cdylib_artifact};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum CargoProfile {
    Dev,
    Release,
    Custom(String),
}

impl CargoProfile {
    fn from_exe_path(exe: &Path, debug_assertions: bool) -> Self {
        let dir_name = profile_dir_from_exe(exe);
        match dir_name {
            Some("debug") => Self::Dev,
            Some("release") => Self::Release,
            Some(custom) if !custom.is_empty() => Self::Custom(custom.to_owned()),
            _ if debug_assertions => Self::Dev,
            _ => Self::Release,
        }
    }

    fn active() -> Self {
        match std::env::current_exe() {
            Ok(exe) => Self::from_exe_path(&exe, cfg!(debug_assertions)),
            Err(_) if cfg!(debug_assertions) => Self::Dev,
            Err(_) => Self::Release,
        }
    }

    fn push_args(&self, cmd: &mut Command) {
        match self {
            Self::Dev => {}
            Self::Release => {
                cmd.arg("--release");
            }
            Self::Custom(name) => {
                cmd.args(["--profile", name]);
            }
        }
    }
}

fn profile_dir_from_exe(exe: &Path) -> Option<&str> {
    let parent = exe.parent()?;
    if parent.file_name() == Some(OsStr::new("deps")) {
        return parent.parent()?.file_name()?.to_str();
    }
    // Cargo build-dir layout: `<target-dir>/[<triple>/]<profile>/build/<pkg>/<hash>/out/<exe>`.
    if parent.file_name() == Some(OsStr::new("out")) {
        let build_dir = parent.parent()?.parent()?.parent()?;
        if build_dir.file_name() == Some(OsStr::new("build")) {
            return build_dir.parent()?.file_name()?.to_str();
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct BuildCacheKey {
    workspace_root: PathBuf,
    package: String,
    profile: CargoProfile,
    target_dir: Option<OsString>,
    build_target: Option<OsString>,
}

/// Builds `package` as a workspace `cdylib` (once per test process per build configuration) and
/// returns the exact artifact path reported by Cargo.
///
/// The first call in a test process always invokes Cargo so stale artifacts left over from earlier
/// commits or profiles are never loaded; subsequent calls in the same test process reuse the
/// freshly verified path while the file still exists on disk.
///
/// # Errors
///
/// Cargo cannot be spawned, the build fails, or Cargo reports no existing `cdylib` for `package`.
pub fn build_workspace_cdylib(workspace_root: &Path, package: &str) -> Result<PathBuf, String> {
    static CACHE: OnceLock<Mutex<HashMap<BuildCacheKey, PathBuf>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));

    let key = BuildCacheKey {
        workspace_root: workspace_root
            .canonicalize()
            .unwrap_or_else(|_| workspace_root.to_path_buf()),
        package: package.to_owned(),
        profile: CargoProfile::active(),
        target_dir: std::env::var_os("CARGO_TARGET_DIR"),
        build_target: std::env::var_os("CARGO_BUILD_TARGET"),
    };

    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(cached) = guard.get(&key)
        && cached.is_file()
    {
        return Ok(cached.clone());
    }

    let built = build_workspace_cdylib_fresh_with_profile(workspace_root, package, &key.profile)?;
    guard.insert(key, built.clone());
    Ok(built)
}

/// Unconditionally invokes `cargo build --package <package> --lib` for the active test profile
/// and extracts the exact built `cdylib` path from Cargo's JSON artifact stream.
///
/// # Errors
///
/// Same as [`build_workspace_cdylib`].
pub fn build_workspace_cdylib_fresh(workspace_root: &Path, package: &str) -> Result<PathBuf, String> {
    build_workspace_cdylib_fresh_with_profile(workspace_root, package, &CargoProfile::active())
}

fn cargo_binary() -> OsString {
    std::env::var_os("CARGO")
        .or_else(|| option_env!("CARGO").map(OsString::from))
        .unwrap_or_else(|| OsString::from("cargo"))
}

fn build_workspace_cdylib_fresh_with_profile(
    workspace_root: &Path,
    package: &str,
    profile: &CargoProfile,
) -> Result<PathBuf, String> {
    let mut cmd = Command::new(cargo_binary());
    cmd.current_dir(workspace_root).args([
        "build",
        "--package",
        package,
        "--lib",
        "--message-format=json-render-diagnostics",
    ]);
    profile.push_args(&mut cmd);

    let output = cmd
        .output()
        .map_err(|err| format!("failed to invoke cargo build -p {package}: {err}"))?;
    let stderr = || String::from_utf8_lossy(&output.stderr).into_owned();
    if !output.status.success() {
        return Err(format!("cargo build -p {package} failed ({}):\n{}", output.status, stderr()));
    }
    let artifact = parse_cdylib_artifact(&output.stdout, ArtifactOwner::Name(package), std::env::consts::DLL_SUFFIX)
        .map_err(|err| format!("{err}\nstderr:\n{}", stderr()))?;
    if !artifact.is_file() {
        return Err(format!(
            "cargo reported cdylib artifact that does not exist on disk: {}",
            artifact.display()
        ));
    }
    Ok(artifact)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_active_cargo_profile_from_test_executable_path() {
        assert_eq!(
            CargoProfile::from_exe_path(Path::new("/repo/target/debug/deps/suite-123"), true),
            CargoProfile::Dev
        );
        assert_eq!(
            CargoProfile::from_exe_path(
                Path::new("/custom/aarch64-apple-darwin/release/deps/suite-123"),
                false
            ),
            CargoProfile::Release
        );
        assert_eq!(
            CargoProfile::from_exe_path(Path::new("/repo/target/ci-fast/deps/suite-123"), false),
            CargoProfile::Custom("ci-fast".into())
        );
        assert_eq!(
            CargoProfile::from_exe_path(
                Path::new("/repo/target/release/build/studio/abc123/out/suite-123"),
                false
            ),
            CargoProfile::Release
        );
        assert_eq!(
            CargoProfile::from_exe_path(Path::new("/relocated/bin/suite"), true),
            CargoProfile::Dev
        );
        assert_eq!(
            CargoProfile::from_exe_path(Path::new("/relocated/bin/suite"), false),
            CargoProfile::Release
        );
    }
}
