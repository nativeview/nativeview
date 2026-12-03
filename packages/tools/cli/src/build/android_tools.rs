//! Android SDK, NDK, build-tools, `adb`, and HotSpot/Gradle JDK discovery.
//!
//! Automatically detects Eclipse OpenJ9 (which crashes `d8` with a Scavenger GC stack-slot
//! assertion; see `docs/UPSTREAM.md`) and incompatible JDK versions (e.g. JDK 25 under Gradle
//! 8.11.1), switching `JAVA_HOME` + `PATH` to an installed HotSpot/JBR JDK.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Parsed JVM vendor/version metadata from `java -version`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JavaVersionInfo {
    pub is_openj9: bool,
    pub major: Option<u32>,
}

/// JDK compatibility requirement for an Android build step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JdkRequirement {
    /// Any non-OpenJ9 HotSpot/JBR JDK with `javac` and `keytool` (`--shell view` / `d8` / `apksigner`).
    HotSpotAny,
    /// Non-OpenJ9 HotSpot/JBR JDK in 17..=23 (preferring 21, then 17) for Gradle 8.11.1 + AGP 8.8.2.
    HotSpotGradle,
}

/// Probed JDK installation used by pure [`select_jdk`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JdkProbe {
    pub java_home: Option<PathBuf>,
    pub info: JavaVersionInfo,
    pub has_javac_and_keytool: bool,
}

/// Chosen JDK environment for Android tooling invocations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SelectedJdk {
    pub java_home: Option<PathBuf>,
    pub switched: bool,
    pub info: JavaVersionInfo,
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

fn contains_ascii_ignore_case(haystack: &str, needle: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    !nb.is_empty() && hb.windows(nb.len()).any(|w| w.eq_ignore_ascii_case(nb))
}

/// Parses `java -version` stderr/stdout for Eclipse OpenJ9 and the Java major version.
pub(crate) fn parse_java_version_output(output: &str) -> JavaVersionInfo {
    let is_openj9 = contains_ascii_ignore_case(output, "openj9");
    let major = parse_java_major_version(output);
    JavaVersionInfo { is_openj9, major }
}

fn parse_java_major_version(output: &str) -> Option<u32> {
    for line in output.lines() {
        let Some(rest) = line.split("version \"").nth(1) else {
            continue;
        };
        let ver = rest.split('"').next().unwrap_or("");
        let mut parts = ver.split(['.', '_', '-', '+']).filter(|s| !s.is_empty());
        let first: u32 = parts.next()?.parse().ok()?;
        if first == 1 {
            return parts.next().and_then(|s| s.parse::<u32>().ok());
        }
        return Some(first);
    }
    None
}

fn gradle_major_rank(major: u32) -> u8 {
    match major {
        21 => 0,
        17 => 1,
        22 => 2,
        23 => 3,
        18..=20 => 4,
        _ => 255,
    }
}

fn probe_satisfies(probe: &JdkProbe, req: JdkRequirement) -> bool {
    if probe.info.is_openj9 {
        return false;
    }
    match req {
        JdkRequirement::HotSpotAny => probe.has_javac_and_keytool,
        JdkRequirement::HotSpotGradle => {
            probe.info.major.is_some_and(|m| (17..=23).contains(&m))
        }
    }
}

/// Pure selector picking either the active default JVM or the best installed HotSpot/JBR JDK.
pub(crate) fn select_jdk(
    default_probe: Option<&JdkProbe>,
    candidates: &[JdkProbe],
    req: JdkRequirement,
) -> Result<SelectedJdk, String> {
    if let Some(def) = default_probe
        && probe_satisfies(def, req)
    {
        return Ok(SelectedJdk {
            java_home: def.java_home.clone(),
            switched: false,
            info: def.info.clone(),
        });
    }

    let chosen = match req {
        JdkRequirement::HotSpotAny => candidates
            .iter()
            .find(|c| c.java_home.is_some() && probe_satisfies(c, req)),
        JdkRequirement::HotSpotGradle => candidates
            .iter()
            .filter(|c| c.java_home.is_some() && probe_satisfies(c, req))
            .min_by_key(|c| {
                let m = c.info.major.unwrap_or(0);
                (gradle_major_rank(m), std::cmp::Reverse(m))
            }),
    };

    if let Some(hit) = chosen {
        return Ok(SelectedJdk {
            java_home: hit.java_home.clone(),
            switched: true,
            info: hit.info.clone(),
        });
    }

    let default_desc = match default_probe {
        Some(p) if p.info.is_openj9 => "Eclipse OpenJ9".to_owned(),
        Some(p) => format!(
            "JDK {}",
            p.info.major.map_or_else(|| "unknown".to_owned(), |m| m.to_string())
        ),
        None => "none on PATH".to_owned(),
    };
    match req {
        JdkRequirement::HotSpotAny => Err(format!(
            "default JVM ({default_desc}) cannot run Android d8/javac (OpenJ9 crashes d8; see docs/UPSTREAM.md) and no HotSpot/JBR JDK with javac+keytool was found; install Temurin 21 or Android Studio JBR or set JAVA_HOME"
        )),
        JdkRequirement::HotSpotGradle => Err(format!(
            "default JVM ({default_desc}) is incompatible with Gradle 8.11.1 / AGP 8.8.2 (requires HotSpot/JBR JDK 17..23, not OpenJ9 or JDK 25+); install Temurin 21 or Android Studio JBR or set JAVA_HOME"
        )),
    }
}

/// Natural numeric version key (`"28.2.13676358"` > `"27.1.12297006"`, `"android-36.1"` > `"android-36"`).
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

fn parse_version_segs(s: &str) -> impl Iterator<Item = VerSeg<'_>> {
    s.split(['.', '-', '_']).filter(|p| !p.is_empty()).map(|p| match p.parse::<u64>() {
        Ok(n) => VerSeg::Num(n),
        Err(_) => VerSeg::Text(p),
    })
}

pub(crate) fn compare_version_names(a: &str, b: &str) -> Ordering {
    parse_version_segs(a).cmp(parse_version_segs(b)).then_with(|| a.cmp(b))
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

fn tool_bin(dir: &Path, name: &str) -> PathBuf {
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

fn is_executable_file(path: &Path) -> bool {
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

fn probe_java_binary(java_bin: &Path, java_home: Option<PathBuf>) -> Option<JdkProbe> {
    let out = Command::new(java_bin).arg("-version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let info = parse_java_version_output(&combined);
    let has_javac_and_keytool = match &java_home {
        Some(home) => {
            let bin = home.join("bin");
            is_executable_file(&tool_bin(&bin, "javac"))
                && is_executable_file(&tool_bin(&bin, "keytool"))
        }
        None => {
            Command::new("javac").arg("-version").output().is_ok_and(|o| o.status.success())
                && Command::new("keytool").arg("-help").output().is_ok()
        }
    };
    Some(JdkProbe { java_home, info, has_javac_and_keytool })
}

fn collect_jvm_homes(dir: &Path, macos_bundle_layout: bool) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let home = if macos_bundle_layout {
            entry.path().join("Contents/Home")
        } else {
            entry.path()
        };
        if home.join("bin").is_dir() {
            dirs.push((name, home));
        }
    }
    dirs.sort_by(|(a, _), (b, _)| compare_version_names(b, a));
    dirs.into_iter().map(|(_, p)| p).collect()
}

pub(crate) fn discover_jdk(req: JdkRequirement) -> Result<SelectedJdk, String> {
    let env_java_home = env::var_os("JAVA_HOME")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty());

    let default_probe = if let Some(home) = &env_java_home {
        probe_java_binary(&tool_bin(&home.join("bin"), "java"), Some(home.clone()))
            .or_else(|| probe_java_binary(Path::new("java"), None))
    } else {
        probe_java_binary(Path::new("java"), None)
    };

    let mut candidate_homes: Vec<PathBuf> = Vec::new();
    if let Some(home) = &env_java_home {
        candidate_homes.push(home.clone());
    }
    candidate_homes.push(PathBuf::from("/Applications/Android Studio.app/Contents/jbr/Contents/Home"));
    candidate_homes.extend(collect_jvm_homes(Path::new("/Library/Java/JavaVirtualMachines"), true));
    if let Some(home) = home_dir() {
        candidate_homes.extend(collect_jvm_homes(
            &home.join("Library/Java/JavaVirtualMachines"),
            true,
        ));
    }
    for brew_jdk in [
        "/opt/homebrew/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home",
        "/opt/homebrew/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home",
        "/usr/local/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home",
        "/usr/local/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home",
    ] {
        candidate_homes.push(PathBuf::from(brew_jdk));
    }
    candidate_homes.extend(collect_jvm_homes(Path::new("/usr/lib/jvm"), false));

    let mut seen = HashSet::new();
    let mut probes = Vec::new();
    for home in candidate_homes {
        let java_bin = tool_bin(&home.join("bin"), "java");
        if !is_executable_file(&java_bin) {
            continue;
        }
        let key = fs::canonicalize(&home).unwrap_or_else(|_| home.clone());
        if !seen.insert(key) {
            continue;
        }
        if let Some(probe) = probe_java_binary(&java_bin, Some(home)) {
            probes.push(probe);
        }
    }

    select_jdk(default_probe.as_ref(), &probes, req)
}

/// Applies the selected JDK's `JAVA_HOME` and prepends `<JAVA_HOME>/bin` to `PATH` on `cmd`.
pub(crate) fn apply_jdk_env(cmd: &mut Command, jdk: &SelectedJdk) {
    if let Some(home) = &jdk.java_home {
        cmd.env("JAVA_HOME", home);
        let bin = home.join("bin");
        let existing = env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![bin];
        paths.extend(env::split_paths(&existing));
        if let Ok(joined) = env::join_paths(paths) {
            cmd.env("PATH", joined);
        }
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
    let clang_aa64 = locate_ndk_clang(&bin_dir, min_sdk)?;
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

fn locate_ndk_clang(bin_dir: &Path, min_sdk: u32) -> Result<PathBuf, String> {
    let exact = tool_bin(bin_dir, &format!("aarch64-linux-android{min_sdk}-clang"));
    if is_executable_file(&exact) {
        return Ok(exact);
    }
    // Fall back to the highest API <= min_sdk, else the lowest API >= min_sdk.
    let mut apis: Vec<(u32, PathBuf)> = Vec::new();
    if let Ok(entries) = fs::read_dir(bin_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let stripped = name
                .strip_prefix("aarch64-linux-android")
                .and_then(|s| s.strip_suffix("-clang").or_else(|| s.strip_suffix("-clang.cmd")));
            if let Some(api_str) = stripped
                && let Ok(api) = api_str.parse::<u32>()
                && is_executable_file(&entry.path())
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
        "NDK clang wrapper 'aarch64-linux-android{min_sdk}-clang' not found in '{}'",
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
