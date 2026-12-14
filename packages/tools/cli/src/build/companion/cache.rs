//! Companion CMake cache-dir and configure-argument builders.

use std::path::{Path, PathBuf};

use super::CMAKE_ENABLE_COMPANION_FLAG;
use crate::build::apple::ios_bundle::{ios_sim_cmake_configure_args, ios_sim_host_cache_dir};
use crate::build::apple::ios_device::{
    ios_static_host_cache_dir, ios_static_host_cmake_configure_args,
};
use crate::build::host_cache::{cmake_configure_args, host_cache_dir, HostShell};
use crate::cargo_env::BuildProfile;

/// Companion CMake cache directory for desktop shells (`companion-<shell>-<profile>-<modules>`).
pub(crate) fn companion_host_cache_dir(
    target_dir: &Path,
    shell: HostShell,
    release: bool,
    modules: &[String],
) -> PathBuf {
    let base = host_cache_dir(
        target_dir,
        shell,
        BuildProfile::from_release(release, false),
        true,
        None,
        modules,
    );
    let leaf = base.file_name().and_then(|n| n.to_str()).unwrap_or("host");
    target_dir.join("nv-hosts").join(format!("companion-{leaf}"))
}

/// Companion CMake cache directory for `ios-sim` host shell.
pub(crate) fn companion_ios_sim_cache_dir(
    target_dir: &Path,
    release: bool,
    min_ios: &str,
    modules: &[String],
) -> PathBuf {
    let base = ios_sim_host_cache_dir(
        target_dir,
        BuildProfile::from_release(release, false),
        true,
        None,
        min_ios,
        modules,
    );
    let leaf = base.file_name().and_then(|n| n.to_str()).unwrap_or("ios-sim");
    target_dir.join("nv-hosts").join(format!("companion-{leaf}"))
}

/// Companion CMake cache directory for physical iOS static host archive.
pub(crate) fn companion_ios_static_cache_dir(
    target_dir: &Path,
    sdk_name: &str,
    release: bool,
    min_ios: &str,
    modules: &[String],
) -> PathBuf {
    let base = ios_static_host_cache_dir(
        target_dir,
        sdk_name,
        BuildProfile::from_release(release, false),
        true,
        None,
        min_ios,
        modules,
    );
    let leaf = base.file_name().and_then(|n| n.to_str()).unwrap_or("ios-host");
    target_dir.join("nv-hosts").join(format!("companion-{leaf}"))
}

/// CMake configure arguments for a desktop Companion host shell (`-DNV_ENABLE_COMPANION=ON`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn companion_cmake_configure_args(
    source_dir: &Path,
    build_dir: &Path,
    shell: HostShell,
    release: bool,
    modules: &[String],
    prebuilt_companion_lib: &Path,
    win_a11y: Option<(&Path, &Path)>,
    use_ninja: bool,
    is_macos_host: bool,
) -> Vec<String> {
    let mut args = cmake_configure_args(
        source_dir,
        build_dir,
        shell,
        BuildProfile::from_release(release, false),
        modules,
        prebuilt_companion_lib,
        false,
        win_a11y,
        use_ninja,
        is_macos_host,
    );
    args.push(CMAKE_ENABLE_COMPANION_FLAG.to_owned());
    args
}

/// CMake configure arguments for an iOS Simulator Companion host shell (`-DNV_ENABLE_COMPANION=ON`).
pub(crate) fn companion_ios_sim_cmake_configure_args(
    source_dir: &Path,
    build_dir: &Path,
    release: bool,
    modules: &[String],
    prebuilt_companion_lib: &Path,
    min_ios: &str,
    use_ninja: bool,
) -> Vec<String> {
    let mut args = ios_sim_cmake_configure_args(
        source_dir,
        build_dir,
        BuildProfile::from_release(release, false),
        modules,
        prebuilt_companion_lib,
        false,
        min_ios,
        use_ninja,
    );
    args.push(CMAKE_ENABLE_COMPANION_FLAG.to_owned());
    args
}

/// CMake configure arguments for a physical iOS Companion static host (`-DNV_ENABLE_COMPANION=ON`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn companion_ios_static_cmake_configure_args(
    source_dir: &Path,
    build_dir: &Path,
    sdk_name: &str,
    release: bool,
    modules: &[String],
    prebuilt_companion_lib: &Path,
    min_ios: &str,
    use_ninja: bool,
) -> Vec<String> {
    let mut args = ios_static_host_cmake_configure_args(
        source_dir,
        build_dir,
        sdk_name,
        BuildProfile::from_release(release, false),
        modules,
        prebuilt_companion_lib,
        false,
        min_ios,
        use_ninja,
    );
    args.push(CMAKE_ENABLE_COMPANION_FLAG.to_owned());
    args
}
