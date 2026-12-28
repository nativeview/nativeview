//! Fast local Android APK runner via Google's `android apksim` (`droidsim`) on macOS arm64 and
//! Linux x86_64 — runs an Android APK natively without booting an AVD/emulator.

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::run::extract_pair_token;
use super::tools::is_executable_file;

/// Environment flag currently required by `android-cli` to enable the `apksim` subcommand.
pub(crate) const APKSIM_ENV_VAR: &str = "ANDROID_CLI_APKSIM";

/// Returns `true` when `(os, arch)` is supported by `android apksim` (macOS arm64 or Linux x86_64).
pub(crate) fn is_apksim_host_supported_for(os: &str, arch: &str) -> bool {
    matches!((os, arch), ("macos", "aarch64") | ("linux", "x86_64"))
}

/// Returns `true` when the current host supports `android apksim`.
pub(crate) fn is_apksim_host_supported() -> bool {
    is_apksim_host_supported_for(env::consts::OS, env::consts::ARCH)
}

/// Locates the Google `android` CLI binary on `PATH` (with Homebrew fallback on macOS).
pub(crate) fn detect_android_cli() -> Result<PathBuf, String> {
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let cand = dir.join("android");
            if is_executable_file(&cand) {
                return Ok(cand);
            }
        }
    }
    if cfg!(target_os = "macos") {
        for cand in [Path::new("/opt/homebrew/bin/android"), Path::new("/usr/local/bin/android")] {
            if is_executable_file(cand) {
                return Ok(cand.to_path_buf());
            }
        }
    }
    Err(
        "`android` CLI not found in PATH (required for `--target android-sim`; install via `brew tap android/tap && brew install android-cli`)"
            .to_owned(),
    )
}

/// Builds the argument vector passed to `android` for launching `apk_path` in `apksim`.
pub(crate) fn apksim_launch_args(
    apk_path: &Path,
    profile: Option<&str>,
    headless: bool,
    pair_uri: Option<&str>,
    extra_args: &[String],
) -> Vec<String> {
    apksim_launch_args_with_route(apk_path, profile, headless, pair_uri, None, extra_args)
}

/// Builds the argument vector passed to `android` for launching `apk_path` in `apksim`, passing
/// any initial `route` as an application `--es route <route>` intent extra after `--`.
pub(crate) fn apksim_launch_args_with_route(
    apk_path: &Path,
    profile: Option<&str>,
    headless: bool,
    pair_uri: Option<&str>,
    route: Option<&str>,
    extra_args: &[String],
) -> Vec<String> {
    let mut args = vec![
        "apksim".to_owned(),
        "--".to_owned(),
        apk_path.display().to_string(),
    ];
    if let Some(p) = profile.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--profile".to_owned());
        args.push(p.to_owned());
    }
    if headless {
        args.push("--headless".to_owned());
    }
    args.extend(extra_args.iter().cloned());
    let clean_pair = pair_uri.map(str::trim).filter(|s| !s.is_empty());
    let clean_route = route.map(str::trim).filter(|s| !s.is_empty());
    if clean_pair.is_some() || clean_route.is_some() {
        args.push("--".to_owned());
        if let Some(uri) = clean_pair {
            args.push("--es".to_owned());
            args.push("pair_connect".to_owned());
            args.push(uri.to_owned());
            if let Some(tok) = extract_pair_token(uri) {
                args.push("--es".to_owned());
                args.push("pair_token".to_owned());
                args.push(tok);
            }
        }
        if let Some(r) = clean_route {
            args.push("--es".to_owned());
            args.push("route".to_owned());
            args.push(r.to_owned());
        }
    }
    args
}

fn ensure_apksim_host() -> Result<(), String> {
    if !is_apksim_host_supported() {
        return Err(format!(
            "`--target android-sim` (`android apksim`) is only supported on macOS arm64 and Linux x86_64 (current host: {}-{}); use `--target android` with an emulator/device instead",
            env::consts::OS,
            env::consts::ARCH
        ));
    }
    Ok(())
}

/// Runs `apk_path` in the foreground under `ANDROID_CLI_APKSIM=1 android apksim`.
pub(crate) fn run_android_apksim(
    apk_path: &Path,
    profile: Option<&str>,
    headless: bool,
    pair_uri: Option<&str>,
    route: Option<&str>,
    extra_args: &[String],
) -> Result<(), String> {
    ensure_apksim_host()?;
    let android_cli = detect_android_cli()?;
    let args = apksim_launch_args_with_route(apk_path, profile, headless, pair_uri, route, extra_args);
    let profile_label = profile.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("phone");
    println!(
        "==> Launching {} in `android apksim` (profile={profile_label}{})...",
        apk_path.display(),
        if headless { ", headless" } else { "" },
    );
    let status = Command::new(&android_cli)
        .env(APKSIM_ENV_VAR, "1")
        .args(&args)
        .status()
        .map_err(|e| format!("failed to run `{}`: {e}", android_cli.display()))?;
    if !status.success() {
        return Err(format!("`android apksim` exited with {status}"));
    }
    Ok(())
}

/// Spawns `apk_path` under `ANDROID_CLI_APKSIM=1 android apksim` without blocking the caller
/// (used by `nv dev -t android-sim` so the hot-reload watch loop keeps running).
pub(crate) fn spawn_android_apksim_detached(
    apk_path: &Path,
    profile: Option<&str>,
    headless: bool,
    pair_uri: Option<&str>,
) -> Result<(), String> {
    ensure_apksim_host()?;
    let android_cli = detect_android_cli()?;
    let args = apksim_launch_args(apk_path, profile, headless, pair_uri, &[]);
    let profile_label = profile.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("phone");
    println!(
        "==> Launching {} in `android apksim` (profile={profile_label}{})...",
        apk_path.display(),
        if headless { ", headless" } else { "" },
    );
    Command::new(&android_cli)
        .env(APKSIM_ENV_VAR, "1")
        .args(&args)
        .stdin(Stdio::null())
        .spawn()
        .map_err(|e| format!("failed to spawn `{}`: {e}", android_cli.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_support_matches_apksim_matrix() {
        assert!(is_apksim_host_supported_for("macos", "aarch64"));
        assert!(is_apksim_host_supported_for("linux", "x86_64"));
        assert!(!is_apksim_host_supported_for("macos", "x86_64"));
        assert!(!is_apksim_host_supported_for("linux", "aarch64"));
        assert!(!is_apksim_host_supported_for("windows", "x86_64"));
    }

    #[test]
    fn launch_args_include_profile_headless_extras_and_pair_intent() {
        let extra = vec!["--timeout".to_owned(), "10".to_owned()];
        let args = apksim_launch_args(
            Path::new("/tmp/app-debug.apk"),
            Some("tablet"),
            true,
            Some("nv://pair?host=127.0.0.1:8092&token=abc123"),
            &extra,
        );
        assert_eq!(
            args,
            vec![
                "apksim",
                "--",
                "/tmp/app-debug.apk",
                "--profile",
                "tablet",
                "--headless",
                "--timeout",
                "10",
                "--",
                "--es",
                "pair_connect",
                "nv://pair?host=127.0.0.1:8092&token=abc123",
                "--es",
                "pair_token",
                "abc123",
            ]
        );
    }

    #[test]
    fn launch_args_omit_empty_optional_flags() {
        let args = apksim_launch_args(Path::new("/tmp/app.apk"), Some("  "), false, None, &[]);
        assert_eq!(args, vec!["apksim", "--", "/tmp/app.apk"]);
    }
}
