//! OS-native bundle signature verification (`codesign` Team ID / designated requirement pinning on
//! macOS, fail-closed Authenticode PE verification across `.exe`/`.dll` files on Windows).

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::error::UpdaterError;
use crate::native::install_root::{INSTALL_ROOT_MARKER_FILENAME, load_install_root_descriptor};
use crate::native::materialize::{detect_archive_magic, has_native_executable_magic};
use crate::native::swap::SwapTargetKind;

/// Injectable verification & quarantine hook so live tests and unit tests can verify code
/// signing without requiring Apple Developer certificates in CI.
pub trait SwapVerifier: Send + Sync {
    /// Verifies code signature / integrity of `staged_path` before touching the live install.
    fn verify_bundle(&self, staged_path: &Path, kind: SwapTargetKind) -> Result<(), UpdaterError>;

    /// Strips OS quarantine attributes (e.g. `com.apple.quarantine` on macOS).
    fn strip_quarantine(
        &self,
        staged_path: &Path,
        kind: SwapTargetKind,
    ) -> Result<(), UpdaterError>;
}

/// No-op verifier for deterministic tempdir tests where unsigned mock bundles are swapped.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopSwapVerifier;

impl SwapVerifier for NoopSwapVerifier {
    fn verify_bundle(&self, staged_path: &Path, _kind: SwapTargetKind) -> Result<(), UpdaterError> {
        if !staged_path.exists() {
            return Err(UpdaterError::NotFound(format!(
                "staged swap path `{}` does not exist",
                staged_path.display()
            )));
        }
        Ok(())
    }

    fn strip_quarantine(
        &self,
        _staged_path: &Path,
        _kind: SwapTargetKind,
    ) -> Result<(), UpdaterError> {
        Ok(())
    }
}

/// Production OS verifier invoking `codesign --verify --deep --strict` + Team ID / designated
/// requirement pinning and `xattr -dr com.apple.quarantine` on macOS, or fail-closed
/// [`UpdatePlatformBridge`](crate::native::swap::UpdatePlatformBridge) Authenticode verification
/// across every PE binary on Windows.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsSwapVerifier;

/// Extracts `TeamIdentifier=<ID>` from `codesign -dvv` stderr output, returning `None` for
/// ad-hoc / unsigned bundles (`TeamIdentifier=not set`).
#[must_use]
pub fn parse_codesign_team_id(stderr: &str) -> Option<String> {
    for line in stderr.lines() {
        let trimmed = line.trim();
        if let Some(val) = trimmed.strip_prefix("TeamIdentifier=") {
            let id = val.trim();
            if !id.is_empty() && !id.eq_ignore_ascii_case("not set") {
                return Some(id.to_owned());
            }
            return None;
        }
    }
    None
}

/// Extracts the `designated => <requirement>` expression from `codesign -d -r -` stdout output.
#[must_use]
pub fn parse_codesign_designated_requirement(stdout: &str) -> Option<String> {
    for line in stdout.lines() {
        let trimmed = line.trim();
        if let Some((_, req)) = trimmed.split_once("designated =>") {
            let expr = req.trim();
            if !expr.is_empty() {
                return Some(expr.to_owned());
            }
        }
    }
    None
}

/// Fail-closed designated requirement extractor for [`MacOsPinnedVerifier`].
///
/// Rejects non-zero `codesign -d -r -` exit status, missing/unparseable designated requirements,
/// or `cdhash`-only requirements instead of silently falling back to Team-ID-only verification.
pub fn extract_required_designated_requirement(
    status_success: bool,
    stdout: &str,
    stderr: &str,
) -> Result<String, UpdaterError> {
    if !status_success {
        return Err(UpdaterError::InvalidSignature(format!(
            "codesign designated requirement extraction failed: {}",
            stderr.trim()
        )));
    }
    let req = parse_codesign_designated_requirement(stdout)
        .or_else(|| parse_codesign_designated_requirement(stderr))
        .ok_or_else(|| {
            UpdaterError::InvalidSignature(
                "codesign designated requirement missing or unparseable; failing closed".into(),
            )
        })?;
    if req.contains("cdhash") {
        return Err(UpdaterError::InvalidSignature(
            "codesign designated requirement pins cdhash; refusing unportable requirement".into(),
        ));
    }
    Ok(req)
}

/// Configurable macOS `codesign` verifier supporting explicit reference bundles and opt-in
/// ad-hoc verification for unsigned/ad-hoc test environments without weakening production pinning.
#[derive(Debug, Clone)]
pub struct MacOsPinnedVerifier {
    reference_bundle: Option<PathBuf>,
    allow_adhoc_without_team_id: bool,
}

impl MacOsPinnedVerifier {
    /// Creates a production verifier pinned against `reference_bundle` (or the running bundle).
    #[must_use]
    pub fn pinned_to(reference_bundle: Option<PathBuf>) -> Self {
        Self {
            reference_bundle,
            allow_adhoc_without_team_id: false,
        }
    }

    /// Creates a verifier explicitly allowing ad-hoc bundles when the reference bundle has no
    /// Apple Team ID (intended strictly for local/CI tests).
    #[must_use]
    pub fn allow_adhoc_for_testing(reference_bundle: Option<PathBuf>) -> Self {
        Self {
            reference_bundle,
            allow_adhoc_without_team_id: true,
        }
    }
}

impl SwapVerifier for MacOsPinnedVerifier {
    fn verify_bundle(&self, staged_path: &Path, kind: SwapTargetKind) -> Result<(), UpdaterError> {
        if kind == SwapTargetKind::MacOsAppBundle {
            let reference = self
                .reference_bundle
                .clone()
                .or_else(current_macos_bundle_path);
            return verify_macos_bundle_pinned(
                staged_path,
                reference.as_deref(),
                self.allow_adhoc_without_team_id,
            );
        }
        OsSwapVerifier.verify_bundle(staged_path, kind)
    }

    fn strip_quarantine(
        &self,
        staged_path: &Path,
        kind: SwapTargetKind,
    ) -> Result<(), UpdaterError> {
        OsSwapVerifier.strip_quarantine(staged_path, kind)
    }
}

#[cfg(target_os = "macos")]
fn current_macos_bundle_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let mut cur = exe.parent();
    while let Some(dir) = cur {
        if dir
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
        {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    Some(exe)
}

#[cfg(not(target_os = "macos"))]
fn current_macos_bundle_path() -> Option<PathBuf> {
    None
}

/// Verifies a staged macOS `.app` bundle with `codesign --verify --deep --strict` and pins its
/// Team ID / designated requirement to `current_bundle`.
pub fn verify_macos_bundle_pinned(
    staged_path: &Path,
    current_bundle: Option<&Path>,
    allow_adhoc_without_team_id: bool,
) -> Result<(), UpdaterError> {
    if !staged_path.exists() {
        return Err(UpdaterError::NotFound(format!(
            "staged path `{}` does not exist",
            staged_path.display()
        )));
    }
    #[cfg(target_os = "macos")]
    {
        let verify_out = std::process::Command::new("codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(staged_path)
            .output()?;
        if !verify_out.status.success() {
            let stderr = String::from_utf8_lossy(&verify_out.stderr);
            return Err(UpdaterError::InvalidSignature(format!(
                "codesign verification failed: {}",
                stderr.trim()
            )));
        }

        let staged_info = std::process::Command::new("codesign")
            .args(["-dvv"])
            .arg(staged_path)
            .output()?;
        let staged_team = parse_codesign_team_id(&String::from_utf8_lossy(&staged_info.stderr));

        let current_team = match current_bundle {
            Some(cur) if cur.exists() => {
                let cur_info = std::process::Command::new("codesign")
                    .args(["-dvv"])
                    .arg(cur)
                    .output()?;
                parse_codesign_team_id(&String::from_utf8_lossy(&cur_info.stderr))
            }
            _ => None,
        };

        if let Some(expected_team) = current_team {
            if staged_team.as_deref() != Some(expected_team.as_str()) {
                return Err(UpdaterError::InvalidSignature(format!(
                    "codesign TeamIdentifier mismatch: expected `{expected_team}`, got `{}`",
                    staged_team.as_deref().unwrap_or("not set")
                )));
            }
            let cur = current_bundle.ok_or_else(|| {
                UpdaterError::InvalidSignature(
                    "missing reference bundle for codesign designated requirement check".into(),
                )
            })?;
            let req_out = std::process::Command::new("codesign")
                .args(["-d", "-r", "-"])
                .arg(cur)
                .output()?;
            let req = extract_required_designated_requirement(
                req_out.status.success(),
                &String::from_utf8_lossy(&req_out.stdout),
                &String::from_utf8_lossy(&req_out.stderr),
            )?;
            let req_arg = format!("={req}");
            let check_req = std::process::Command::new("codesign")
                .args(["--verify", "--deep", "--strict", "-R", &req_arg])
                .arg(staged_path)
                .output()?;
            if !check_req.status.success() {
                let stderr = String::from_utf8_lossy(&check_req.stderr);
                return Err(UpdaterError::InvalidSignature(format!(
                    "codesign designated requirement check failed: {}",
                    stderr.trim()
                )));
            }
            Ok(())
        } else if allow_adhoc_without_team_id {
            Ok(())
        } else {
            Err(UpdaterError::InvalidSignature(
                "codesign TeamIdentifier missing on current bundle; refusing unpinned ad-hoc update"
                    .into(),
            ))
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (current_bundle, allow_adhoc_without_team_id);
        Err(UpdaterError::Unsupported(
            "macOS codesign verification requires macOS".into(),
        ))
    }
}

fn collect_windows_pe_files(root: &Path, out: &mut Vec<PathBuf>) -> Result<(), UpdaterError> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_windows_pe_files(&path, out)?;
        } else if path.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("dll"))
        {
            out.push(path);
        }
    }
    Ok(())
}

impl SwapVerifier for OsSwapVerifier {
    fn verify_bundle(&self, staged_path: &Path, kind: SwapTargetKind) -> Result<(), UpdaterError> {
        if !staged_path.exists() {
            return Err(UpdaterError::NotFound(format!(
                "staged path `{}` does not exist",
                staged_path.display()
            )));
        }
        match kind {
            SwapTargetKind::MacOsAppBundle => {
                verify_macos_bundle_pinned(staged_path, current_macos_bundle_path().as_deref(), false)
            }
            SwapTargetKind::LinuxAppImage | SwapTargetKind::LinuxAppImageOrBinary => {
                verify_linux_executable_file(staged_path)
            }
            SwapTargetKind::LinuxInstallDir => verify_linux_install_dir(staged_path),
            SwapTargetKind::SingleBinary => {
                if !staged_path.is_file() {
                    return Err(UpdaterError::InvalidArg(format!(
                        "staged single binary `{}` must be a regular file",
                        staged_path.display()
                    )));
                }
                #[cfg(target_os = "linux")]
                {
                    verify_linux_executable_file(staged_path)
                }
                #[cfg(target_os = "windows")]
                {
                    verify_windows_pe_file(staged_path)
                }
                #[cfg(not(any(target_os = "linux", target_os = "windows")))]
                {
                    let head = read_file_head(staged_path)?;
                    if let Some(kind) = detect_archive_magic(&head) {
                        return Err(UpdaterError::InvalidArg(format!(
                            "staged single binary `{}` is a compressed {kind}",
                            staged_path.display()
                        )));
                    }
                    if !has_native_executable_magic(&head) && !head.starts_with(b"#!") {
                        return Err(UpdaterError::InvalidArg(format!(
                            "staged single binary `{}` lacks valid executable magic",
                            staged_path.display()
                        )));
                    }
                    Ok(())
                }
            }
            SwapTargetKind::WindowsStagedDir => {
                let targets = if staged_path.is_dir() {
                    let mut pes = Vec::new();
                    collect_windows_pe_files(staged_path, &mut pes)?;
                    pes.sort();
                    if pes.is_empty() {
                        return Err(UpdaterError::InvalidSignature(format!(
                            "Windows staged directory `{}` contains no .exe or .dll binaries to verify",
                            staged_path.display()
                        )));
                    }
                    pes
                } else {
                    vec![staged_path.to_path_buf()]
                };

                for pe in targets {
                    match crate::native::bridge::platform_bridge_verify_os_signature(&pe)? {
                        Some(()) => {}
                        None => {
                            return Err(UpdaterError::InvalidSignature(format!(
                                "no OS signature verifier bridge registered for `{}`",
                                pe.display()
                            )));
                        }
                    }
                }
                Ok(())
            }
        }
    }

    fn strip_quarantine(
        &self,
        staged_path: &Path,
        kind: SwapTargetKind,
    ) -> Result<(), UpdaterError> {
        if kind != SwapTargetKind::MacOsAppBundle {
            return Ok(());
        }
        #[cfg(target_os = "macos")]
        {
            let _ = std::process::Command::new("xattr")
                .args(["-dr", "com.apple.quarantine"])
                .arg(staged_path)
                .status();
        }
        let _ = staged_path;
        Ok(())
    }
}

fn read_file_head(path: &Path) -> Result<Vec<u8>, UpdaterError> {
    let mut f = File::open(path)?;
    let mut buf = vec![0u8; 512];
    let n = f.read(&mut buf)?;
    buf.truncate(n);
    Ok(buf)
}

/// Returns `true` if `path`'s filename indicates a shared library (`.so`, `.so.<ver>`, `.dylib`,
/// `.dll`) rather than a launchable executable entrypoint.
#[must_use]
pub fn is_shared_library_filename(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let bytes = name.as_bytes();
    let ends_ci = |suffix: &[u8]| {
        bytes.len() > suffix.len()
            && bytes[bytes.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
    };
    if ends_ci(b".so") || ends_ci(b".dylib") || ends_ci(b".dll") {
        return true;
    }
    // Versioned ELF shared objects like `libfoo.so.1` or `libfoo.so.1.2.3`.
    bytes.windows(4).any(|w| w.eq_ignore_ascii_case(b".so."))
}

/// Validates that a Linux multi-file installation directory is non-empty and has a valid
/// executable entrypoint.
///
/// When `.nv-install-root` is present, parses its [`InstallRootDescriptor`](crate::native::InstallRootDescriptor)
/// and verifies the EXACT declared `executable` is a valid `\x7fELF` or `#!` executable (never a
/// shared library). When `.nv-install-root` is absent, recursively scans while excluding shared
/// libraries (`.so`, `.so.*`, `.dylib`, `.dll`).
pub fn verify_linux_install_dir(staged_path: &Path) -> Result<(), UpdaterError> {
    if !staged_path.is_dir() {
        return Err(UpdaterError::InvalidArg(format!(
            "Linux install directory `{}` must be a directory",
            staged_path.display()
        )));
    }
    if staged_path.join(INSTALL_ROOT_MARKER_FILENAME).is_file() {
        let desc = load_install_root_descriptor(staged_path)?;
        let declared_exe = staged_path.join(&desc.executable);
        return verify_linux_executable_file(&declared_exe);
    }
    let mut file_count = 0usize;
    let mut found_exec = false;
    scan_linux_install_dir(staged_path, 0, &mut file_count, &mut found_exec)?;
    if file_count == 0 {
        return Err(UpdaterError::InvalidArg(format!(
            "Linux install directory `{}` is empty",
            staged_path.display()
        )));
    }
    if !found_exec {
        return Err(UpdaterError::InvalidArg(format!(
            "Linux install directory `{}` contains no valid ELF (`\\x7fELF`) or `#!` executable",
            staged_path.display()
        )));
    }
    Ok(())
}

fn scan_linux_install_dir(
    dir: &Path,
    depth: usize,
    file_count: &mut usize,
    found_exec: &mut bool,
) -> Result<(), UpdaterError> {
    if depth > 16 {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            scan_linux_install_dir(&path, depth + 1, file_count, found_exec)?;
        } else if meta.is_file() {
            *file_count = file_count.saturating_add(1);
            if !*found_exec
                && !is_shared_library_filename(&path)
                && verify_linux_executable_file(&path).is_ok()
            {
                *found_exec = true;
            }
        }
    }
    Ok(())
}

/// Validates that a Linux staged artifact is a regular ELF (`\x7fELF`) executable or `#!` script,
/// excluding shared libraries (`.so`, `.so.*`, `.dylib`, `.dll`) and compressed archives.
pub fn verify_linux_executable_file(staged_path: &Path) -> Result<(), UpdaterError> {
    if !staged_path.is_file() {
        return Err(UpdaterError::InvalidArg(format!(
            "Linux staged artifact `{}` must be a regular file",
            staged_path.display()
        )));
    }
    if is_shared_library_filename(staged_path) {
        return Err(UpdaterError::InvalidArg(format!(
            "Linux preflight rejected shared library `{}` as an executable entrypoint",
            staged_path.display()
        )));
    }
    let head = read_file_head(staged_path)?;
    if let Some(kind) = detect_archive_magic(&head) {
        return Err(UpdaterError::InvalidArg(format!(
            "Linux preflight rejected compressed {kind} at `{}` (extract archive before swap)",
            staged_path.display()
        )));
    }
    let is_elf = head.len() >= 4 && &head[0..4] == b"\x7fELF";
    let is_shebang = head.len() >= 2 && &head[0..2] == b"#!";
    if !is_elf && !is_shebang {
        return Err(UpdaterError::InvalidArg(format!(
            "Linux staged artifact `{}` must have valid ELF (`\\x7fELF`) or `#!` magic",
            staged_path.display()
        )));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn verify_windows_pe_file(staged_path: &Path) -> Result<(), UpdaterError> {
    let head = read_file_head(staged_path)?;
    if let Some(kind) = detect_archive_magic(&head) {
        return Err(UpdaterError::InvalidArg(format!(
            "Windows preflight rejected compressed {kind} at `{}`",
            staged_path.display()
        )));
    }
    if !has_native_executable_magic(&head) {
        return Err(UpdaterError::InvalidArg(format!(
            "Windows staged binary `{}` lacks valid PE (`MZ`) magic",
            staged_path.display()
        )));
    }
    match crate::native::bridge::platform_bridge_verify_os_signature(staged_path)? {
        Some(()) => Ok(()),
        None => Err(UpdaterError::InvalidSignature(format!(
            "no OS signature verifier bridge registered for `{}`",
            staged_path.display()
        ))),
    }
}
