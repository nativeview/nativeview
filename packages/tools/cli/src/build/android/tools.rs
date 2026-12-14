//! Android SDK, NDK, build-tools, `adb`, and Ninja discovery.

use std::cmp::Ordering;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) use super::jdk::{
    apply_jdk_env, discover_jdk, jdk_env_map, jdk_tool, JdkRequirement, SelectedJdk,
};
#[cfg(test)]
pub(crate) use super::jdk::{parse_java_version_output, select_jdk, JavaVersionInfo, JdkProbe};
use crate::build::host_cache::has_ninja_on_path;

/// Resolved Ninja generator availability for Android NDK CMake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NinjaLocation {
    OnPath,
    Bundled(PathBuf),
    Missing,
}

/// Resolved Android NDK LLVM toolchain paths for `aarch64-linux-android`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NdkTools {
    pub ndk_dir: PathBuf,
    pub toolchain_cmake: PathBuf,
    pub clang_aa64: PathBuf,
    pub ar: PathBuf,
    pub libcxx_shared: PathBuf,
}

/// Resolved Android SDK `build-tools` executables (`aapt2`, `d8`, `zipalign`, `apksigner`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AndroidBuildTools {
    pub dir: PathBuf,
    pub aapt2: PathBuf,
    pub d8: PathBuf,
    pub zipalign: PathBuf,
    pub apksigner: PathBuf,
}

/// Complete resolved Android toolchain for a build invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AndroidToolchain {
    pub sdk_root: PathBuf,
    pub ndk: NdkTools,
    pub build_tools: Option<AndroidBuildTools>,
    pub android_jar: Option<PathBuf>,
    pub jdk: SelectedJdk,
}

/// Natural numeric version key that ranks prereleases (`35.0.0-rc1`) LOWER than stable (`35.0.0`)
/// while ranking trailing numeric components higher (`android-36.1` > `android-36` > `android-9`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VerSeg<'a> {
    Num(u64),
    Text(&'a str),
}

fn cmp_ascii_ignore_case(a: &str, b: &str) -> Ordering {
    a.bytes()
        .map(|c| c.to_ascii_lowercase())
        .cmp(b.bytes().map(|c| c.to_ascii_lowercase()))
}

impl Ord for VerSeg<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Num(a), Self::Num(b)) => a.cmp(b),
            (Self::Num(_), Self::Text(_)) => Ordering::Greater,
            (Self::Text(_), Self::Num(_)) => Ordering::Less,
            (Self::Text(a), Self::Text(b)) => cmp_ascii_ignore_case(a, b),
        }
    }
}

impl PartialOrd for VerSeg<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn split_prerelease(name: &str) -> (&str, Option<&str>) {
    let bytes = name.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b'-'
            && idx > 0
            && bytes[idx - 1].is_ascii_digit()
            && bytes.get(idx + 1).is_some_and(u8::is_ascii_alphabetic)
        {
            return (&name[..idx], Some(&name[idx + 1..]));
        }
    }
    (name, None)
}

fn parse_version_segs(s: &str) -> impl Iterator<Item = VerSeg<'_>> {
    s.split(['.', '-', '_']).filter(|p| !p.is_empty()).map(|p| match p.parse::<u64>() {
        Ok(n) => VerSeg::Num(n),
        Err(_) => VerSeg::Text(p),
    })
}

pub(crate) fn compare_version_names(a: &str, b: &str) -> Ordering {
    let (base_a, pre_a) = split_prerelease(a);
    let (base_b, pre_b) = split_prerelease(b);
    parse_version_segs(base_a)
        .cmp(parse_version_segs(base_b))
        .then_with(|| match (pre_a, pre_b) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(pa), Some(pb)) => parse_version_segs(pa).cmp(parse_version_segs(pb)),
        })
        .then_with(|| a.cmp(b))
}

fn find_latest_subdir(
    base: &Path,
    prefix: Option<&str>,
    predicate: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let entries = fs::read_dir(base).ok()?;
    let mut matched: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(pfx) = prefix
            && !name.starts_with(pfx)
        {
            continue;
        }
        if predicate(&path) {
            matched.push((name, path));
        }
    }
    matched.sort_by(|(a, _), (b, _)| compare_version_names(a, b));
    matched.pop().map(|(_, p)| p)
}

pub(crate) fn tool_bin(dir: &Path, name: &str) -> PathBuf {
    if cfg!(windows) {
        for ext in [".exe", ".bat", ".cmd"] {
            let cand = dir.join(format!("{name}{ext}"));
            if cand.is_file() {
                return cand;
            }
        }
    }
    dir.join(name)
}

pub(crate) fn is_executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).map(|m| m.permissions().mode() & 0o111 != 0).unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

pub(crate) fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
}

pub(crate) fn detect_android_sdk_root_from(
    android_home: Option<&Path>,
    android_sdk_root: Option<&Path>,
    home: Option<&Path>,
) -> Result<PathBuf, String> {
    for cand in [android_home, android_sdk_root].into_iter().flatten() {
        if cand.is_dir() {
            return Ok(cand.to_path_buf());
        }
    }
    if let Some(h) = home {
        for rel in ["Library/Android/sdk", "Android/Sdk", "AppData/Local/Android/Sdk"] {
            let p = h.join(rel);
            if p.is_dir() {
                return Ok(p);
            }
        }
    }
    Err(
        "Android SDK not found; set ANDROID_HOME (or ANDROID_SDK_ROOT) or install the Android SDK"
            .to_owned(),
    )
}

pub(crate) fn detect_android_sdk_root() -> Result<PathBuf, String> {
    let env_home = env::var_os("ANDROID_HOME").map(PathBuf::from).filter(|p| !p.as_os_str().is_empty());
    let env_sdk = env::var_os("ANDROID_SDK_ROOT")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty());
    let home = home_dir();
    detect_android_sdk_root_from(env_home.as_deref(), env_sdk.as_deref(), home.as_deref())
}

pub(crate) fn detect_android_ndk(sdk_root: &Path, env_ndk_home: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(ndk) = env_ndk_home
        && ndk.is_dir()
    {
        return Ok(ndk.to_path_buf());
    }
    find_latest_subdir(&sdk_root.join("ndk"), None, |d| {
        d.join("build/cmake/android.toolchain.cmake").is_file()
    })
    .ok_or_else(|| {
        format!(
            "Android NDK not found under '{}' (or ANDROID_NDK_HOME)",
            sdk_root.join("ndk").display()
        )
    })
}

/// Probes Ninja on `PATH` first, then falls back to Android SDK's bundled `<sdk>/cmake/*/bin/ninja`.
pub(crate) fn detect_ninja_for_android(sdk_root: &Path) -> NinjaLocation {
    if has_ninja_on_path() {
        return NinjaLocation::OnPath;
    }
    if let Some(ninja) = find_bundled_sdk_ninja(sdk_root, cfg!(windows)) {
        return NinjaLocation::Bundled(ninja);
    }
    NinjaLocation::Missing
}

pub(crate) fn find_bundled_sdk_ninja(sdk_root: &Path, is_windows: bool) -> Option<PathBuf> {
    let bin_name = if is_windows { "ninja.exe" } else { "ninja" };
    let cmake_dir = find_latest_subdir(&sdk_root.join("cmake"), None, |d| {
        let cand = d.join("bin").join(bin_name);
        if is_windows { cand.is_file() } else { is_executable_file(&cand) }
    })?;
    Some(cmake_dir.join("bin").join(bin_name))
}

pub(crate) fn resolve_ndk_tools(ndk_dir: &Path, min_sdk: u32) -> Result<NdkTools, String> {
    let toolchain_cmake = ndk_dir.join("build/cmake/android.toolchain.cmake");
    if !toolchain_cmake.is_file() {
        return Err(format!(
            "NDK CMake toolchain file missing: '{}'",
            toolchain_cmake.display()
        ));
    }
    let prebuilt_root = ndk_dir.join("toolchains/llvm/prebuilt");
    let host_prefix = match env::consts::OS {
        "macos" => "darwin-",
        "linux" => "linux-",
        "windows" => "windows-",
        _ => "",
    };
    let prebuilt_dir = find_latest_subdir(&prebuilt_root, Some(host_prefix), |d| d.join("bin").is_dir())
        .or_else(|| find_latest_subdir(&prebuilt_root, None, |d| d.join("bin").is_dir()))
        .ok_or_else(|| {
            format!("NDK LLVM prebuilt toolchain not found under '{}'", prebuilt_root.display())
        })?;

    let bin_dir = prebuilt_dir.join("bin");
    let clang_aa64 = locate_ndk_clang_in(&bin_dir, "aarch64-linux-android", min_sdk, cfg!(windows))?;
    let ar = tool_bin(&bin_dir, "llvm-ar");
    if !is_executable_file(&ar) {
        return Err(format!("NDK llvm-ar not found at '{}'", ar.display()));
    }
    let libcxx_shared = prebuilt_dir.join("sysroot/usr/lib/aarch64-linux-android/libc++_shared.so");
    if !libcxx_shared.is_file() {
        return Err(format!("NDK libc++_shared.so not found at '{}'", libcxx_shared.display()));
    }

    Ok(NdkTools {
        ndk_dir: ndk_dir.to_path_buf(),
        toolchain_cmake,
        clang_aa64,
        ar,
        libcxx_shared,
    })
}

/// Locates `<target_prefix><api>-clang` (Unix) or `<target_prefix><api>-clang.cmd`
/// (Windows only — never matching the POSIX shell wrapper on Windows).
pub(crate) fn locate_ndk_clang_in(
    bin_dir: &Path,
    target_prefix: &str,
    min_sdk: u32,
    is_windows: bool,
) -> Result<PathBuf, String> {
    let suffix = if is_windows { "-clang.cmd" } else { "-clang" };
    let file_ok = |p: &Path| if is_windows { p.is_file() } else { is_executable_file(p) };
    let exact = bin_dir.join(format!("{target_prefix}{min_sdk}{suffix}"));
    if file_ok(&exact) {
        return Ok(exact);
    }
    let mut apis: Vec<(u32, PathBuf)> = Vec::new();
    if let Ok(entries) = fs::read_dir(bin_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(rest) = name.strip_prefix(target_prefix)
                && let Some(api_str) = rest.strip_suffix(suffix)
                && let Ok(api) = api_str.parse::<u32>()
                && file_ok(&entry.path())
            {
                apis.push((api, entry.path()));
            }
        }
    }
    apis.sort_by_key(|(api, _)| *api);
    if let Some((_, p)) = apis.iter().rev().find(|(api, _)| *api <= min_sdk) {
        return Ok(p.clone());
    }
    if let Some((_, p)) = apis.first() {
        return Ok(p.clone());
    }
    Err(format!(
        "NDK clang wrapper '{target_prefix}{min_sdk}{suffix}' not found in '{}'",
        bin_dir.display()
    ))
}

pub(crate) fn detect_build_tools(sdk_root: &Path) -> Result<AndroidBuildTools, String> {
    let dir = find_latest_subdir(&sdk_root.join("build-tools"), None, |d| {
        is_executable_file(&tool_bin(d, "aapt2"))
            && is_executable_file(&tool_bin(d, "d8"))
            && is_executable_file(&tool_bin(d, "zipalign"))
            && is_executable_file(&tool_bin(d, "apksigner"))
    })
    .ok_or_else(|| {
        format!(
            "Android build-tools (aapt2, d8, zipalign, apksigner) not found under '{}'",
            sdk_root.join("build-tools").display()
        )
    })?;
    Ok(AndroidBuildTools {
        aapt2: tool_bin(&dir, "aapt2"),
        d8: tool_bin(&dir, "d8"),
        zipalign: tool_bin(&dir, "zipalign"),
        apksigner: tool_bin(&dir, "apksigner"),
        dir,
    })
}

pub(crate) fn detect_android_jar(sdk_root: &Path) -> Result<PathBuf, String> {
    let platform = find_latest_subdir(&sdk_root.join("platforms"), Some("android-"), |d| {
        d.join("android.jar").is_file()
    })
    .ok_or_else(|| {
        format!(
            "Android platform android.jar not found under '{}'",
            sdk_root.join("platforms").display()
        )
    })?;
    Ok(platform.join("android.jar"))
}

pub(crate) fn detect_adb(sdk_root: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(sdk) = sdk_root {
        let cand = tool_bin(&sdk.join("platform-tools"), "adb");
        if is_executable_file(&cand) {
            return Ok(cand);
        }
    }
    if Command::new("adb").arg("version").output().is_ok_and(|o| o.status.success()) {
        return Ok(PathBuf::from("adb"));
    }
    Err("`adb` not found under $ANDROID_HOME/platform-tools or PATH".to_owned())
}

impl AndroidToolchain {
    /// Discovers Android SDK, NDK, JDK, and (when `need_view_tools` is true) `build-tools` + `android.jar`.
    pub(crate) fn discover(
        min_sdk: u32,
        need_view_tools: bool,
        jdk_req: JdkRequirement,
    ) -> Result<Self, String> {
        let sdk_root = detect_android_sdk_root()?;
        let env_ndk = env::var_os("ANDROID_NDK_HOME")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty());
        let ndk_dir = detect_android_ndk(&sdk_root, env_ndk.as_deref())?;
        let ndk = resolve_ndk_tools(&ndk_dir, min_sdk)?;
        let jdk = discover_jdk(jdk_req)?;
        let (build_tools, android_jar) = if need_view_tools {
            (Some(detect_build_tools(&sdk_root)?), Some(detect_android_jar(&sdk_root)?))
        } else {
            (None, None)
        };
        Ok(Self { sdk_root, ndk, build_tools, android_jar, jdk })
    }
}
