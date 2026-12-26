//! Verified native desktop payload materialization before preflight & swap.
//!
//! Ensures the desktop swapper NEVER overwrites a live executable or `.app` bundle with a raw
//! compressed archive (`.tar.zst`, `.zip`, `.gz`) or an installer package (`.dmg`, `.pkg`,
//! `.deb`, `.rpm`, `.msix`, setup `.exe`).

use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use crate::error::UpdaterError;
use crate::native::swap::SwapTargetKind;
#[cfg(feature = "native")]
use crate::native::tar_extract::extract_tar_zst_secure;
use crate::native::verify::verify_linux_install_dir;
use crate::native::zip_extract::extract_zip_secure;
use crate::spec::PayloadFormat;

/// Maximum total uncompressed bytes allowed during archive extraction (`512 MiB`).
pub const MAX_EXTRACTED_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
/// Maximum single extracted file size (`256 MiB`).
pub const MAX_SINGLE_FILE_BYTES: u64 = 256 * 1024 * 1024;
/// Maximum number of archive entries allowed during extraction.
pub const MAX_EXTRACTED_FILES: usize = 16_384;

/// Output of [`materialize_native_payload`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterializedPayload {
    /// Materialized path ready for preflight verification and atomic swap (`.app` bundle,
    /// executable binary, or extracted install directory).
    pub path: PathBuf,
    /// Optional target layout hint derived from the materialized artifact structure.
    pub target_kind_hint: Option<SwapTargetKind>,
}

/// Detects compressed archive magic bytes (zstd, gzip, zip, or `ustar` tar header).
#[must_use]
pub fn detect_archive_magic(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 4 && bytes[0..4] == [0x28, 0xB5, 0x2F, 0xFD] {
        return Some("zstd archive");
    }
    if bytes.len() >= 2 && bytes[0..2] == [0x1F, 0x8B] {
        return Some("gzip archive");
    }
    if bytes.len() >= 4
        && (&bytes[0..4] == b"PK\x03\x04"
            || &bytes[0..4] == b"PK\x05\x06"
            || &bytes[0..4] == b"PK\x07\x08")
    {
        return Some("zip archive");
    }
    if bytes.len() >= 262 && &bytes[257..262] == b"ustar" {
        return Some("tar archive");
    }
    None
}

/// Returns `true` when `bytes` begins with valid native executable magic:
/// ELF (`\x7fELF`), Mach-O (32/64/Fat), or PE (`MZ`).
#[must_use]
pub fn has_native_executable_magic(bytes: &[u8]) -> bool {
    if bytes.len() >= 4 && &bytes[0..4] == b"\x7fELF" {
        return true;
    }
    if bytes.len() >= 4
        && matches!(
            [bytes[0], bytes[1], bytes[2], bytes[3]],
            [0xFE, 0xED, 0xFA, 0xCE]
                | [0xCE, 0xFA, 0xED, 0xFE]
                | [0xFE, 0xED, 0xFA, 0xCF]
                | [0xCF, 0xFA, 0xED, 0xFE]
                | [0xCA, 0xFE, 0xBA, 0xBE]
                | [0xBE, 0xBA, 0xFE, 0xCA]
        )
    {
        return true;
    }
    bytes.len() >= 2 && &bytes[0..2] == b"MZ"
}

/// Validates that a raw/AppImage file on disk is NOT a compressed archive and begins with a valid
/// ELF, Mach-O, or PE executable header.
pub fn validate_raw_executable_file(path: &Path) -> Result<(), UpdaterError> {
    let mut f = File::open(path)?;
    let mut head = [0u8; 512];
    let n = f.read(&mut head)?;
    let slice = &head[..n];
    if let Some(kind) = detect_archive_magic(slice) {
        return Err(UpdaterError::InvalidArg(format!(
            "refusing to treat {kind} `{}` as a raw executable binary",
            path.display()
        )));
    }
    if !has_native_executable_magic(slice) {
        return Err(UpdaterError::InvalidArg(format!(
            "raw binary `{}` lacks valid ELF, Mach-O, or PE magic bytes",
            path.display()
        )));
    }
    Ok(())
}

/// Materializes a verified downloaded native payload according to `format` into `work_dir`,
/// ready for `DesktopSwapApplier` preflight and swap.
pub fn materialize_native_payload(
    downloaded_path: &Path,
    format: PayloadFormat,
    work_dir: &Path,
    preferred_target_kind: Option<SwapTargetKind>,
) -> Result<MaterializedPayload, UpdaterError> {
    if format.is_installer_only() {
        return Err(UpdaterError::Unsupported(format!(
            "payload format `{format:?}` is an OS installer package and cannot be applied via raw DesktopSwapApplier"
        )));
    }
    match format {
        PayloadFormat::RawBinary => {
            validate_raw_executable_file(downloaded_path)?;
            Ok(MaterializedPayload {
                path: downloaded_path.to_path_buf(),
                target_kind_hint: Some(SwapTargetKind::SingleBinary),
            })
        }
        PayloadFormat::AppImage => {
            validate_raw_executable_file(downloaded_path)?;
            Ok(MaterializedPayload {
                path: downloaded_path.to_path_buf(),
                target_kind_hint: Some(SwapTargetKind::LinuxAppImage),
            })
        }
        PayloadFormat::TarZst => {
            #[cfg(feature = "native")]
            {
                let extract_dir = prepare_extract_dir(work_dir)?;
                extract_tar_zst_secure(downloaded_path, &extract_dir)?;
                locate_materialized_root(&extract_dir, PayloadFormat::TarZst, preferred_target_kind)
            }
            #[cfg(not(feature = "native"))]
            {
                let _ = (downloaded_path, work_dir, preferred_target_kind);
                Err(UpdaterError::Unsupported(
                    "TarZst extraction requires the `native` feature".into(),
                ))
            }
        }
        PayloadFormat::Zip => {
            let extract_dir = prepare_extract_dir(work_dir)?;
            extract_zip_secure(downloaded_path, &extract_dir)?;
            locate_materialized_root(&extract_dir, PayloadFormat::Zip, preferred_target_kind)
        }
        PayloadFormat::Unknown => Err(UpdaterError::InvalidArg(format!(
            "refusing to materialize native payload `{}` with Unknown format",
            downloaded_path.display()
        ))),
        PayloadFormat::Dmg
        | PayloadFormat::Pkg
        | PayloadFormat::Msix
        | PayloadFormat::Deb
        | PayloadFormat::Rpm
        | PayloadFormat::ExeInstaller => unreachable!("handled by is_installer_only above"),
    }
}

fn prepare_extract_dir(work_dir: &Path) -> Result<PathBuf, UpdaterError> {
    let extract_dir = work_dir.join("extracted");
    if extract_dir.exists() {
        fs::remove_dir_all(&extract_dir)?;
    }
    fs::create_dir_all(&extract_dir)?;
    Ok(extract_dir)
}

/// Validates and normalizes a relative archive entry path, rejecting `..`, absolute paths,
/// Windows drive prefixes, backslashes, and NUL/control bytes.
pub(crate) fn validate_archive_rel_path(raw: &str) -> Result<PathBuf, UpdaterError> {
    if raw.bytes().any(|b| b == 0 || b < 0x20 || b == 0x7f) {
        return Err(UpdaterError::InvalidArg(format!(
            "archive path `{raw}` contains invalid control/NUL characters"
        )));
    }
    if raw.starts_with('/') || raw.starts_with('\\') || raw.contains('\\') {
        return Err(UpdaterError::InvalidArg(format!(
            "archive path `{raw}` must be a forward-slash relative path"
        )));
    }
    if raw.len() >= 2 && raw.as_bytes()[0].is_ascii_alphabetic() && raw.as_bytes()[1] == b':' {
        return Err(UpdaterError::InvalidArg(format!(
            "archive path `{raw}` contains a Windows drive prefix"
        )));
    }
    let mut clean = PathBuf::new();
    for comp in Path::new(raw).components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => {
                if seg.to_string_lossy().contains(':') {
                    return Err(UpdaterError::InvalidArg(format!(
                        "archive path `{raw}` contains disallowed `:`"
                    )));
                }
                clean.push(seg);
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(UpdaterError::InvalidArg(format!(
                    "archive path `{raw}` escapes extraction root"
                )));
            }
        }
    }
    Ok(clean)
}

fn locate_materialized_root(
    extract_dir: &Path,
    format: PayloadFormat,
    preferred: Option<SwapTargetKind>,
) -> Result<MaterializedPayload, UpdaterError> {
    let top_entries = read_sorted_entries(extract_dir)?;
    if top_entries.is_empty() {
        return Err(UpdaterError::InvalidArg("extracted archive is empty".into()));
    }

    if let Some(app_bundle) = find_app_bundle(&top_entries)? {
        return Ok(MaterializedPayload {
            path: app_bundle,
            target_kind_hint: Some(SwapTargetKind::MacOsAppBundle),
        });
    }
    if preferred == Some(SwapTargetKind::MacOsAppBundle) {
        return Err(UpdaterError::InvalidArg(
            "extracted macOS archive does not contain a `.app` bundle".into(),
        ));
    }

    if preferred == Some(SwapTargetKind::WindowsStagedDir) {
        let root = if top_entries.len() == 1 && top_entries[0].is_dir() {
            top_entries[0].clone()
        } else {
            extract_dir.to_path_buf()
        };
        return Ok(MaterializedPayload {
            path: root,
            target_kind_hint: Some(SwapTargetKind::WindowsStagedDir),
        });
    }

    if preferred == Some(SwapTargetKind::LinuxInstallDir) {
        let root = if top_entries.len() == 1 && top_entries[0].is_dir() {
            top_entries[0].clone()
        } else {
            extract_dir.to_path_buf()
        };
        verify_linux_install_dir(&root)?;
        return Ok(MaterializedPayload {
            path: root,
            target_kind_hint: Some(SwapTargetKind::LinuxInstallDir),
        });
    }

    if top_entries.len() == 1 && top_entries[0].is_file() {
        validate_raw_executable_file(&top_entries[0])?;
        return Ok(MaterializedPayload {
            path: top_entries[0].clone(),
            target_kind_hint: Some(SwapTargetKind::SingleBinary),
        });
    }

    if top_entries.len() == 1 && top_entries[0].is_dir() {
        let nested = read_sorted_entries(&top_entries[0])?;
        if nested.len() == 1
            && nested[0].is_file()
            && validate_raw_executable_file(&nested[0]).is_ok()
        {
            return Ok(MaterializedPayload {
                path: nested[0].clone(),
                target_kind_hint: Some(SwapTargetKind::SingleBinary),
            });
        }
        let dir_root = top_entries[0].clone();
        if format == PayloadFormat::TarZst {
            verify_linux_install_dir(&dir_root)?;
            return Ok(MaterializedPayload {
                path: dir_root,
                target_kind_hint: Some(SwapTargetKind::LinuxInstallDir),
            });
        }
        return Ok(MaterializedPayload {
            path: dir_root,
            target_kind_hint: Some(SwapTargetKind::WindowsStagedDir),
        });
    }

    if format == PayloadFormat::TarZst {
        verify_linux_install_dir(extract_dir)?;
        return Ok(MaterializedPayload {
            path: extract_dir.to_path_buf(),
            target_kind_hint: Some(SwapTargetKind::LinuxInstallDir),
        });
    }

    Ok(MaterializedPayload {
        path: extract_dir.to_path_buf(),
        target_kind_hint: preferred.or(Some(SwapTargetKind::WindowsStagedDir)),
    })
}

fn read_sorted_entries(dir: &Path) -> Result<Vec<PathBuf>, UpdaterError> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == "__MACOSX" || n == ".DS_Store")
        {
            continue;
        }
        out.push(path);
    }
    out.sort();
    Ok(out)
}

fn is_app_bundle_dir(path: &Path) -> bool {
    path.is_dir()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
}

fn find_app_bundle(top_entries: &[PathBuf]) -> Result<Option<PathBuf>, UpdaterError> {
    for p in top_entries {
        if is_app_bundle_dir(p) {
            return Ok(Some(p.clone()));
        }
    }
    if top_entries.len() == 1 && top_entries[0].is_dir() {
        for p in read_sorted_entries(&top_entries[0])? {
            if is_app_bundle_dir(&p) {
                return Ok(Some(p));
            }
        }
    }
    Ok(None)
}
