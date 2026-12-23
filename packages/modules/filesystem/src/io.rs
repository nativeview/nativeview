//! Cross-platform URI normalization, OS file I/O, and native grant checks for [`crate::NativeFilesystem`].

use nativeview_abi::NvModStatus;

use crate::{AccessMode, FilesystemCapabilities, GrantState};

/// Returns the capability matrix of [`crate::NativeFilesystem`] on the current target.
pub const fn native_capabilities() -> FilesystemCapabilities {
    #[cfg(target_arch = "wasm32")]
    {
        FilesystemCapabilities {
            supports_app_storage: false,
            supports_user_dirs: false,
            supports_pick_files: false,
            supports_pick_directories: false,
            supports_save_in_place: false,
            supports_file_io: false,
            supports_persistable_grants: false,
            supports_raw_paths: false,
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let has_picker = cfg!(any(
            target_os = "macos",
            target_os = "windows",
            all(target_os = "linux", nv_linux_gio)
        ));
        FilesystemCapabilities {
            supports_app_storage: true,
            supports_user_dirs: !cfg!(target_os = "ios"),
            supports_pick_files: has_picker,
            supports_pick_directories: has_picker,
            supports_save_in_place: has_picker,
            supports_file_io: true,
            supports_persistable_grants: true,
            supports_raw_paths: true,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod host {
    use std::io::ErrorKind;
    use std::path::{Path, PathBuf};

    use nativeview_abi::NvModStatus;

    use crate::{AccessMode, GrantState};

    fn hex_val(b: u8) -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    }

    fn percent_decode(input: &str) -> Result<String, NvModStatus> {
        let bytes = input.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 2 < bytes.len() {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    let decoded = (hi << 4) | lo;
                    if decoded == 0 {
                        return Err(NvModStatus::InvalidArg);
                    }
                    out.push(decoded);
                    i += 3;
                    continue;
                }
            }
            if bytes[i] == 0 {
                return Err(NvModStatus::InvalidArg);
            }
            out.push(bytes[i]);
            i += 1;
        }
        String::from_utf8(out).map_err(|_| NvModStatus::InvalidArg)
    }

    fn has_other_uri_scheme(s: &str) -> bool {
        let Some(pos) = s.find("://") else {
            return false;
        };
        if pos < 2 {
            return false;
        }
        s.as_bytes()[..pos]
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    }

    /// Normalizes a filesystem path or `file://` URI into an OS [`PathBuf`].
    pub fn normalize_uri_to_path(uri: &str) -> Result<PathBuf, NvModStatus> {
        if uri.is_empty() || uri.contains('\0') {
            return Err(NvModStatus::InvalidArg);
        }
        if let Some(rest) = uri.strip_prefix("file://") {
            let stripped = rest.strip_prefix("localhost").unwrap_or(rest);
            let mut decoded = percent_decode(stripped)?;
            #[cfg(windows)]
            if decoded.len() >= 3
                && decoded.as_bytes()[0] == b'/'
                && decoded.as_bytes()[1].is_ascii_alphabetic()
                && decoded.as_bytes()[2] == b':'
            {
                decoded.remove(0);
            }
            if decoded.is_empty() {
                return Err(NvModStatus::InvalidArg);
            }
            return Ok(PathBuf::from(decoded));
        }
        if has_other_uri_scheme(uri) {
            return Err(NvModStatus::Unsupported);
        }
        Ok(PathBuf::from(uri))
    }

    pub fn map_io_error(err: std::io::Error) -> NvModStatus {
        match err.kind() {
            ErrorKind::NotFound => NvModStatus::NotFound,
            ErrorKind::PermissionDenied => NvModStatus::PermissionDenied,
            ErrorKind::InvalidInput => NvModStatus::InvalidArg,
            _ => NvModStatus::IoError,
        }
    }

    fn check_path_access(path: &Path, mode: AccessMode) -> GrantState {
        let Ok(meta) = std::fs::metadata(path) else {
            return GrantState::Denied;
        };
        if meta.is_dir() {
            let readable = std::fs::read_dir(path).is_ok();
            let granted = match mode {
                AccessMode::Read => readable,
                AccessMode::ReadWrite => readable && !meta.permissions().readonly(),
            };
            return if granted {
                GrantState::Granted
            } else {
                GrantState::Denied
            };
        }
        let opened = match mode {
            AccessMode::Read => std::fs::File::open(path).is_ok(),
            AccessMode::ReadWrite => std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(path)
                .is_ok(),
        };
        if opened {
            GrantState::Granted
        } else {
            GrantState::Denied
        }
    }

    pub fn read_file(uri: &str) -> Result<Vec<u8>, NvModStatus> {
        let path = normalize_uri_to_path(uri)?;
        std::fs::read(&path).map_err(map_io_error)
    }

    pub fn write_file(uri: &str, data: &[u8]) -> Result<(), NvModStatus> {
        let path = normalize_uri_to_path(uri)?;
        std::fs::write(&path, data).map_err(map_io_error)
    }

    pub fn delete_file(uri: &str) -> Result<(), NvModStatus> {
        let path = normalize_uri_to_path(uri)?;
        std::fs::remove_file(&path).map_err(map_io_error)
    }

    pub fn persist_grant(uri: &str, mode: AccessMode) -> Result<String, NvModStatus> {
        let path = normalize_uri_to_path(uri)?;
        let canonical = std::fs::canonicalize(&path).map_err(map_io_error)?;
        if check_path_access(&canonical, mode) != GrantState::Granted {
            return Err(NvModStatus::PermissionDenied);
        }
        Ok(canonical.to_string_lossy().into_owned())
    }

    pub fn resolve_grant(token: &str) -> Result<String, NvModStatus> {
        let path = normalize_uri_to_path(token)?;
        let canonical = std::fs::canonicalize(&path).map_err(map_io_error)?;
        Ok(canonical.to_string_lossy().into_owned())
    }

    pub fn check_grant(uri: &str, mode: AccessMode) -> Result<GrantState, NvModStatus> {
        let path = normalize_uri_to_path(uri)?;
        Ok(check_path_access(&path, mode))
    }

    pub fn request_grant(uri: &str, mode: AccessMode) -> Result<GrantState, NvModStatus> {
        check_grant(uri, mode)
    }

    pub fn release_grant(token: &str) -> Result<(), NvModStatus> {
        let _ = normalize_uri_to_path(token)?;
        Ok(())
    }
}

#[cfg(target_arch = "wasm32")]
mod host {
    use nativeview_abi::NvModStatus;

    use crate::{AccessMode, GrantState};

    pub fn read_file(_uri: &str) -> Result<Vec<u8>, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    pub fn write_file(_uri: &str, _data: &[u8]) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    pub fn delete_file(_uri: &str) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    pub fn persist_grant(_uri: &str, _mode: AccessMode) -> Result<String, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    pub fn resolve_grant(_token: &str) -> Result<String, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    pub fn check_grant(_uri: &str, _mode: AccessMode) -> Result<GrantState, NvModStatus> {
        Ok(GrantState::Unsupported)
    }

    pub fn request_grant(_uri: &str, _mode: AccessMode) -> Result<GrantState, NvModStatus> {
        Ok(GrantState::Unsupported)
    }

    pub fn release_grant(_token: &str) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
}

pub use host::{
    check_grant, delete_file, persist_grant, read_file, release_grant, request_grant,
    resolve_grant, write_file,
};

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    all(target_os = "linux", nv_linux_gio)
)))]
pub(crate) mod fallback_platform {
    use nativeview_host_services::ServiceError;

    use crate::{FilePickerOptions, SaveFileOptions, StandardPathKind};

    #[cfg(not(target_arch = "wasm32"))]
    pub fn standard_path(kind: StandardPathKind) -> Result<String, ServiceError> {
        use std::path::PathBuf;
        let non_empty_env = |key: &str| {
            std::env::var_os(key)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        if kind == StandardPathKind::Temp {
            return Ok(std::env::temp_dir().to_string_lossy().into_owned());
        }
        let home = non_empty_env("HOME")
            .ok_or_else(|| ServiceError::IoError("HOME environment variable unset".into()))?;
        let path = match kind {
            StandardPathKind::Data => {
                non_empty_env("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local").join("share"))
            }
            StandardPathKind::Cache => {
                non_empty_env("XDG_CACHE_HOME").unwrap_or_else(|| home.join(".cache"))
            }
            StandardPathKind::Config => {
                non_empty_env("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"))
            }
            StandardPathKind::Documents => {
                non_empty_env("XDG_DOCUMENTS_DIR").unwrap_or_else(|| home.join("Documents"))
            }
            StandardPathKind::Downloads => {
                non_empty_env("XDG_DOWNLOAD_DIR").unwrap_or_else(|| home.join("Downloads"))
            }
            StandardPathKind::Temp => std::env::temp_dir(),
        };
        Ok(path.to_string_lossy().into_owned())
    }

    #[cfg(target_arch = "wasm32")]
    pub fn standard_path(_kind: StandardPathKind) -> Result<String, ServiceError> {
        Err(ServiceError::Unsupported)
    }

    pub fn pick_files(_opts: &FilePickerOptions) -> Result<Vec<String>, ServiceError> {
        Err(ServiceError::Unsupported)
    }

    pub fn save_file(_opts: &SaveFileOptions) -> Result<Option<String>, ServiceError> {
        Err(ServiceError::Unsupported)
    }
}
