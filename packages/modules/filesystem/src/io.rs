//! Cross-platform URI normalization, OS file I/O, and native grant checks for [`crate::NativeFilesystem`].

use crate::FilesystemCapabilities;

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

    fn percent_decode(input: &str) -> Result<String, NvModStatus> {
        let bytes = input.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' {
                if i + 2 >= bytes.len() {
                    return Err(NvModStatus::InvalidArg);
                }
                let (Some(hi), Some(lo)) = (
                    char::from(bytes[i + 1]).to_digit(16),
                    char::from(bytes[i + 2]).to_digit(16),
                ) else {
                    return Err(NvModStatus::InvalidArg);
                };
                let decoded = ((hi << 4) | lo) as u8;
                if decoded == 0 {
                    return Err(NvModStatus::InvalidArg);
                }
                out.push(decoded);
                i += 3;
                continue;
            }
            if bytes[i] == 0 {
                return Err(NvModStatus::InvalidArg);
            }
            out.push(bytes[i]);
            i += 1;
        }
        String::from_utf8(out).map_err(|_| NvModStatus::InvalidArg)
    }

    fn split_uri_scheme(s: &str) -> Option<(&str, &str)> {
        let pos = s.find("://")?;
        if pos == 0 || (cfg!(windows) && pos == 1) {
            return None;
        }
        let scheme = &s[..pos];
        let bytes = scheme.as_bytes();
        if !bytes[0].is_ascii_alphabetic() {
            return None;
        }
        if !bytes[1..]
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        {
            return None;
        }
        Some((scheme, &s[pos + 3..]))
    }

    /// Normalizes a filesystem path or RFC 8089 `file://` URI into an OS [`PathBuf`].
    pub fn normalize_uri_to_path(uri: &str) -> Result<PathBuf, NvModStatus> {
        if uri.is_empty() || uri.contains('\0') {
            return Err(NvModStatus::InvalidArg);
        }
        if let Some((scheme, rest)) = split_uri_scheme(uri) {
            if !scheme.eq_ignore_ascii_case("file") {
                return Err(NvModStatus::Unsupported);
            }
            let (authority, path_part) = if rest.starts_with('/') {
                ("", rest)
            } else {
                let slash = rest.find('/').ok_or(NvModStatus::InvalidArg)?;
                rest.split_at(slash)
            };
            if !authority.is_empty() && !authority.eq_ignore_ascii_case("localhost") {
                #[cfg(windows)]
                {
                    let dec_host = percent_decode(authority)?;
                    if dec_host.is_empty()
                        || dec_host.contains('/')
                        || dec_host.contains('\\')
                    {
                        return Err(NvModStatus::InvalidArg);
                    }
                    let dec_path = percent_decode(path_part)?;
                    if dec_path.is_empty() {
                        return Err(NvModStatus::InvalidArg);
                    }
                    let win_path = dec_path.replace('/', "\\");
                    return Ok(PathBuf::from(format!("\\\\{dec_host}{win_path}")));
                }
                #[cfg(not(windows))]
                {
                    return Err(NvModStatus::InvalidArg);
                }
            }
            let decoded = percent_decode(path_part)?;
            #[cfg(windows)]
            let decoded = if decoded.len() >= 3
                && decoded.as_bytes()[0] == b'/'
                && decoded.as_bytes()[1].is_ascii_alphabetic()
                && decoded.as_bytes()[2] == b':'
            {
                decoded[1..].to_owned()
            } else {
                decoded
            };
            if decoded.is_empty() {
                return Err(NvModStatus::InvalidArg);
            }
            return Ok(PathBuf::from(decoded));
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
        #[cfg(unix)]
        {
            use std::ffi::CString;
            use std::os::unix::ffi::OsStrExt;
            let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
                return GrantState::Denied;
            };
            let amode = match mode {
                AccessMode::Read => libc::R_OK,
                AccessMode::ReadWrite => libc::R_OK | libc::W_OK,
            };
            // SAFETY: `c_path` is a valid NUL-terminated path string.
            let ok = unsafe { libc::access(c_path.as_ptr(), amode) == 0 };
            if ok {
                GrantState::Granted
            } else {
                GrantState::Denied
            }
        }
        #[cfg(not(unix))]
        {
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
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
            return Err(NvModStatus::IoError);
        }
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

    struct IoJob {
        id: u64,
        run: Box<dyn FnOnce(bool) + Send>,
    }

    struct IoWorker {
        tx: std::sync::mpsc::Sender<IoJob>,
        cancelled: std::sync::Arc<std::sync::Mutex<std::collections::HashSet<u64>>>,
        next_id: std::sync::atomic::AtomicU64,
    }

    fn worker() -> &'static IoWorker {
        static WORKER: std::sync::OnceLock<IoWorker> = std::sync::OnceLock::new();
        WORKER.get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::channel::<IoJob>();
            let cancelled =
                std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashSet::<u64>::new()));
            let cancelled_bg = std::sync::Arc::clone(&cancelled);
            let _ = std::thread::Builder::new()
                .name("nv-filesystem-io".into())
                .spawn(move || {
                    while let Ok(job) = rx.recv() {
                        let is_cancelled = cancelled_bg
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .remove(&job.id);
                        (job.run)(is_cancelled);
                    }
                });
            IoWorker {
                tx,
                cancelled,
                next_id: std::sync::atomic::AtomicU64::new(1),
            }
        })
    }

    pub fn spawn_io<T: Send + 'static>(
        work: impl FnOnce() -> Result<T, NvModStatus> + Send + 'static,
        on_done: Box<dyn FnOnce(Result<T, NvModStatus>) + Send>,
    ) -> Option<u64> {
        let w = worker();
        let id = w
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            .max(1);
        let job = IoJob {
            id,
            run: Box::new(move |cancelled| {
                if cancelled {
                    on_done(Err(NvModStatus::Cancelled));
                } else {
                    on_done(work());
                }
            }),
        };
        if let Err(err) = w.tx.send(job) {
            (err.0.run)(false);
            return None;
        }
        Some(id)
    }

    pub fn cancel_io(request_id: u64) {
        if request_id == 0 {
            return;
        }
        let mut guard = worker()
            .cancelled
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guard.len() >= 1024 {
            guard.clear();
        }
        guard.insert(request_id);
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

    pub fn spawn_io<T: Send + 'static>(
        work: impl FnOnce() -> Result<T, NvModStatus> + Send + 'static,
        on_done: Box<dyn FnOnce(Result<T, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(work());
        None
    }

    pub fn cancel_io(_request_id: u64) {}
}

pub use host::{
    cancel_io, check_grant, delete_file, persist_grant, read_file, release_grant, request_grant,
    resolve_grant, spawn_io, write_file,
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
