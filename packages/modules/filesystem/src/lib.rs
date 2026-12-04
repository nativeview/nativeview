//! File Picker & Standard Paths capability (`NV_MOD_FILESYSTEM_SERVICE_ID`) backed by
//! `src/spec.rs`.
//!
//! Supports lock-free single-binary [`ServiceSlots`](nativeview_host_services::ServiceSlots) dispatch
//! (`SLOT_FILESYSTEM`), wire-free Direct-First C-ABI ops ([`NvModFilesystemHostOps`] /
//! [`DirectFilesystemClient`]), deterministic [`MemoryFilesystem`], and opt-in OS `NativeFilesystem`
//! (behind feature `native`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod asset_source;
pub mod spec;
#[cfg(feature = "native")]
pub mod native;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub use asset_source::{register_standard_path_assets, StandardPathAssetSource, DEFAULT_ASSET_PATH_KINDS};

pub use spec::{
    box_filesystem_host_ops, DirectFilesystemClient, FileFilter, FilePickerOptions,
    FilesystemAsyncBackend, NvModFilesystemHostOps, SaveFileOptions, StandardPathKind,
    NV_MOD_FILESYSTEM_SCHEMA_HASH, NV_MOD_FILESYSTEM_SERVICE_ID,
};
use nativeview_abi::{NvModStatus, OwnedHostOps};
use nativeview_host_services::{ServiceError, ServiceSlot, ServiceSlotId, SLOT_FILESYSTEM};

#[cfg(feature = "native")]
pub use native::{native_standard_path, NativeFilesystem};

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

/// Direct zero-serialization in-process backend trait for standard paths and file pickers.
pub trait FilesystemBackend: Send + Sync {
    fn standard_path(&self, kind: StandardPathKind) -> Result<String, ServiceError>;
    fn pick_files(&self, opts: &FilePickerOptions) -> Result<Vec<String>, ServiceError>;
    fn save_file(&self, opts: &SaveFileOptions) -> Result<Option<String>, ServiceError>;
}

impl ServiceSlot for dyn FilesystemBackend {
    const SLOT: ServiceSlotId = SLOT_FILESYSTEM;
}

struct OwnedBackendAdapter<B: FilesystemBackend + ?Sized>(Arc<B>);

impl<B: FilesystemBackend + ?Sized> spec::FilesystemBackend for OwnedBackendAdapter<B> {
    #[inline]
    fn standard_path(&self, kind: StandardPathKind) -> Result<String, NvModStatus> {
        self.0.standard_path(kind).map_err(NvModStatus::from)
    }
}

impl<B: FilesystemBackend + ?Sized> spec::FilesystemAsyncBackend for OwnedBackendAdapter<B> {
    #[inline]
    fn pick_files(
        &self,
        opts: FilePickerOptions,
        on_done: Box<dyn FnOnce(Result<Vec<String>, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(self.0.pick_files(&opts).map_err(NvModStatus::from));
        None
    }

    #[inline]
    fn save_file(
        &self,
        opts: SaveFileOptions,
        on_done: Box<dyn FnOnce(Result<Option<String>, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(self.0.save_file(&opts).map_err(NvModStatus::from));
        None
    }
}

/// Boxes any [`FilesystemBackend`] into a Direct-First C-ABI [`NvModFilesystemHostOps`] table
/// (`pick_files` and `save_file` complete inline via `on_done` with zero thread spawn).
pub fn box_filesystem_backend_host_ops<B: FilesystemBackend + ?Sized + 'static>(
    backend: Arc<B>,
) -> OwnedHostOps<NvModFilesystemHostOps> {
    box_filesystem_host_ops(Arc::new(OwnedBackendAdapter(backend)))
}

struct MemoryFilesystemState {
    standard_paths: BTreeMap<u8, String>,
    pick_files_result: Result<Vec<String>, ServiceError>,
    save_file_result: Result<Option<String>, ServiceError>,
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

    pub fn set_pick_files_result(&self, res: Result<Vec<String>, ServiceError>) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pick_files_result = res;
    }

    pub fn set_save_file_result(&self, res: Result<Option<String>, ServiceError>) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .save_file_result = res;
    }
}

impl FilesystemBackend for MemoryFilesystem {
    fn standard_path(&self, kind: StandardPathKind) -> Result<String, ServiceError> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .standard_paths
            .get(&(kind as u8))
            .cloned()
            .ok_or(ServiceError::NotFound)
    }

    fn pick_files(&self, _opts: &FilePickerOptions) -> Result<Vec<String>, ServiceError> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pick_files_result
            .clone()
    }

    fn save_file(&self, _opts: &SaveFileOptions) -> Result<Option<String>, ServiceError> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .save_file_result
            .clone()
    }
}

