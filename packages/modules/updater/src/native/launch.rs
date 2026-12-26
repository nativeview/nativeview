//! Native desktop executable resolution, replacement executable SHA-256 computation,
//! macOS `.app` / Linux install-dir / Windows staged-dir launching, and Windows detached
//! PowerShell PID-wait swap script generation.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::crypto::sha256_hex_file;
use crate::error::UpdaterError;
use crate::native::state::load_install_root_descriptor;
use crate::native::swap::{SwapPlan, SwapTargetKind};
use crate::native::verify::verify_linux_executable_file;
use crate::policy::DEFAULT_HEALTH_WATCHDOG_MS;

/// Resolves the primary executable inside a macOS `.app` bundle by reading
/// `Contents/Info.plist`'s `CFBundleExecutable` key, falling back to the first regular file in
/// `Contents/MacOS/`.
#[must_use]
pub fn resolve_macos_bundle_executable(app_bundle: &Path) -> Option<PathBuf> {
    let contents = app_bundle.join("Contents");
    let macos_dir = contents.join("MacOS");
    let plist_path = contents.join("Info.plist");
    if let Some(name) = read_cf_bundle_executable(&plist_path)
        && !name.is_empty()
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
    {
        let candidate = macos_dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let entries = fs::read_dir(&macos_dir).ok()?;
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    files.into_iter().next()
}

fn read_cf_bundle_executable(plist_path: &Path) -> Option<String> {
    let raw = fs::read(plist_path).ok()?;
    if let Ok(xml) = core::str::from_utf8(&raw)
        && let Some(val) = parse_xml_plist_string_value(xml, "CFBundleExecutable")
    {
        return Some(val);
    }
    #[cfg(target_os = "macos")]
    {
        let out = Command::new("plutil")
            .args(["-convert", "xml1", "-o", "-"])
            .arg(plist_path)
            .output()
            .ok()?;
        if out.status.success()
            && let Ok(xml) = core::str::from_utf8(&out.stdout)
        {
            return parse_xml_plist_string_value(xml, "CFBundleExecutable");
        }
    }
    None
}

fn parse_xml_plist_string_value(xml: &str, key: &str) -> Option<String> {
    let needle = format!("<key>{key}</key>");
    let (_, after_key) = xml.split_once(&needle)?;
    let (_, after_open) = after_key.split_once("<string>")?;
    let (val, _) = after_open.split_once("</string>")?;
    let trimmed = val.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Resolves the executable inside an install root from `.nv-install-root` if present,
/// falling back to layout-specific discovery.
#[must_use]
pub fn resolve_target_executable(target: &Path, kind: SwapTargetKind) -> Option<PathBuf> {
    match kind {
        SwapTargetKind::MacOsAppBundle => resolve_macos_bundle_executable(target),
        SwapTargetKind::LinuxInstallDir => {
            if let Ok(desc) = load_install_root_descriptor(target) {
                let declared = target.join(&desc.executable);
                if verify_linux_executable_file(&declared).is_ok() {
                    return Some(declared);
                }
            }
            find_linux_entrypoint(target)
        }
        SwapTargetKind::WindowsStagedDir => {
            if let Ok(desc) = load_install_root_descriptor(target) {
                let declared = target.join(&desc.executable);
                if declared.is_file() {
                    return Some(declared);
                }
            }
            find_first_exe(target)
        }
        SwapTargetKind::LinuxAppImage
        | SwapTargetKind::LinuxAppImageOrBinary
        | SwapTargetKind::SingleBinary => target.is_file().then(|| target.to_path_buf()),
    }
}

/// Computes the lowercase hex SHA-256 of the replacement executable inside `staged_path`,
/// returning `None` only when a mock test bundle directory has no executable file.
pub fn compute_expected_exe_sha256(
    staged_path: &Path,
    kind: SwapTargetKind,
) -> Result<Option<String>, UpdaterError> {
    let Some(exe) = resolve_target_executable(staged_path, kind) else {
        return Ok(None);
    };
    sha256_hex_file(&exe).map(Some)
}

/// Launches the swapped target directly and polls for `healthy_marker` or early exit.
pub(crate) fn default_launch_and_verify(
    target: &Path,
    kind: SwapTargetKind,
    healthy_marker: &Path,
) -> Result<i32, UpdaterError> {
    let mut cmd = build_launch_command(target, kind)?;

    let mut child = cmd.spawn().map_err(|e| {
        UpdaterError::Io(format!(
            "failed to launch updated target `{}`: {e}",
            target.display()
        ))
    })?;

    let deadline = Instant::now() + Duration::from_millis(u64::from(DEFAULT_HEALTH_WATCHDOG_MS));
    while Instant::now() < deadline {
        if healthy_marker.is_file() {
            return Ok(0);
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if healthy_marker.is_file() {
                    return Ok(0);
                }
                return Ok(status.code().unwrap_or(1));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => {
                return Err(UpdaterError::Io(format!(
                    "wait on updated child failed: {e}"
                )));
            }
        }
    }

    if healthy_marker.is_file() {
        return Ok(0);
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(UpdaterError::StateError(format!(
        "updated target `{}` failed to write healthy.marker within {DEFAULT_HEALTH_WATCHDOG_MS} ms",
        target.display()
    )))
}

/// Builds the OS [`Command`] used to launch `target` directly (used by [`default_launch_and_verify`]
/// and testable without spawning).
pub fn build_launch_command(target: &Path, kind: SwapTargetKind) -> Result<Command, UpdaterError> {
    match kind {
        SwapTargetKind::MacOsAppBundle => {
            if let Some(exe) = resolve_macos_bundle_executable(target) {
                Ok(Command::new(exe))
            } else {
                #[cfg(target_os = "macos")]
                {
                    let mut c = Command::new("open");
                    c.args(["-W", "-n"]).arg(target);
                    Ok(c)
                }
                #[cfg(not(target_os = "macos"))]
                {
                    Ok(Command::new(target))
                }
            }
        }
        SwapTargetKind::WindowsStagedDir => {
            let exe = resolve_target_executable(target, kind).ok_or_else(|| {
                UpdaterError::NotFound(format!(
                    "no executable found inside swapped directory `{}`",
                    target.display()
                ))
            })?;
            Ok(Command::new(exe))
        }
        SwapTargetKind::LinuxInstallDir => {
            let desc = load_install_root_descriptor(target).ok();
            let exe = desc
                .as_ref()
                .map(|d| target.join(&d.executable))
                .filter(|p| verify_linux_executable_file(p).is_ok())
                .or_else(|| find_linux_entrypoint(target))
                .ok_or_else(|| {
                    UpdaterError::NotFound(format!(
                        "no ELF executable found inside swapped Linux install directory `{}`",
                        target.display()
                    ))
                })?;
            let mut cmd = Command::new(exe);
            let lib_dir = desc
                .as_ref()
                .and_then(|d| d.lib_dir.as_deref())
                .map(|rel| target.join(rel))
                .filter(|p| p.is_dir())
                .or_else(|| {
                    let fallback = target.join("usr/lib");
                    fallback.is_dir().then_some(fallback)
                });
            if let Some(lib_path) = lib_dir {
                let mut val = lib_path.as_os_str().to_os_string();
                if let Some(existing) = std::env::var_os("LD_LIBRARY_PATH")
                    && !existing.is_empty()
                {
                    val.push(":");
                    val.push(existing);
                }
                cmd.env("LD_LIBRARY_PATH", val);
            }
            Ok(cmd)
        }
        SwapTargetKind::LinuxAppImage
        | SwapTargetKind::LinuxAppImageOrBinary
        | SwapTargetKind::SingleBinary => Ok(Command::new(target)),
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn resolve_windows_relaunch_exe(
    target: &Path,
    kind: SwapTargetKind,
) -> Result<PathBuf, UpdaterError> {
    if kind == SwapTargetKind::SingleBinary {
        return Ok(target.to_path_buf());
    }
    if let Ok(desc) = load_install_root_descriptor(target) {
        let declared = target.join(&desc.executable);
        if declared.is_file() {
            return Ok(declared);
        }
    }
    if let Ok(cur) = std::env::current_exe()
        && let Ok(rel) = cur.strip_prefix(target)
    {
        return Ok(target.join(rel));
    }
    find_first_exe(target).ok_or_else(|| {
        UpdaterError::NotFound(format!(
            "no Windows executable entrypoint found inside `{}`",
            target.display()
        ))
    })
}

pub(crate) fn find_first_exe(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        })
        .collect();
    paths.sort();
    paths.into_iter().next()
}

pub(crate) fn find_linux_entrypoint(dir: &Path) -> Option<PathBuf> {
    if let Ok(cur) = std::env::current_exe()
        && let Ok(rel) = cur.strip_prefix(dir)
    {
        let candidate = dir.join(rel);
        if verify_linux_executable_file(&candidate).is_ok() {
            return Some(candidate);
        }
    }
    for sub in [dir.to_path_buf(), dir.join("usr/bin"), dir.join("bin")] {
        let Ok(entries) = fs::read_dir(&sub) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            if verify_linux_executable_file(&p).is_ok() {
                return Some(p);
            }
        }
    }
    None
}

/// Builds a detached Windows PowerShell PID-wait swapper script that waits for `wait_pid` to
/// exit, updates `pending.json` phases (`backing_up`, `swapping`, `launching`, `rolling_back`)
/// as each filesystem rename executes, and supports BOTH immediate relaunch + health-marker
/// watchdog (`no_relaunch == false`) AND `OnNextRestart` (`-NoRelaunch`, `no_relaunch == true`).
pub(crate) fn build_windows_detached_swap_script_impl(
    plan: &SwapPlan,
    wait_pid: u32,
    relaunch_exe: &Path,
    healthy_marker_path: &Path,
    pending_path: &Path,
    no_relaunch: bool,
) -> Result<String, UpdaterError> {
    let target = ps_quote(&plan.target_path.to_string_lossy())?;
    let staged = ps_quote(&plan.staged_path.to_string_lossy())?;
    let backup = ps_quote(&plan.backup_path.to_string_lossy())?;
    let relaunch = ps_quote(&relaunch_exe.to_string_lossy())?;
    let marker = ps_quote(&healthy_marker_path.to_string_lossy())?;
    let pending = ps_quote(&pending_path.to_string_lossy())?;
    let pending_tmp = ps_quote(&pending_path.with_extension("json.tmp").to_string_lossy())?;
    let watchdog_ms = DEFAULT_HEALTH_WATCHDOG_MS;
    let switch_arg = if no_relaunch { " -NoRelaunch" } else { "" };

    Ok(format!(
        "& {{ param([switch]$NoRelaunch); \
         $ErrorActionPreference = 'Stop'; \
         function Set-NvPhase([string]$p) {{ \
           if (Test-Path -LiteralPath {pending}) {{ \
             $j = Get-Content -LiteralPath {pending} -Raw | ConvertFrom-Json; \
             $j.phase = $p; \
             Set-Content -LiteralPath {pending_tmp} -Value ($j | ConvertTo-Json -Compress -Depth 8) -Encoding UTF8; \
             Move-Item -LiteralPath {pending_tmp} -Destination {pending} -Force \
           }} \
         }}; \
         Wait-Process -Id {wait_pid} -ErrorAction SilentlyContinue; \
         if (Test-Path -LiteralPath {marker}) {{ Remove-Item -LiteralPath {marker} -Force }}; \
         if (Test-Path -LiteralPath {backup}) {{ Remove-Item -LiteralPath {backup} -Recurse -Force }}; \
         Set-NvPhase 'backing_up'; \
         Move-Item -LiteralPath {target} -Destination {backup} -Force; \
         $proc = $null; \
         try {{ \
           Set-NvPhase 'swapping'; \
           Move-Item -LiteralPath {staged} -Destination {target} -Force; \
           Set-NvPhase 'launching'; \
           if ($NoRelaunch) {{ exit 0 }}; \
           $proc = Start-Process -FilePath {relaunch} -PassThru; \
           $deadline = [DateTime]::UtcNow.AddMilliseconds({watchdog_ms}); \
           $healthy = $false; \
           while ([DateTime]::UtcNow -lt $deadline) {{ \
             if (Test-Path -LiteralPath {marker}) {{ $healthy = $true; break }}; \
             if ($proc.HasExited) {{ break }}; \
             Start-Sleep -Milliseconds 100 \
           }}; \
           if ($healthy -or (Test-Path -LiteralPath {marker})) {{ \
             if (Test-Path -LiteralPath {backup}) {{ Remove-Item -LiteralPath {backup} -Recurse -Force }}; \
             if (Test-Path -LiteralPath {pending}) {{ Remove-Item -LiteralPath {pending} -Force }}; \
             exit 0 \
           }}; \
           throw 'updated process failed health verification' \
         }} catch {{ \
           if ($null -ne $proc -and -not $proc.HasExited) {{ Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue; Wait-Process -Id $proc.Id -ErrorAction SilentlyContinue }}; \
           Set-NvPhase 'rolling_back'; \
           if (Test-Path -LiteralPath {backup}) {{ \
             if (Test-Path -LiteralPath {target}) {{ Remove-Item -LiteralPath {target} -Recurse -Force }}; \
             Move-Item -LiteralPath {backup} -Destination {target} -Force; \
             if ((Test-Path -LiteralPath {target}) -and -not (Test-Path -LiteralPath {backup})) {{ \
               if (Test-Path -LiteralPath {pending}) {{ Remove-Item -LiteralPath {pending} -Force }} \
             }}; \
             if (-not $NoRelaunch) {{ Start-Process -FilePath {relaunch} }} \
           }} \
         }} }}{switch_arg}"
    ))
}

fn ps_quote(s: &str) -> Result<String, UpdaterError> {
    if s.is_empty() || s.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(UpdaterError::InvalidArg(
            "PowerShell swap path cannot be empty or contain control/NUL/CR/LF characters".into(),
        ));
    }
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        match ch {
            '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => {
                out.push(ch);
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out.push('\'');
    Ok(out)
}
