//! Shared host-shell build cache (`<target_dir>/nv-hosts/<shell>-<profile>-<modules_key>/`)
//! with zero recursive Cargo invocations from CMake.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_abi::xxh64;

use crate::cargo_env::{
    build_artifact, build_artifact_with_siblings, ArtifactKind, BuildArtifactSpec, BuildProfile,
    NvSdkRoot,
};

/// Host shell runtime used by `nv build` / `nv run`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HostShell {
    Macos,
    Skia,
    Tui,
    Gtk,
    Qt,
    Windows,
    View,
    Compose,
}

impl HostShell {
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let s = raw.trim();
        let all = [
            Self::Macos,
            Self::Skia,
            Self::Tui,
            Self::Gtk,
            Self::Qt,
            Self::Windows,
            Self::View,
            Self::Compose,
        ]
        .map(|shell| (shell.as_str(), shell));
        nativeview_abi::lookup_ignore_ascii_case(&all, s).ok_or_else(|| {
            format!("unknown --shell '{s}' (expected one of: macos, skia, tui, gtk, qt, windows, view, compose)")
        })
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Macos => "macos",
            Self::Skia => "skia",
            Self::Tui => "tui",
            Self::Gtk => "gtk",
            Self::Qt => "qt",
            Self::Windows => "windows",
            Self::View => "view",
            Self::Compose => "compose",
        }
    }

    /// Relative host directory under `<sdk_root>/hosts/` for desktop CMake-built shells.
    pub(crate) const fn cmake_host_dir(self) -> Option<&'static str> {
        match self {
            Self::Macos => Some("macos-shell"),
            Self::Gtk => Some("gtk-shell"),
            Self::Qt => Some("qt-shell"),
            Self::Windows => Some("windows-shell"),
            Self::Skia | Self::Tui | Self::View | Self::Compose => None,
        }
    }

    /// CMake executable target name for desktop CMake-built shells.
    pub(crate) const fn cmake_target_name(self) -> Option<&'static str> {
        match self {
            Self::Macos => Some("nv_macos_shell"),
            Self::Gtk => Some("nv_gtk_shell"),
            Self::Qt => Some("nv_qt_shell"),
            Self::Windows => Some("nv_windows_shell"),
            Self::Skia | Self::Tui | Self::View | Self::Compose => None,
        }
    }

    /// Cargo package / binary name for Rust-built standalone host shells (`hosts/skia-shell`,
    /// `hosts/tui-shell`).
    pub(crate) const fn cargo_shell_package(self) -> Option<&'static str> {
        match self {
            Self::Skia => Some("nativeview-skia-shell"),
            Self::Tui => Some("nativeview-tui-shell"),
            _ => None,
        }
    }
}

/// Output of building or reusing a cached host shell binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuiltHostShell {
    pub binary_path: PathBuf,
    pub a11y_dll_path: Option<PathBuf>,
    pub runtime_libs: Vec<PathBuf>,
}

/// Deterministic cache key segment for a sorted unique list of host modules.
/// Short lists stay human-readable (`base`, `camera`, `blur+camera`); long lists compact via
/// `xxh64` so cache directory names stay well below filesystem path limits.
pub(crate) fn modules_cache_key(modules: &[String]) -> String {
    if modules.is_empty() {
        return "base".to_owned();
    }
    let joined = modules.join("+");
    if joined.len() <= 64 {
        joined
    } else {
        format!("{}mod-{:016x}", modules.len(), xxh64(joined.as_bytes(), 0))
    }
}

/// Cache key suffix isolating `-nowire`, `-size` (`MinSizeRel`), and per-app
/// `-static-<app_key>` (`NV_STATIC_APP=1`) variants so CMake host caches never collide across
/// `wire`/`nowire`, `release`/`min-size`, `dynamic`/`static`, or distinct static apps.
pub(crate) fn host_variant_suffix(
    wire_enabled: bool,
    size_opt: bool,
    static_app_key: Option<&str>,
) -> String {
    let mut out = String::new();
    if !wire_enabled {
        out.push_str("-nowire");
    }
    if size_opt {
        out.push_str("-size");
    }
    if let Some(key) = static_app_key {
        out.push_str("-static");
        if !key.is_empty() {
            out.push('-');
            out.push_str(key);
        }
    }
    out
}

/// Shared host CMake build directory: `<target_dir>/nv-hosts/<shell>-<profile>[-nowire][-size][-static-<key>]-<modules_key>/`.
pub(crate) fn host_cache_dir(
    target_dir: &Path,
    shell: HostShell,
    profile: BuildProfile,
    wire_enabled: bool,
    static_app_key: Option<&str>,
    modules: &[String],
) -> PathBuf {
    let prof = if profile.is_release() { "release" } else { "debug" };
    let variant = host_variant_suffix(wire_enabled, profile.is_size_opt(), static_app_key);
    let key = modules_cache_key(modules);
    target_dir
        .join("nv-hosts")
        .join(format!("{}-{prof}{variant}-{key}", shell.as_str()))
}

pub(crate) fn cmake_build_type(profile: BuildProfile) -> &'static str {
    match profile {
        BuildProfile::Debug => "Debug",
        BuildProfile::Release => "Release",
        BuildProfile::NvSize => "MinSizeRel",
    }
}

/// Target platform family for CMake size-optimization / linker dead-strip flag injection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CmakeDeadStripTarget {
    Apple,
    LinuxOrAndroid,
    WindowsMsvc,
}

/// Appends compiler and linker dead-strip flags (all release builds on Apple; `MinSizeRel` elsewhere).
pub(crate) fn push_cmake_dead_strip_args(args: &mut Vec<String>, target: CmakeDeadStripTarget) {
    match target {
        CmakeDeadStripTarget::Apple => {
            args.push("-DCMAKE_EXE_LINKER_FLAGS_RELEASE=-Wl,-dead_strip".to_owned());
            args.push("-DCMAKE_SHARED_LINKER_FLAGS_RELEASE=-Wl,-dead_strip".to_owned());
            args.push("-DCMAKE_EXE_LINKER_FLAGS_MINSIZEREL=-Wl,-dead_strip".to_owned());
            args.push("-DCMAKE_SHARED_LINKER_FLAGS_MINSIZEREL=-Wl,-dead_strip".to_owned());
        }
        CmakeDeadStripTarget::LinuxOrAndroid => {
            args.push("-DCMAKE_C_FLAGS_MINSIZEREL=-Os -DNDEBUG -ffunction-sections -fdata-sections".to_owned());
            args.push("-DCMAKE_CXX_FLAGS_MINSIZEREL=-Os -DNDEBUG -ffunction-sections -fdata-sections".to_owned());
            args.push("-DCMAKE_EXE_LINKER_FLAGS_MINSIZEREL=-Wl,--gc-sections".to_owned());
            args.push("-DCMAKE_SHARED_LINKER_FLAGS_MINSIZEREL=-Wl,--gc-sections".to_owned());
        }
        CmakeDeadStripTarget::WindowsMsvc => {
            args.push("-DCMAKE_C_FLAGS_MINSIZEREL=/O1 /Ob1 /DNDEBUG /Gy".to_owned());
            args.push("-DCMAKE_CXX_FLAGS_MINSIZEREL=/O1 /Ob1 /DNDEBUG /Gy".to_owned());
            args.push("-DCMAKE_EXE_LINKER_FLAGS_MINSIZEREL=/OPT:REF /OPT:ICF".to_owned());
            args.push("-DCMAKE_SHARED_LINKER_FLAGS_MINSIZEREL=/OPT:REF /OPT:ICF".to_owned());
        }
    }
}

pub(crate) fn staticlib_suffix_for_windows_msvc(is_windows_msvc: bool) -> &'static str {
    if is_windows_msvc { ".lib" } else { ".a" }
}

/// Appends Apple Clang compiler pins so CMake ignores Homebrew LLVM/GCC on macOS hosts.
pub(crate) fn push_apple_clang_pins(args: &mut Vec<String>) {
    args.push("-DCMAKE_C_COMPILER=/usr/bin/clang".to_owned());
    args.push("-DCMAKE_CXX_COMPILER=/usr/bin/clang++".to_owned());
    args.push("-DCMAKE_OBJC_COMPILER=/usr/bin/clang".to_owned());
    args.push("-DCMAKE_OBJCXX_COMPILER=/usr/bin/clang++".to_owned());
}

/// Builds the deterministic `cmake` configure argument list (pure, unit-testable).
#[allow(clippy::too_many_arguments)]
pub(crate) fn cmake_configure_args(
    source_dir: &Path,
    build_dir: &Path,
    shell: HostShell,
    profile: BuildProfile,
    modules: &[String],
    prebuilt_runtime_lib: &Path,
    static_app: bool,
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
    args.push(format!("-DCMAKE_BUILD_TYPE={}", cmake_build_type(profile)));
    args.push("-DNV_SKIP_CODEGEN=ON".to_owned());
    args.push(format!("-DNV_RUNTIME_PREBUILT_LIB={}", prebuilt_runtime_lib.display()));
    if static_app {
        args.push("-DNV_STATIC_APP=1".to_owned());
    }
    args.push("-DNV_HOST_SANITIZE=OFF".to_owned());
    args.push(format!("-DNV_MODULES={}", modules.join(";")));
    if is_macos_host {
        push_apple_clang_pins(&mut args);
    }
    if profile.is_size_opt() || (profile.is_release() && shell == HostShell::Macos) {
        let strip_target = match shell {
            HostShell::Macos => CmakeDeadStripTarget::Apple,
            HostShell::Windows => CmakeDeadStripTarget::WindowsMsvc,
            _ => CmakeDeadStripTarget::LinuxOrAndroid,
        };
        push_cmake_dead_strip_args(&mut args, strip_target);
    }
    if profile.is_release() && shell == HostShell::Macos {
        args.push("-DNV_ALLOW_PRIVATE_APIS=OFF".to_owned());
        args.push("-DCMAKE_C_FLAGS=-DNV_ALLOW_PRIVATE_APIS=0".to_owned());
        args.push("-DCMAKE_CXX_FLAGS=-DNV_ALLOW_PRIVATE_APIS=0".to_owned());
        args.push("-DCMAKE_OBJC_FLAGS=-DNV_ALLOW_PRIVATE_APIS=0".to_owned());
        args.push("-DCMAKE_OBJCXX_FLAGS=-DNV_ALLOW_PRIVATE_APIS=0".to_owned());
    }
    if shell == HostShell::Windows
        && let Some((dll, implib)) = win_a11y
    {
        args.push(format!("-DNV_A11Y_WIN_PREBUILT_DLL={}", dll.display()));
        args.push(format!("-DNV_A11Y_WIN_PREBUILT_IMPLIB={}", implib.display()));
    }
    args
}

/// Checks an existing `CMakeCache.txt` in `build_dir`: wipes `build_dir` when
/// `CMAKE_HOME_DIRECTORY` points to a different source directory OR `CMAKE_GENERATOR` mismatches
/// the selected generator. Returns `Ok(true)` when a stale cache was cleared.
pub(crate) fn reset_stale_cmake_cache(
    build_dir: &Path,
    expected_source_dir: &Path,
    expected_generator: Option<&str>,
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
    let src_mismatch = cached_src.is_some_and(|raw| {
        let cached_path = Path::new(raw);
        let same = cached_path == expected_source_dir
            || (fs::canonicalize(cached_path).ok() == fs::canonicalize(expected_source_dir).ok()
                && fs::canonicalize(expected_source_dir).is_ok());
        !same
    });
    let cached_gen = text
        .lines()
        .find_map(|line| line.strip_prefix("CMAKE_GENERATOR:INTERNAL="))
        .map(str::trim);
    let gen_mismatch = match (expected_generator, cached_gen) {
        (Some(want), Some(have)) => !want.eq_ignore_ascii_case(have),
        (None, Some(have)) => have.eq_ignore_ascii_case("Ninja"),
        _ => false,
    };
    if src_mismatch || gen_mismatch {
        fs::remove_dir_all(build_dir).map_err(|e| {
            format!("failed to clear stale CMake build dir '{}': {e}", build_dir.display())
        })?;
        return Ok(true);
    }
    Ok(false)
}

/// Decides whether `-G Ninja` should be used: on Windows MSVC, requires `cl.exe` on `PATH` so
/// builds outside a Visual Studio Developer Prompt fall back cleanly to the VS generator.
pub(crate) fn should_use_ninja_for_host(
    is_windows_msvc: bool,
    has_ninja: bool,
    has_cl_on_path: bool,
) -> bool {
    if is_windows_msvc { has_ninja && has_cl_on_path } else { has_ninja }
}

pub(crate) fn expected_cmake_generator(use_ninja: bool) -> Option<&'static str> {
    use_ninja.then_some("Ninja")
}

fn has_tool_on_path(bin: &str, arg: &str) -> bool {
    Command::new(bin).arg(arg).output().map(|o| o.status.success()).unwrap_or(false)
}

pub(crate) fn has_ninja_on_path() -> bool {
    has_tool_on_path("ninja", "--version")
}

fn has_cl_on_path() -> bool {
    cfg!(all(windows, target_env = "msvc")) && Command::new("cl.exe").output().is_ok()
}

/// Builds the deterministic `cmake --build` argument list (shared between live builds and `--dry-run`).
pub(crate) fn cmake_build_args(
    build_dir: &Path,
    target_name: &str,
    profile: BuildProfile,
    multi_config: bool,
) -> Vec<String> {
    let mut args = vec![
        "--build".to_owned(),
        build_dir.display().to_string(),
        "--target".to_owned(),
        target_name.to_owned(),
    ];
    if multi_config {
        args.push("--config".to_owned());
        args.push(cmake_build_type(profile).to_owned());
    }
    args.push("--parallel".to_owned());
    args
}

/// Locates the compiled CMake shell executable across single-config and multi-config build layouts.
pub(crate) fn locate_cmake_shell_binary(
    build_dir: &Path,
    target_name: &str,
    profile: BuildProfile,
    exe_suffix: &str,
) -> Option<PathBuf> {
    let filename = format!("{target_name}{exe_suffix}");
    let config = cmake_build_type(profile);
    let candidates = [build_dir.join(&filename), build_dir.join(config).join(&filename)];
    candidates.into_iter().find(|p| p.is_file())
}

/// Shared Cargo [`BuildArtifactSpec`] for prebuilding `nativeview-runtime` (`nv_runtime`) as a
/// staticlib for any host or cross-compilation target (desktop, Android, iOS).
#[allow(clippy::too_many_arguments)]
pub(crate) fn runtime_staticlib_spec(
    sdk_root: &Path, target_dir: &Path, target_triple: Option<&str>, profile: BuildProfile,
    wire_enabled: bool, env: BTreeMap<String, String>, expected_suffix: &str,
) -> BuildArtifactSpec {
    BuildArtifactSpec {
        manifest_path: Some(sdk_root.join("Cargo.toml")), working_dir: sdk_root.to_path_buf(),
        package: "nativeview-runtime".to_owned(), package_id: String::new(),
        artifact_name: "nv_runtime".to_owned(), kind: ArtifactKind::Staticlib,
        crate_type_override: Some("staticlib"), target_triple: target_triple.map(str::to_owned),
        no_default_features: !wire_enabled, features: Vec::new(), profile, custom_profile: None,
        locked: sdk_root.join("Cargo.lock").is_file(), target_dir: Some(target_dir.to_path_buf()),
        env, expected_suffix: expected_suffix.to_owned(),
    }
}

pub(crate) fn prebuild_runtime_spec(
    sdk_root: &Path, target_dir: &Path, profile: BuildProfile, wire_enabled: bool, is_windows_msvc: bool,
) -> BuildArtifactSpec {
    runtime_staticlib_spec(sdk_root, target_dir, None, profile, wire_enabled, BTreeMap::new(), staticlib_suffix_for_windows_msvc(is_windows_msvc))
}

pub(crate) fn prebuild_win_a11y_spec(
    sdk_root: &Path,
    target_dir: &Path,
    profile: BuildProfile,
) -> BuildArtifactSpec {
    BuildArtifactSpec {
        manifest_path: Some(sdk_root.join("Cargo.toml")),
        working_dir: sdk_root.to_path_buf(),
        package: "nativeview-accessibility-windows".to_owned(),
        package_id: String::new(),
        artifact_name: "nativeview_accessibility_windows".to_owned(),
        kind: ArtifactKind::Cdylib,
        crate_type_override: Some("cdylib"),
        target_triple: None,
        no_default_features: false,
        features: Vec::new(),
        profile,
        custom_profile: None,
        locked: sdk_root.join("Cargo.lock").is_file(),
        target_dir: Some(target_dir.to_path_buf()),
        env: BTreeMap::new(),
        expected_suffix: ".dll".to_owned(),
    }
}

pub(crate) fn select_windows_implib(
    siblings: &[PathBuf],
    dll_dir: &Path,
    is_msvc: bool,
) -> Option<PathBuf> {
    let preferred_order = if is_msvc {
        [".dll.lib", ".dll.a"]
    } else {
        [".dll.a", ".dll.lib"]
    };
    for suffix in preferred_order {
        if let Some(hit) = siblings.iter().find(|p| p.to_string_lossy().ends_with(suffix) && p.is_file()) {
            return Some(hit.clone());
        }
    }
    let disk_order = if is_msvc {
        ["nativeview_accessibility_windows.dll.lib", "libnativeview_accessibility_windows.dll.a"]
    } else {
        ["libnativeview_accessibility_windows.dll.a", "nativeview_accessibility_windows.dll.lib"]
    };
    disk_order.into_iter().map(|n| dll_dir.join(n)).find(|p| p.is_file())
}

fn prebuild_nv_runtime(
    sdk_root: &NvSdkRoot,
    target_dir: &Path,
    profile: BuildProfile,
    wire_enabled: bool,
) -> Result<PathBuf, String> {
    if sdk_root.is_packaged_sdk() {
        let triple = crate::cargo_env::host_target_triple()
            .ok_or_else(|| "could not determine host target triple via `rustc -vV`".to_owned())?;
        return crate::cargo_env::sdk::resolve_prebuilt_runtime_lib(sdk_root, triple)?
            .ok_or_else(|| {
                format!(
                    "packaged SDK at '{}' does not provide a prebuilt `libnv_runtime` for '{triple}' (reinstall with `nv sdk install --force`)",
                    sdk_root.path().display()
                )
            });
    }
    let spec = prebuild_runtime_spec(
        sdk_root.path(),
        target_dir,
        profile,
        wire_enabled,
        cfg!(all(windows, target_env = "msvc")),
    );
    build_artifact(&spec)
}

fn prebuild_windows_a11y(
    sdk_root: &NvSdkRoot,
    target_dir: &Path,
    profile: BuildProfile,
) -> Result<Option<(PathBuf, PathBuf)>, String> {
    if sdk_root.is_packaged_sdk() {
        let triple = crate::cargo_env::host_target_triple().unwrap_or("x86_64-pc-windows-msvc");
        return crate::cargo_env::sdk::resolve_prebuilt_win_a11y(sdk_root, triple);
    }
    let (dll, siblings) =
        build_artifact_with_siblings(&prebuild_win_a11y_spec(sdk_root.path(), target_dir, profile))?;
    let dir = dll.parent().unwrap_or(target_dir);
    let implib = select_windows_implib(&siblings, dir, cfg!(target_env = "msvc")).ok_or_else(|| {
        format!(
            "built '{}' but neither nativeview_accessibility_windows.dll.lib nor libnativeview_accessibility_windows.dll.a was found in '{}'",
            dll.display(),
            dir.display()
        )
    })?;
    Ok(Some((dll, implib)))
}

/// Builds the deterministic Cargo [`BuildArtifactSpec`] for a Rust-built host shell
/// (`HostShell::Skia` -> `nativeview-skia-shell`, `HostShell::Tui` -> `nativeview-tui-shell`).
pub(crate) fn cargo_host_shell_spec(
    sdk_root: &Path,
    target_dir: &Path,
    shell: HostShell,
    profile: BuildProfile,
) -> Option<BuildArtifactSpec> {
    let pkg = shell.cargo_shell_package()?;
    Some(BuildArtifactSpec {
        manifest_path: Some(sdk_root.join("Cargo.toml")),
        working_dir: sdk_root.to_path_buf(),
        package: pkg.to_owned(),
        package_id: String::new(),
        artifact_name: pkg.to_owned(),
        kind: ArtifactKind::Bin,
        crate_type_override: None,
        target_triple: None,
        no_default_features: false,
        features: Vec::new(),
        profile,
        custom_profile: None,
        locked: sdk_root.join("Cargo.lock").is_file(),
        target_dir: Some(target_dir.to_path_buf()),
        env: BTreeMap::new(),
        expected_suffix: std::env::consts::EXE_SUFFIX.to_owned(),
    })
}

fn build_cargo_host_shell(
    sdk_root: &NvSdkRoot,
    target_dir: &Path,
    shell: HostShell,
    profile: BuildProfile,
) -> Result<BuiltHostShell, String> {
    let pkg = shell
        .cargo_shell_package()
        .ok_or_else(|| format!("shell '{}' is not a Cargo host shell", shell.as_str()))?;
    let binary_path = if sdk_root.is_packaged_sdk() {
        let triple = crate::cargo_env::host_target_triple()
            .ok_or_else(|| "could not determine host target triple via `rustc -vV`".to_owned())?;
        let prebuilt = match shell {
            HostShell::Skia => crate::cargo_env::sdk::resolve_prebuilt_skia_shell(sdk_root, triple)?,
            HostShell::Tui => crate::cargo_env::sdk::resolve_prebuilt_tui_shell(sdk_root, triple)?,
            _ => None,
        };
        prebuilt.ok_or_else(|| {
            let label = if shell == HostShell::Skia { "nv-skia-shell" } else { pkg };
            format!(
                "packaged SDK at '{}' does not provide a prebuilt `{label}` for '{triple}' (reinstall with `nv sdk install --force`)",
                sdk_root.path().display()
            )
        })?
    } else {
        let spec = cargo_host_shell_spec(sdk_root.path(), target_dir, shell, profile)
            .ok_or_else(|| format!("shell '{}' is not a Cargo host shell", shell.as_str()))?;
        println!("==> Building host shell '{pkg}'...");
        build_artifact(&spec)?
    };
    let runtime_libs = crate::build::package::inventory::collect_staged_runtime_libs(&binary_path, &[]);
    Ok(BuiltHostShell { binary_path, a11y_dll_path: None, runtime_libs })
}

/// Ensures the requested host shell binary is built in the shared cache (zero recursive Cargo
/// from CMake). When `static_app` is `Some((archive_path, cache_key))`, links the unified
/// runtime+app `staticlib` with `-DNV_STATIC_APP=1` in an app-isolated cache directory.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ensure_host_shell(
    sdk_root: &NvSdkRoot,
    target_dir: &Path,
    shell: HostShell,
    profile: BuildProfile,
    wire_enabled: bool,
    modules: &[String],
    static_app: Option<(&Path, &str)>,
) -> Result<BuiltHostShell, String> {
    if shell.cargo_shell_package().is_some() {
        return build_cargo_host_shell(sdk_root, target_dir, shell, profile);
    }

    let host_dir = shell.cmake_host_dir().ok_or_else(|| format!("shell '{}' has no CMake host directory", shell.as_str()))?;
    let target_name = shell.cmake_target_name().ok_or_else(|| format!("shell '{}' has no CMake target", shell.as_str()))?;
    let source_dir = sdk_root.path().join("hosts").join(host_dir);
    if !source_dir.join("CMakeLists.txt").is_file() {
        return Err(format!("missing host CMakeLists.txt at '{}'", source_dir.display()));
    }

    println!("==> Ensuring generated ABI headers...");
    crate::codegen::ensure_sdk_abi_headers(sdk_root)?;

    let static_app_key = static_app.map(|(_, key)| key);
    let runtime_lib = match static_app {
        Some((lib, _)) => lib.to_path_buf(),
        None => {
            println!("==> Resolving nativeview-runtime staticlib...");
            prebuild_nv_runtime(sdk_root, target_dir, profile, wire_enabled)?
        }
    };
    let win_a11y = if shell == HostShell::Windows {
        println!("==> Resolving nativeview-accessibility-windows cdylib...");
        prebuild_windows_a11y(sdk_root, target_dir, profile)?
    } else {
        None
    };

    let build_dir = host_cache_dir(target_dir, shell, profile, wire_enabled, static_app_key, modules);
    let use_ninja = should_use_ninja_for_host(
        cfg!(all(windows, target_env = "msvc")),
        has_ninja_on_path(),
        has_cl_on_path(),
    );
    reset_stale_cmake_cache(&build_dir, &source_dir, expected_cmake_generator(use_ninja))?;
    let cfg_args = cmake_configure_args(
        &source_dir, &build_dir, shell, profile, modules, &runtime_lib,
        static_app_key.is_some(), win_a11y.as_ref().map(|(d, i)| (d.as_path(), i.as_path())),
        use_ninja, cfg!(target_os = "macos"),
    );
    println!("==> Configuring '{target_name}' (modules={})...", modules_cache_key(modules));
    let cfg_status = Command::new("cmake").args(&cfg_args).status()
        .map_err(|e| format!("failed to run `cmake` configure: {e}"))?;
    if !cfg_status.success() {
        return Err(format!("`cmake` configure for '{target_name}' failed with {cfg_status}"));
    }

    println!("==> Building '{target_name}'...");
    let build_args = cmake_build_args(&build_dir, target_name, profile, cfg!(windows) && !use_ninja);
    let build_status = Command::new("cmake").args(&build_args).status()
        .map_err(|e| format!("failed to run `cmake --build`: {e}"))?;
    if !build_status.success() {
        return Err(format!("`cmake --build` for '{target_name}' failed with {build_status}"));
    }

    let binary_path = locate_cmake_shell_binary(&build_dir, target_name, profile, std::env::consts::EXE_SUFFIX)
        .ok_or_else(|| format!("CMake build succeeded but '{target_name}' was not found under '{}'", build_dir.display()))?;
    let a11y_dll_path = win_a11y.map(|(d, _)| d);
    let mut runtime_libs = crate::build::package::inventory::collect_staged_runtime_libs(&binary_path, &[]);
    if let Some(ref a11y) = a11y_dll_path
        && !runtime_libs.iter().any(|p| p.file_name() == a11y.file_name())
    {
        runtime_libs.push(a11y.clone());
    }
    runtime_libs.sort();
    Ok(BuiltHostShell { binary_path, a11y_dll_path, runtime_libs })
}
