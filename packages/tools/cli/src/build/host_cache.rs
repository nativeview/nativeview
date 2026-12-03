//! Shared host-shell build cache (`<target_dir>/nve-hosts/<shell>-<profile>-<modules_key>/`)
//! with zero recursive Cargo invocations from CMake.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::cargo_env::{build_artifact, ArtifactKind, BuildArtifactSpec, NveSdkRoot};

/// Desktop host shell runtime used by `nve build` / `nve run`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HostShell {
    Macos,
    Skia,
    Gtk,
    Qt,
    Windows,
}

impl HostShell {
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("macos") {
            Ok(Self::Macos)
        } else if s.eq_ignore_ascii_case("skia") {
            Ok(Self::Skia)
        } else if s.eq_ignore_ascii_case("gtk") {
            Ok(Self::Gtk)
        } else if s.eq_ignore_ascii_case("qt") {
            Ok(Self::Qt)
        } else if s.eq_ignore_ascii_case("windows") {
            Ok(Self::Windows)
        } else {
            Err(format!(
                "unknown --shell '{s}' (expected one of: macos, skia, gtk, qt, windows)"
            ))
        }
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Macos => "macos",
            Self::Skia => "skia",
            Self::Gtk => "gtk",
            Self::Qt => "qt",
            Self::Windows => "windows",
        }
    }

    /// Relative host directory under `<sdk_root>/hosts/` for CMake-built shells.
    pub(crate) const fn cmake_host_dir(self) -> Option<&'static str> {
        match self {
            Self::Macos => Some("macos-shell"),
            Self::Gtk => Some("gtk-shell"),
            Self::Qt => Some("qt-shell"),
            Self::Windows => Some("windows-shell"),
            Self::Skia => None,
        }
    }

    /// CMake executable target name for CMake-built shells.
    pub(crate) const fn cmake_target_name(self) -> Option<&'static str> {
        match self {
            Self::Macos => Some("nve_macos_shell"),
            Self::Gtk => Some("nve_gtk_shell"),
            Self::Qt => Some("nve_qt_shell"),
            Self::Windows => Some("nve_windows_shell"),
            Self::Skia => None,
        }
    }
}

/// Output of building or reusing a cached host shell binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuiltHostShell {
    pub binary_path: PathBuf,
    pub a11y_dll_path: Option<PathBuf>,
}

/// Deterministic cache key segment for a sorted unique list of host modules.
pub(crate) fn modules_cache_key(modules: &[String]) -> String {
    if modules.is_empty() {
        "base".to_owned()
    } else {
        modules.join("+")
    }
}

/// Shared host CMake build directory: `<target_dir>/nve-hosts/<shell>-<profile>-<modules_key>/`.
pub(crate) fn host_cache_dir(
    target_dir: &Path,
    shell: HostShell,
    release: bool,
    modules: &[String],
) -> PathBuf {
    let profile = if release { "release" } else { "debug" };
    let key = modules_cache_key(modules);
    target_dir
        .join("nve-hosts")
        .join(format!("{}-{profile}-{key}", shell.as_str()))
}

pub(crate) fn cmake_build_type(release: bool) -> &'static str {
    if release { "Release" } else { "Debug" }
}

pub(crate) fn staticlib_suffix_for_windows_msvc(is_windows_msvc: bool) -> &'static str {
    if is_windows_msvc { ".lib" } else { ".a" }
}

pub(crate) fn host_staticlib_suffix() -> &'static str {
    staticlib_suffix_for_windows_msvc(cfg!(all(windows, target_env = "msvc")))
}

/// Builds the deterministic `cmake` configure argument list (pure, unit-testable).
#[allow(clippy::too_many_arguments)]
pub(crate) fn cmake_configure_args(
    source_dir: &Path,
    build_dir: &Path,
    shell: HostShell,
    release: bool,
    modules: &[String],
    prebuilt_runtime_lib: &Path,
    win_a11y: Option<(&Path, &Path)>,
    use_ninja: bool,
    is_macos_host: bool,
) -> Vec<String> {
    let mut args = vec![
        "-S".to_owned(),
        source_dir.display().to_string(),
        "-B".to_owned(),
        build_dir.display().to_string(),
    ];
    if use_ninja {
        args.push("-G".to_owned());
        args.push("Ninja".to_owned());
    }
    args.push(format!("-DCMAKE_BUILD_TYPE={}", cmake_build_type(release)));
    args.push("-DNVE_SKIP_CODEGEN=ON".to_owned());
    args.push(format!("-DNVE_RUNTIME_PREBUILT_LIB={}", prebuilt_runtime_lib.display()));
    args.push("-DNVE_HOST_SANITIZE=OFF".to_owned());
    args.push(format!("-DNVE_MODULES={}", modules.join(";")));
    if is_macos_host {
        args.push("-DCMAKE_C_COMPILER=/usr/bin/clang".to_owned());
        args.push("-DCMAKE_CXX_COMPILER=/usr/bin/clang++".to_owned());
        args.push("-DCMAKE_OBJC_COMPILER=/usr/bin/clang".to_owned());
        args.push("-DCMAKE_OBJCXX_COMPILER=/usr/bin/clang++".to_owned());
    }
    if shell == HostShell::Windows
        && let Some((dll, implib)) = win_a11y
    {
        args.push(format!("-DNVE_A11Y_WIN_PREBUILT_DLL={}", dll.display()));
        args.push(format!("-DNVE_A11Y_WIN_PREBUILT_IMPLIB={}", implib.display()));
    }
    args
}

/// Checks an existing `CMakeCache.txt` in `build_dir`: if `CMAKE_HOME_DIRECTORY` points to a
/// different source directory (e.g. another git worktree), wipes `build_dir` so CMake reconfigures
/// cleanly. Returns `Ok(true)` when a stale cache was cleared.
pub(crate) fn reset_stale_cmake_cache(
    build_dir: &Path,
    expected_source_dir: &Path,
) -> Result<bool, String> {
    let cache = build_dir.join("CMakeCache.txt");
    if !cache.is_file() {
        return Ok(false);
    }
    let text = fs::read_to_string(&cache)
        .map_err(|e| format!("failed to read '{}': {e}", cache.display()))?;
    let cached_src = text
        .lines()
        .find_map(|line| line.strip_prefix("CMAKE_HOME_DIRECTORY:INTERNAL="))
        .map(str::trim);
    let Some(cached_raw) = cached_src else {
        return Ok(false);
    };
    let cached_path = Path::new(cached_raw);
    let same = cached_path == expected_source_dir
        || (fs::canonicalize(cached_path).ok() == fs::canonicalize(expected_source_dir).ok()
            && fs::canonicalize(expected_source_dir).is_ok());
    if !same {
        fs::remove_dir_all(build_dir).map_err(|e| {
            format!("failed to clear stale CMake build dir '{}': {e}", build_dir.display())
        })?;
        return Ok(true);
    }
    Ok(false)
}

fn has_ninja_on_path() -> bool {
    Command::new("ninja")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Locates the compiled CMake shell executable across single-config and multi-config build layouts.
pub(crate) fn locate_cmake_shell_binary(
    build_dir: &Path,
    target_name: &str,
    release: bool,
    exe_suffix: &str,
) -> Option<PathBuf> {
    let filename = format!("{target_name}{exe_suffix}");
    let config = cmake_build_type(release);
    let candidates = [build_dir.join(&filename), build_dir.join(config).join(&filename)];
    candidates.into_iter().find(|p| p.is_file())
}

fn prebuild_nve_runtime(
    sdk_root: &NveSdkRoot,
    target_dir: &Path,
    release: bool,
) -> Result<PathBuf, String> {
    let sdk = sdk_root.path();
    build_artifact(&BuildArtifactSpec {
        manifest_path: Some(sdk.join("Cargo.toml")),
        working_dir: sdk.to_path_buf(),
        package: "nve-runtime".to_owned(),
        package_id: String::new(),
        artifact_name: "nve_runtime".to_owned(),
        kind: ArtifactKind::Staticlib,
        crate_type_override: Some("staticlib"),
        target_triple: None,
        no_default_features: false,
        features: Vec::new(),
        release,
        locked: sdk.join("Cargo.lock").is_file(),
        target_dir: Some(target_dir.to_path_buf()),
        env: BTreeMap::new(),
        expected_suffix: host_staticlib_suffix().to_owned(),
    })
}

fn prebuild_windows_a11y(
    sdk_root: &NveSdkRoot,
    target_dir: &Path,
    release: bool,
) -> Result<(PathBuf, PathBuf), String> {
    let sdk = sdk_root.path();
    let dll = build_artifact(&BuildArtifactSpec {
        manifest_path: Some(sdk.join("Cargo.toml")),
        working_dir: sdk.to_path_buf(),
        package: "nve-accessibility-windows".to_owned(),
        package_id: String::new(),
        artifact_name: "nve_accessibility_windows".to_owned(),
        kind: ArtifactKind::Cdylib,
        crate_type_override: Some("cdylib"),
        target_triple: None,
        no_default_features: false,
        features: Vec::new(),
        release,
        locked: sdk.join("Cargo.lock").is_file(),
        target_dir: Some(target_dir.to_path_buf()),
        env: BTreeMap::new(),
        expected_suffix: ".dll".to_owned(),
    })?;
    let dir = dll.parent().unwrap_or(target_dir);
    let implib = [
        dir.join("nve_accessibility_windows.dll.lib"),
        dir.join("libnve_accessibility_windows.dll.a"),
    ]
    .into_iter()
    .find(|p| p.is_file())
    .ok_or_else(|| {
        format!(
            "built '{}' but neither nve_accessibility_windows.dll.lib nor libnve_accessibility_windows.dll.a was found in '{}'",
            dll.display(),
            dir.display()
        )
    })?;
    Ok((dll, implib))
}

fn build_skia_shell(
    sdk_root: &NveSdkRoot,
    target_dir: &Path,
    release: bool,
) -> Result<BuiltHostShell, String> {
    let sdk = sdk_root.path();
    println!("==> Building host shell 'nve-skia-shell'...");
    let binary_path = build_artifact(&BuildArtifactSpec {
        manifest_path: Some(sdk.join("Cargo.toml")),
        working_dir: sdk.to_path_buf(),
        package: "nve-skia-shell".to_owned(),
        package_id: String::new(),
        artifact_name: "nve-skia-shell".to_owned(),
        kind: ArtifactKind::Bin,
        crate_type_override: None,
        target_triple: None,
        no_default_features: false,
        features: Vec::new(),
        release,
        locked: sdk.join("Cargo.lock").is_file(),
        target_dir: Some(target_dir.to_path_buf()),
        env: BTreeMap::new(),
        expected_suffix: std::env::consts::EXE_SUFFIX.to_owned(),
    })?;
    Ok(BuiltHostShell { binary_path, a11y_dll_path: None })
}

/// Ensures the requested host shell binary is built in the shared cache (zero recursive Cargo
/// from CMake).
pub(crate) fn ensure_host_shell(
    sdk_root: &NveSdkRoot,
    target_dir: &Path,
    shell: HostShell,
    release: bool,
    modules: &[String],
) -> Result<BuiltHostShell, String> {
    if shell == HostShell::Skia {
        return build_skia_shell(sdk_root, target_dir, release);
    }

    let host_dir = shell
        .cmake_host_dir()
        .ok_or_else(|| format!("shell '{}' has no CMake host directory", shell.as_str()))?;
    let target_name = shell
        .cmake_target_name()
        .ok_or_else(|| format!("shell '{}' has no CMake target", shell.as_str()))?;
    let source_dir = sdk_root.path().join("hosts").join(host_dir);
    if !source_dir.join("CMakeLists.txt").is_file() {
        return Err(format!("missing host CMakeLists.txt at '{}'", source_dir.display()));
    }

    // 1. Run ABI codegen in-process (writes only changed files, preserving mtimes).
    println!("==> Ensuring generated ABI headers...");
    crate::codegen::run_codegen_abi(sdk_root.path(), false)?;

    // 2. Prebuild libnve_runtime staticlib (and Windows a11y DLL when building windows-shell).
    println!("==> Prebuilding nve-runtime staticlib...");
    let runtime_lib = prebuild_nve_runtime(sdk_root, target_dir, release)?;
    let win_a11y = if shell == HostShell::Windows {
        println!("==> Prebuilding nve-accessibility-windows cdylib...");
        Some(prebuild_windows_a11y(sdk_root, target_dir, release)?)
    } else {
        None
    };

    // 3. Configure + build CMake host shell in the shared cache.
    let build_dir = host_cache_dir(target_dir, shell, release, modules);
    reset_stale_cmake_cache(&build_dir, &source_dir)?;
    let use_ninja = has_ninja_on_path();
    let cfg_args = cmake_configure_args(
        &source_dir,
        &build_dir,
        shell,
        release,
        modules,
        &runtime_lib,
        win_a11y.as_ref().map(|(d, i)| (d.as_path(), i.as_path())),
        use_ninja,
        cfg!(target_os = "macos"),
    );
    println!(
        "==> Configuring '{}' (modules={})...",
        target_name,
        modules_cache_key(modules)
    );
    let cfg_status = Command::new("cmake")
        .args(&cfg_args)
        .status()
        .map_err(|e| format!("failed to run `cmake` configure: {e}"))?;
    if !cfg_status.success() {
        return Err(format!("`cmake` configure for '{target_name}' failed with {cfg_status}"));
    }

    println!("==> Building '{target_name}'...");
    let mut build_cmd = Command::new("cmake");
    build_cmd
        .args(["--build"])
        .arg(&build_dir)
        .args(["--target", target_name]);
    if cfg!(windows) && !use_ninja {
        build_cmd.args(["--config", cmake_build_type(release)]);
    }
    build_cmd.arg("--parallel");
    let build_status = build_cmd
        .status()
        .map_err(|e| format!("failed to run `cmake --build`: {e}"))?;
    if !build_status.success() {
        return Err(format!("`cmake --build` for '{target_name}' failed with {build_status}"));
    }

    let binary_path =
        locate_cmake_shell_binary(&build_dir, target_name, release, std::env::consts::EXE_SUFFIX)
            .ok_or_else(|| {
                format!(
                    "CMake build succeeded but '{target_name}' was not found under '{}'",
                    build_dir.display()
                )
            })?;
    Ok(BuiltHostShell { binary_path, a11y_dll_path: win_a11y.map(|(d, _)| d) })
}
