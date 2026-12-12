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
#[cfg(feature = "devtools")]
pub mod devtools;
pub mod spec;
#[cfg(feature = "native")]
pub mod native;

use std::collections::BTreeMap;
use std::sync::Mutex;

pub use asset_source::{register_standard_path_assets, StandardPathAssetSource, DEFAULT_ASSET_PATH_KINDS};

pub use spec::{
    box_filesystem_host_ops, DirectFilesystemClient, FileFilter, FilePickerOptions,
    FilesystemAsyncBackend, FilesystemBackend, FilesystemContract, FilesystemProvider,
    FilesystemService, NvModFilesystemHostOps, SaveFileOptions, StandardPathKind,
    NV_MOD_FILESYSTEM_SCHEMA_HASH, NV_MOD_FILESYSTEM_SERVICE_ID,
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

pub const METHOD_STANDARD_PATH: u32 = spec::NV_MOD_FILESYSTEM_METHOD_STANDARD_PATH;
pub const METHOD_PICK_FILES: u32 = spec::NV_MOD_FILESYSTEM_METHOD_PICK_FILES;
pub const METHOD_SAVE_FILE: u32 = spec::NV_MOD_FILESYSTEM_METHOD_SAVE_FILE;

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
    standard_paths: BTreeMap<u8, String>,
    pick_files_result: Result<Vec<String>, NvModStatus>,
    save_file_result: Result<Option<String>, NvModStatus>,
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
                standard_paths,
                pick_files_result: Ok(vec!["/mem/documents/sample.txt".into()]),
                save_file_result: Ok(Some("/mem/documents/output.bin".into())),
            }),
        }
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
}

impl FilesystemBackend for MemoryFilesystem {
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

