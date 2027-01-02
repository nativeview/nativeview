//! Cross-platform standard OS directories, asynchronous native file/folder pickers, and sandboxed
//! `nv-path://` asset loading for **Native View Engine**.
//!
//! ## Capabilities
//!
//! - **Standard OS directories** ([`StandardPathKind`]): Resolve `Data`, `Cache`, `Config`,
//!   `Temp`, `Documents`, and `Downloads` across macOS, iOS, Android, Windows, and Linux.
//! - **Asynchronous native pickers**: Open single files, multiple files, folders (`pick_files`
//!   with [`FilePickerOptions`] and [`FileFilter`]), and save dialogs (`save_file` with
//!   [`SaveFileOptions`]) without blocking the UI thread.
//! - **Sandboxed `nv-path://` assets**: Serve app-scoped files under `<OS dir>/<app_dir>/<rel>`
//!   via [`StandardPathAssetSource`] and [`register_standard_path_assets`] with traversal,
//!   symlink-escape, regular-file, and byte-size guards.
//! - **Headless testing**: Use [`MemoryFilesystem`] for deterministic tests with no OS dialogs or
//!   disk side effects.
//!
//! ## Quick Start
//!
//! ```rust
//! use std::sync::{Arc, Mutex};
//! use nativeview_filesystem::{
//!     FileFilter, FilePickerOptions, FilesystemAsyncBackend, FilesystemBackend,
//!     MemoryFilesystem, StandardPathKind,
//! };
//!
//! let fs = MemoryFilesystem::new();
//! let docs = fs.standard_path(StandardPathKind::Documents).unwrap();
//! assert_eq!(docs, "/mem/documents");
//!
//! let picked = Arc::new(Mutex::new(Vec::new()));
//! let picked_out = Arc::clone(&picked);
//! fs.pick_files(
//!     FilePickerOptions {
//!         title: Some("Open Document".into()),
//!         initial_dir: Some(docs),
//!         filters: vec![FileFilter::new("Documents", ["txt", "md"])],
//!         allow_multiple: false,
//!         pick_directories: false,
//!     },
//!     Box::new(move |res| {
//!         if let Ok(paths) = res {
//!             *picked_out.lock().unwrap() = paths;
//!         }
//!     }),
//! );
//! assert_eq!(*picked.lock().unwrap(), vec!["/mem/documents/sample.txt"]);
//! ```
//!
//! ## Features
//!
//! - `spec` *(default)*: Client types, traits, [`MemoryFilesystem`], and
//!   [`StandardPathAssetSource`]. Links no OS frameworks — keep this default for app dynamic
//!   libraries.
//! - `native` *(opt-in)*: Compiles and links the per-OS C/Objective-C core (AppKit/UIKit,
//!   Win32/COM, Linux GIO XDG Portal) and enables `NativeFilesystem` and `native_standard_path`.
//!   Enable only in host binaries or OS integration tests.
//!
//! ## Documentation & Example
//!
//! - Full module guides: [Filesystem Docs](https://nativeview.org/docs/modules/filesystem)
//!   (colocated in `packages/modules/filesystem/docs/`)
//! - Runnable demo app: `packages/modules/filesystem/example/`

pub mod asset_source;
mod dropped;
pub use dropped::{
    AsyncDroppedRead, DEFAULT_DROPPED_CHUNK_SIZE, DroppedFile, DroppedFileCancelToken,
    DroppedFileStream, DroppedReadCancellation,
};
#[cfg(feature = "devtools")]
pub mod devtools;
#[cfg(feature = "native")]
mod io;
pub mod spec;
mod uri;
#[cfg(feature = "native")]
pub mod native;

use std::collections::BTreeMap;
use std::sync::Mutex;

pub use asset_source::{register_standard_path_assets, StandardPathAssetSource, DEFAULT_ASSET_PATH_KINDS};

pub use uri::uri_file_name;
pub use spec::{
    box_filesystem_host_ops, AccessMode, DirectFilesystemClient, FileFilter, FilePickerOptions,
    FilesystemAsyncBackend, FilesystemBackend, FilesystemCapabilities, FilesystemContract,
    FilesystemProvider, FilesystemService, GrantState, NvModFilesystemHostOps, SaveFileOptions,
    StandardPathKind, NV_MOD_FILESYSTEM_SCHEMA_HASH, NV_MOD_FILESYSTEM_SERVICE_ID,
};
use nativeview_abi::NvModStatus;
use nativeview_host_services::{ServiceSlot, ServiceSlotId, SLOT_FILESYSTEM};

#[cfg(feature = "native")]
pub use native::{native_standard_path, NativeFilesystem};
#[cfg(feature = "devtools")]
pub use devtools::{
    filesystem_devtools_plugin, register_filesystem_devtools_plugin, FilesystemDevToolsRecorder,
    FilesystemOpEntry, FilesystemOpKind, FilesystemRootEntry, FilesystemStats,
    DEFAULT_FS_LOG_CAPACITY, FILESYSTEM_DEVTOOLS_PLUGIN_ID,
};

pub const METHOD_CAPABILITIES: u32 = spec::NV_MOD_FILESYSTEM_METHOD_CAPABILITIES;
pub const METHOD_STANDARD_PATH: u32 = spec::NV_MOD_FILESYSTEM_METHOD_STANDARD_PATH;
pub const METHOD_PICK_FILES: u32 = spec::NV_MOD_FILESYSTEM_METHOD_PICK_FILES;
pub const METHOD_SAVE_FILE: u32 = spec::NV_MOD_FILESYSTEM_METHOD_SAVE_FILE;
pub const METHOD_READ_FILE: u32 = spec::NV_MOD_FILESYSTEM_METHOD_READ_FILE;
pub const METHOD_WRITE_FILE: u32 = spec::NV_MOD_FILESYSTEM_METHOD_WRITE_FILE;
pub const METHOD_DELETE_FILE: u32 = spec::NV_MOD_FILESYSTEM_METHOD_DELETE_FILE;
pub const METHOD_PERSIST_GRANT: u32 = spec::NV_MOD_FILESYSTEM_METHOD_PERSIST_GRANT;
pub const METHOD_RESOLVE_GRANT: u32 = spec::NV_MOD_FILESYSTEM_METHOD_RESOLVE_GRANT;
pub const METHOD_CHECK_GRANT: u32 = spec::NV_MOD_FILESYSTEM_METHOD_CHECK_GRANT;
pub const METHOD_REQUEST_GRANT: u32 = spec::NV_MOD_FILESYSTEM_METHOD_REQUEST_GRANT;
pub const METHOD_RELEASE_GRANT: u32 = spec::NV_MOD_FILESYSTEM_METHOD_RELEASE_GRANT;

impl FileFilter {
    pub fn new(
        name: impl Into<String>,
        extensions: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            name: name.into(),
            extensions: extensions.into_iter().map(Into::into).collect(),
        }
    }
}

impl ServiceSlot for FilesystemService {
    const SLOT: ServiceSlotId = SLOT_FILESYSTEM;
}

struct MemoryFilesystemState {
    capabilities: FilesystemCapabilities,
    standard_paths: BTreeMap<u8, String>,
    pick_files_result: Result<Vec<String>, NvModStatus>,
    save_file_result: Result<Option<String>, NvModStatus>,
    files: BTreeMap<String, Vec<u8>>,
    grants: BTreeMap<String, (String, AccessMode)>,
    grant_overrides: BTreeMap<(String, u8), GrantState>,
    next_grant_id: u64,
}

fn validate_mem_arg(value: &str) -> Result<(), NvModStatus> {
    if value.is_empty() || value.contains('\0') {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

const fn mode_covers(granted: AccessMode, requested: AccessMode) -> bool {
    matches!(
        (granted, requested),
        (AccessMode::ReadWrite, _) | (AccessMode::Read, AccessMode::Read)
    )
}

/// Deterministic in-memory [`FilesystemBackend`] for tests and headless environments.
pub struct MemoryFilesystem {
    state: Mutex<MemoryFilesystemState>,
}

impl Default for MemoryFilesystem {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryFilesystem {
    pub fn new() -> Self {
        let mut standard_paths = BTreeMap::new();
        standard_paths.insert(StandardPathKind::Data as u8, "/mem/data".into());
        standard_paths.insert(StandardPathKind::Cache as u8, "/mem/cache".into());
        standard_paths.insert(StandardPathKind::Config as u8, "/mem/config".into());
        standard_paths.insert(StandardPathKind::Temp as u8, "/mem/tmp".into());
        standard_paths.insert(StandardPathKind::Documents as u8, "/mem/documents".into());
        standard_paths.insert(StandardPathKind::Downloads as u8, "/mem/downloads".into());
        Self {
            state: Mutex::new(MemoryFilesystemState {
                capabilities: FilesystemCapabilities {
                    supports_app_storage: true,
                    supports_user_dirs: true,
                    supports_pick_files: true,
                    supports_pick_directories: true,
                    supports_save_in_place: true,
                    supports_file_io: true,
                    supports_persistable_grants: true,
                    supports_raw_paths: true,
                },
                standard_paths,
                pick_files_result: Ok(vec!["/mem/documents/sample.txt".into()]),
                save_file_result: Ok(Some("/mem/documents/output.bin".into())),
                files: BTreeMap::new(),
                grants: BTreeMap::new(),
                grant_overrides: BTreeMap::new(),
                next_grant_id: 1,
            }),
        }
    }

    pub fn set_capabilities(&self, capabilities: FilesystemCapabilities) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .capabilities = capabilities;
    }

    pub fn set_standard_path(&self, kind: StandardPathKind, path: impl Into<String>) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .standard_paths
            .insert(kind as u8, path.into());
    }

    pub fn set_pick_files_result(&self, res: Result<Vec<String>, NvModStatus>) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pick_files_result = res;
    }

    pub fn set_save_file_result(&self, res: Result<Option<String>, NvModStatus>) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .save_file_result = res;
    }

    pub fn set_file(&self, uri: impl Into<String>, data: impl Into<Vec<u8>>) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .files
            .insert(uri.into(), data.into());
    }

    pub fn file_bytes(&self, uri: &str) -> Option<Vec<u8>> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .files
            .get(uri)
            .cloned()
    }

    pub fn set_grant_state(&self, uri: impl Into<String>, mode: AccessMode, state: GrantState) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .grant_overrides
            .insert((uri.into(), mode as u8), state);
    }

    fn remove_entry<V>(
        &self,
        key: &str,
        map: impl FnOnce(&mut MemoryFilesystemState) -> &mut BTreeMap<String, V>,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        let res = validate_mem_arg(key).and_then(|()| {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            map(&mut guard)
                .remove(key)
                .map(|_| ())
                .ok_or(NvModStatus::NotFound)
        });
        on_done(res);
        None
    }
}

impl FilesystemBackend for MemoryFilesystem {
    fn capabilities(&self) -> Result<FilesystemCapabilities, NvModStatus> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .capabilities)
    }

    fn standard_path(&self, kind: StandardPathKind) -> Result<String, NvModStatus> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .standard_paths
            .get(&(kind as u8))
            .cloned()
            .ok_or(NvModStatus::NotFound)
    }
}

impl FilesystemAsyncBackend for MemoryFilesystem {
    fn pick_files(
        &self,
        _opts: FilePickerOptions,
        on_done: Box<dyn FnOnce(Result<Vec<String>, NvModStatus>) + Send>,
    ) -> Option<u64> {
        let res = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pick_files_result
            .clone();
        on_done(res);
        None
    }

    fn save_file(
        &self,
        _opts: SaveFileOptions,
        on_done: Box<dyn FnOnce(Result<Option<String>, NvModStatus>) + Send>,
    ) -> Option<u64> {
        let res = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .save_file_result
            .clone();
        on_done(res);
        None
    }

    fn read_file(
        &self,
        uri: &str,
        on_done: Box<dyn FnOnce(Result<Vec<u8>, NvModStatus>) + Send>,
    ) -> Option<u64> {
        let res = validate_mem_arg(uri).and_then(|()| {
            self.state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .files
                .get(uri)
                .cloned()
                .ok_or(NvModStatus::NotFound)
        });
        on_done(res);
        None
    }

    fn write_file(
        &self,
        uri: &str,
        data: &[u8],
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        let res = validate_mem_arg(uri).map(|()| {
            self.state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .files
                .insert(uri.to_owned(), data.to_vec());
        });
        on_done(res);
        None
    }

    fn delete_file(
        &self,
        uri: &str,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        self.remove_entry(uri, |s| &mut s.files, on_done)
    }

    fn persist_grant(
        &self,
        uri: &str,
        mode: AccessMode,
        on_done: Box<dyn FnOnce(Result<String, NvModStatus>) + Send>,
    ) -> Option<u64> {
        let res = validate_mem_arg(uri).map(|()| {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let id = guard.next_grant_id;
            guard.next_grant_id = id.wrapping_add(1).max(1);
            let token = format!("mem-grant-{id}");
            guard
                .grants
                .insert(token.clone(), (uri.to_owned(), mode));
            token
        });
        on_done(res);
        None
    }

    fn resolve_grant(
        &self,
        token: &str,
        on_done: Box<dyn FnOnce(Result<String, NvModStatus>) + Send>,
    ) -> Option<u64> {
        let res = validate_mem_arg(token).and_then(|()| {
            self.state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .grants
                .get(token)
                .map(|(uri, _)| uri.clone())
                .ok_or(NvModStatus::NotFound)
        });
        on_done(res);
        None
    }

    fn check_grant(
        &self,
        uri: &str,
        mode: AccessMode,
        on_done: Box<dyn FnOnce(Result<GrantState, NvModStatus>) + Send>,
    ) -> Option<u64> {
        let res = validate_mem_arg(uri).map(|()| {
            let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(&state) = guard.grant_overrides.get(&(uri.to_owned(), mode as u8)) {
                return state;
            }
            if mode == AccessMode::Read
                && guard
                    .grant_overrides
                    .get(&(uri.to_owned(), AccessMode::ReadWrite as u8))
                    == Some(&GrantState::Granted)
            {
                return GrantState::Granted;
            }
            for (stored_uri, stored_mode) in guard.grants.values() {
                if stored_uri == uri && mode_covers(*stored_mode, mode) {
                    return GrantState::Granted;
                }
            }
            GrantState::Prompt
        });
        on_done(res);
        None
    }

    fn request_grant(
        &self,
        uri: &str,
        mode: AccessMode,
        on_done: Box<dyn FnOnce(Result<GrantState, NvModStatus>) + Send>,
    ) -> Option<u64> {
        let res = validate_mem_arg(uri).map(|()| {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(&state) = guard.grant_overrides.get(&(uri.to_owned(), mode as u8))
                && matches!(
                    state,
                    GrantState::Granted | GrantState::Denied | GrantState::Unsupported
                )
            {
                return state;
            }
            if mode == AccessMode::Read
                && guard
                    .grant_overrides
                    .get(&(uri.to_owned(), AccessMode::ReadWrite as u8))
                    == Some(&GrantState::Granted)
            {
                return GrantState::Granted;
            }
            for (stored_uri, stored_mode) in guard.grants.values() {
                if stored_uri == uri && mode_covers(*stored_mode, mode) {
                    return GrantState::Granted;
                }
            }
            guard
                .grant_overrides
                .insert((uri.to_owned(), mode as u8), GrantState::Granted);
            GrantState::Granted
        });
        on_done(res);
        None
    }

    fn release_grant(
        &self,
        token: &str,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        self.remove_entry(token, |s| &mut s.grants, on_done)
    }
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/pickers-and-sandboxing.mdx")]
    mod pickers_and_sandboxing {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}

