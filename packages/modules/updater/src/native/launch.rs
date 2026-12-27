//! Native desktop executable resolution, replacement executable/AppImage SHA-256 computation,
//! macOS `.app` / Linux install-dir / Windows staged-dir launching, and Windows detached
//! BOM-less UTF-8 locked PowerShell PID-wait swap script generation.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::crypto::sha256_hex_file;
use crate::error::UpdaterError;
use crate::native::identity::{ENV_REPLACED_FROM_PID, ENV_SWAP_GENERATION};
use crate::native::install_root::{InstallRootTargetKind, resolve_install_root_entrypoint};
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

/// Resolves the single canonical executable entrypoint inside `target` shared across verification,
/// digest calculation, and launch.
///
/// For `LinuxInstallDir`, strictly requires `.nv-install-root` and verifies the declared
/// executable via [`verify_linux_executable_file`].
#[must_use]
pub fn resolve_target_executable(target: &Path, kind: SwapTargetKind) -> Option<PathBuf> {
    match kind {
        SwapTargetKind::MacOsAppBundle => resolve_macos_bundle_executable(target),
        SwapTargetKind::LinuxInstallDir => {
            let (_desc, exe) =
                resolve_install_root_entrypoint(target, InstallRootTargetKind::LinuxInstallDir)
                    .ok()?;
            verify_linux_executable_file(&exe).ok()?;
            Some(exe)
        }
        SwapTargetKind::WindowsStagedDir => {
            if let Ok((_desc, exe)) =
                resolve_install_root_entrypoint(target, InstallRootTargetKind::WindowsStagedDir)
            {
                return Some(exe);
            }
            find_first_exe(target)
        }
        SwapTargetKind::LinuxAppImage
        | SwapTargetKind::LinuxAppImageOrBinary
        | SwapTargetKind::SingleBinary => target.is_file().then(|| target.to_path_buf()),
    }
}

/// Resolves the relative entrypoint path inside `dir` mapped onto `final_target_root` (used when
/// computing `new_entrypoint` from `staged_path` before promotion onto `target_path`).
#[must_use]
pub fn resolve_relaunch_entrypoint_after_swap(
    source_root: &Path,
    final_target_root: &Path,
    kind: SwapTargetKind,
) -> Option<PathBuf> {
    match kind {
        SwapTargetKind::SingleBinary
        | SwapTargetKind::LinuxAppImage
        | SwapTargetKind::LinuxAppImageOrBinary => Some(final_target_root.to_path_buf()),
        SwapTargetKind::WindowsStagedDir => {
            if let Ok((desc, _)) = resolve_install_root_entrypoint(
                source_root,
                InstallRootTargetKind::WindowsStagedDir,
            ) {
                return Some(final_target_root.join(desc.executable));
            }
            find_first_exe(source_root)
                .and_then(|p| p.strip_prefix(source_root).ok().map(|r| final_target_root.join(r)))
        }
        SwapTargetKind::LinuxInstallDir => resolve_install_root_entrypoint(
            source_root,
            InstallRootTargetKind::LinuxInstallDir,
        )
        .ok()
        .map(|(desc, _)| final_target_root.join(desc.executable)),
        SwapTargetKind::MacOsAppBundle => resolve_macos_bundle_executable(source_root)
            .and_then(|p| p.strip_prefix(source_root).ok().map(|r| final_target_root.join(r))),
    }
}

/// Computes `(expected_exe_sha256, expected_appimage_sha256)` for `staged_path`:
/// - For `LinuxAppImage` / `LinuxAppImageOrBinary`, records `expected_appimage_sha256` over the
///   outer `.AppImage` file (distinct from the inner `usr/bin/` binary launched by `AppRun`).
/// - For all other targets, computes `expected_exe_sha256` over [`resolve_target_executable`].
pub fn compute_expected_identities(
    staged_path: &Path,
    kind: SwapTargetKind,
) -> Result<(Option<String>, Option<String>), UpdaterError> {
    if matches!(
        kind,
        SwapTargetKind::LinuxAppImage | SwapTargetKind::LinuxAppImageOrBinary
    ) {
        if staged_path.is_file() {
            let ai_sha = sha256_hex_file(staged_path)?;
            return Ok((None, Some(ai_sha)));
        }
        return Ok((None, None));
    }
    let exe_sha = compute_expected_exe_sha256(staged_path, kind)?;
    Ok((exe_sha, None))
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
    default_launch_and_verify_with_generation(target, kind, healthy_marker, None)
}

pub(crate) fn default_launch_and_verify_with_generation(
    target: &Path,
    kind: SwapTargetKind,
    healthy_marker: &Path,
    swap_generation: Option<u64>,
) -> Result<i32, UpdaterError> {
    let mut cmd = build_launch_command(target, kind)?;
    if let Some(generation) = swap_generation {
        cmd.env(ENV_SWAP_GENERATION, generation.to_string());
        cmd.env(ENV_REPLACED_FROM_PID, std::process::id().to_string());
    }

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
            let (desc, exe) =
                resolve_install_root_entrypoint(target, InstallRootTargetKind::LinuxInstallDir)?;
            verify_linux_executable_file(&exe)?;
            let mut cmd = Command::new(exe);
            let lib_dir = desc
                .lib_dir
                .as_deref()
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
    if let Ok((_desc, declared)) =
        resolve_install_root_entrypoint(target, InstallRootTargetKind::WindowsStagedDir)
    {
        return Ok(declared);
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

/// Builds a detached Windows PowerShell PID-wait swapper script that:
/// - Sets CWD to `state_dir` so it never holds a handle inside `$target`.
/// - Acquires `swap.lock` via `FileShare::ReadWrite` + `$fs.Lock(0, 1)` on Windows (matching
///   Rust's `File::lock()` / `LockFileEx`), falling back to `FileShare::None` if run under `pwsh`
///   on non-Windows test hosts.
/// - Reads/writes strictly BOM-less UTF-8 `pending.json` with phase & `swap_generation` checks.
/// - Never rolls back once `healthy.marker` appears and NEVER deletes `$backup` or `$pending`
///   when `pending.json` is in `SwapPhase::Confirming`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_windows_detached_swap_script_impl(
    plan: &SwapPlan,
    wait_pid: u32,
    old_entrypoint: &Path,
    new_entrypoint: &Path,
    expected_generation: u64,
    healthy_marker_path: &Path,
    pending_path: &Path,
    lock_path: &Path,
    no_relaunch: bool,
) -> Result<String, UpdaterError> {
    let state_dir_raw = pending_path
        .parent()
        .or_else(|| lock_path.parent())
        .unwrap_or_else(|| Path::new("."));
    let state_dir = ps_quote(&state_dir_raw.to_string_lossy())?;
    let target = ps_quote(&plan.target_path.to_string_lossy())?;
    let staged = ps_quote(&plan.staged_path.to_string_lossy())?;
    let backup = ps_quote(&plan.backup_path.to_string_lossy())?;
    let old_exe = ps_quote(&old_entrypoint.to_string_lossy())?;
    let new_exe = ps_quote(&new_entrypoint.to_string_lossy())?;
    let marker = ps_quote(&healthy_marker_path.to_string_lossy())?;
    let pending = ps_quote(&pending_path.to_string_lossy())?;
    let pending_tmp = ps_quote(&pending_path.with_extension("json.tmp").to_string_lossy())?;
    let lock = ps_quote(&lock_path.to_string_lossy())?;
    let watchdog_ms = DEFAULT_HEALTH_WATCHDOG_MS;
    let switch_arg = if no_relaunch { " -NoRelaunch" } else { "" };
    let lock_helper = ps_invoke_nv_locked(&lock);

    Ok(format!(
        "& {{ param([switch]$NoRelaunch); \
         $ErrorActionPreference = 'Stop'; \
         Set-Location -LiteralPath {state_dir}; \
         $utf8NoBom = New-Object System.Text.UTF8Encoding($false); \
         {lock_helper} \
         function Set-NvPhase([string]$p, [string[]]$expected) {{ \
           Invoke-NvLocked {{ \
             if (-not (Test-Path -LiteralPath {pending})) {{ throw 'pending.json missing before phase transition' }}; \
             $raw = [System.IO.File]::ReadAllText({pending}, [System.Text.Encoding]::UTF8); \
             $j = $raw | ConvertFrom-Json; \
             if ({expected_generation} -gt 0 -and [uint64]$j.swap_generation -ne [uint64]{expected_generation}) {{ throw 'pending.json swap_generation mismatch' }}; \
             if ($expected.Count -gt 0 -and ($expected -notcontains [string]$j.phase)) {{ throw ('unexpected pending.json phase: ' + [string]$j.phase) }}; \
             $j.phase = $p; \
             $txt = $j | ConvertTo-Json -Compress -Depth 8; \
             [System.IO.File]::WriteAllText({pending_tmp}, $txt, $utf8NoBom); \
             Move-Item -LiteralPath {pending_tmp} -Destination {pending} -Force \
           }} \
         }}; \
         function Remove-NvPendingLocked {{ \
           Invoke-NvLocked {{ \
             if (Test-Path -LiteralPath {pending}) {{ \
               $raw = [System.IO.File]::ReadAllText({pending}, [System.Text.Encoding]::UTF8); \
               $j = $raw | ConvertFrom-Json; \
               if ({expected_generation} -eq 0 -or [uint64]$j.swap_generation -eq [uint64]{expected_generation}) {{ Remove-Item -LiteralPath {pending} -Force }} \
             }} \
           }} \
         }}; \
         Wait-Process -Id {wait_pid} -ErrorAction SilentlyContinue; \
         if (Test-Path -LiteralPath {marker}) {{ Remove-Item -LiteralPath {marker} -Force }}; \
         if (Test-Path -LiteralPath {backup}) {{ Remove-Item -LiteralPath {backup} -Recurse -Force }}; \
         try {{ \
           Set-NvPhase 'backing_up' @('handed_off','staged'); \
           Move-Item -LiteralPath {target} -Destination {backup} -Force; \
           Set-NvPhase 'swapping' @('backing_up'); \
           Move-Item -LiteralPath {staged} -Destination {target} -Force; \
           Set-NvPhase 'launching' @('swapping') \
         }} catch {{ \
           try {{ Set-NvPhase 'rolling_back' @('backing_up','swapping','handed_off') }} catch {{ }}; \
           if (Test-Path -LiteralPath {backup}) {{ \
             if (Test-Path -LiteralPath {target}) {{ Remove-Item -LiteralPath {target} -Recurse -Force }}; \
             Move-Item -LiteralPath {backup} -Destination {target} -Force; \
             if ((Test-Path -LiteralPath {target}) -and -not (Test-Path -LiteralPath {backup})) {{ Remove-NvPendingLocked }}; \
             if (-not $NoRelaunch) {{ Start-Process -FilePath {old_exe} }} \
           }} elseif (Test-Path -LiteralPath {target}) {{ \
             Remove-NvPendingLocked; \
             if (-not $NoRelaunch) {{ Start-Process -FilePath {old_exe} }} \
           }}; \
           exit 1 \
         }}; \
         if ($NoRelaunch) {{ exit 0 }}; \
         $env:{ENV_SWAP_GENERATION} = '{expected_generation}'; \
         $env:{ENV_REPLACED_FROM_PID} = '{wait_pid}'; \
         $proc = $null; \
         $healthy = $false; \
         try {{ \
           $proc = Start-Process -FilePath {new_exe} -PassThru; \
           $deadline = [DateTime]::UtcNow.AddMilliseconds({watchdog_ms}); \
           while ([DateTime]::UtcNow -lt $deadline) {{ \
             if (Test-Path -LiteralPath {marker}) {{ $healthy = $true; break }}; \
             if ($proc.HasExited) {{ break }}; \
             Start-Sleep -Milliseconds 100 \
           }}; \
           if (-not $healthy -and (Test-Path -LiteralPath {marker})) {{ $healthy = $true }} \
         }} catch {{ \
           $healthy = (Test-Path -LiteralPath {marker}) \
         }}; \
         if ($healthy) {{ \
           $grace = [DateTime]::UtcNow.AddMilliseconds(2000); \
           while ((Test-Path -LiteralPath {pending}) -and [DateTime]::UtcNow -lt $grace) {{ \
             Start-Sleep -Milliseconds 50 \
           }}; \
           if (-not (Test-Path -LiteralPath {pending})) {{ exit 0 }}; \
           try {{ \
             Invoke-NvLocked {{ \
               if (-not (Test-Path -LiteralPath {pending})) {{ return }}; \
               $raw = [System.IO.File]::ReadAllText({pending}, [System.Text.Encoding]::UTF8); \
               $j = $raw | ConvertFrom-Json; \
               if ({expected_generation} -gt 0 -and [uint64]$j.swap_generation -ne [uint64]{expected_generation}) {{ return }}; \
               $ph = [string]$j.phase; \
               if ($ph -eq 'confirming') {{ return }}; \
               if ($ph -eq 'verifying' -or $ph -eq 'launching') {{ \
                 if (Test-Path -LiteralPath {backup}) {{ Remove-Item -LiteralPath {backup} -Recurse -Force }}; \
                 Remove-Item -LiteralPath {pending} -Force \
               }} \
             }} \
           }} catch {{ }}; \
           exit 0 \
         }}; \
         if ($null -ne $proc -and -not $proc.HasExited) {{ Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue; Wait-Process -Id $proc.Id -ErrorAction SilentlyContinue }}; \
         try {{ Set-NvPhase 'rolling_back' @('backing_up','swapping','launching','verifying','handed_off') }} catch {{ }}; \
         if (Test-Path -LiteralPath {backup}) {{ \
           if (Test-Path -LiteralPath {target}) {{ Remove-Item -LiteralPath {target} -Recurse -Force }}; \
           Move-Item -LiteralPath {backup} -Destination {target} -Force; \
           if ((Test-Path -LiteralPath {target}) -and -not (Test-Path -LiteralPath {backup})) {{ Remove-NvPendingLocked }}; \
           if (-not $NoRelaunch) {{ Start-Process -FilePath {old_exe} }} \
         }} }}{switch_arg}"
    ))
}

/// Builds a detached Windows PowerShell PID-wait rollback script used when `OnNextRestart`
/// rollback cannot rename a running Windows target in-process (`ERROR_SHARING_VIOLATION` /
/// `PermissionDenied`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_windows_rollback_script_impl(
    target_path: &Path,
    backup_path: &Path,
    wait_pid: u32,
    old_entrypoint: Option<&Path>,
    expected_generation: u64,
    pending_path: &Path,
    lock_path: &Path,
    no_relaunch: bool,
) -> Result<String, UpdaterError> {
    let state_dir_raw = pending_path
        .parent()
        .or_else(|| lock_path.parent())
        .unwrap_or_else(|| Path::new("."));
    let state_dir = ps_quote(&state_dir_raw.to_string_lossy())?;
    let target = ps_quote(&target_path.to_string_lossy())?;
    let crashed = ps_quote(&format!("{}.nv_crashed", target_path.display()))?;
    let backup = ps_quote(&backup_path.to_string_lossy())?;
    let pending = ps_quote(&pending_path.to_string_lossy())?;
    let lock = ps_quote(&lock_path.to_string_lossy())?;
    let old_exe = match old_entrypoint {
        Some(p) => ps_quote(&p.to_string_lossy())?,
        None => "''".to_owned(),
    };
    let switch_arg = if no_relaunch { " -NoRelaunch" } else { "" };
    let lock_helper = ps_invoke_nv_locked(&lock);

    Ok(format!(
        "& {{ param([switch]$NoRelaunch); \
         $ErrorActionPreference = 'Stop'; \
         Set-Location -LiteralPath {state_dir}; \
         {lock_helper} \
         Wait-Process -Id {wait_pid} -ErrorAction SilentlyContinue; \
         $restored = [bool](Invoke-NvLocked {{ \
           if (-not (Test-Path -LiteralPath {backup})) {{ return $false }}; \
           if (Test-Path -LiteralPath {crashed}) {{ Remove-Item -LiteralPath {crashed} -Recurse -Force -ErrorAction SilentlyContinue }}; \
           if (Test-Path -LiteralPath {target}) {{ Move-Item -LiteralPath {target} -Destination {crashed} -Force }}; \
           Move-Item -LiteralPath {backup} -Destination {target} -Force; \
           if (Test-Path -LiteralPath {crashed}) {{ Remove-Item -LiteralPath {crashed} -Recurse -Force -ErrorAction SilentlyContinue }}; \
           if (Test-Path -LiteralPath {pending}) {{ \
             $raw = [System.IO.File]::ReadAllText({pending}, [System.Text.Encoding]::UTF8); \
             $j = $raw | ConvertFrom-Json; \
             if ({expected_generation} -eq 0 -or [uint64]$j.swap_generation -eq [uint64]{expected_generation}) {{ Remove-Item -LiteralPath {pending} -Force }} \
           }}; \
           return $true \
         }}); \
         if ($restored -and (-not $NoRelaunch) -and ({old_exe} -ne '') -and (Test-Path -LiteralPath {old_exe})) {{ \
           Start-Process -FilePath {old_exe} \
         }} }}{switch_arg}"
    ))
}

#[cfg(target_os = "windows")]
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_windows_detached_rollback(
    state_dir: &Path,
    target_path: &Path,
    backup_path: &Path,
    wait_pid: u32,
    old_entrypoint: Option<&Path>,
    expected_generation: u64,
    pending_path: &Path,
    lock_path: &Path,
    no_relaunch: bool,
) -> Result<u32, UpdaterError> {
    let script = build_windows_rollback_script_impl(
        target_path,
        backup_path,
        wait_pid,
        old_entrypoint,
        expected_generation,
        pending_path,
        lock_path,
        no_relaunch,
    )?;
    let child = Command::new("powershell.exe")
        .current_dir(state_dir)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
        ])
        .arg(&script)
        .spawn()
        .map_err(|err| {
            UpdaterError::Io(format!(
                "failed to launch detached Windows rollback script: {err}"
            ))
        })?;
    Ok(child.id())
}

fn ps_invoke_nv_locked(quoted_lock: &str) -> String {
    format!(
        "function Invoke-NvLocked([scriptblock]$Body) {{ \
           $fs = $null; $locked = $false; $useRegionLock = ($env:OS -eq 'Windows_NT'); \
           for ($i = 0; $i -lt 400; $i++) {{ \
             try {{ \
               if ($useRegionLock) {{ \
                 $fs = [System.IO.File]::Open({quoted_lock}, [System.IO.FileMode]::OpenOrCreate, [System.IO.FileAccess]::ReadWrite, [System.IO.FileShare]::ReadWrite); \
                 $fs.Lock(0, 1); $locked = $true; break \
               }} else {{ \
                 $fs = [System.IO.File]::Open({quoted_lock}, [System.IO.FileMode]::OpenOrCreate, [System.IO.FileAccess]::ReadWrite, [System.IO.FileShare]::None); \
                 break \
               }} \
             }} catch [System.PlatformNotSupportedException] {{ \
               if ($null -ne $fs) {{ try {{ $fs.Dispose() }} catch {{ }}; $fs = $null }}; \
               $useRegionLock = $false \
             }} catch {{ \
               if ($null -ne $fs) {{ try {{ $fs.Dispose() }} catch {{ }}; $fs = $null }}; \
               Start-Sleep -Milliseconds 25 \
             }} \
           }}; \
           if ($null -eq $fs) {{ throw 'failed acquiring swap.lock' }}; \
           try {{ & $Body }} finally {{ \
             if ($locked) {{ try {{ $fs.Unlock(0, 1) }} catch {{ }} }}; \
             $fs.Close(); $fs.Dispose() \
           }} \
         }};"
    )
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
