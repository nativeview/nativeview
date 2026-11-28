//! File Picker & Standard Paths capability (`NVE_MOD_FILESYSTEM_SERVICE_ID`) backed by
//! `spec/filesystem.nve.rs`.
//!
//! Supports lock-free single-binary [`ServiceSlots`](nve_host_services::ServiceSlots) dispatch
//! (`SLOT_FILESYSTEM`), wire-free Direct-First C-ABI ops ([`NveModFilesystemHostOps`] /
//! [`DirectFilesystemClient`]), deterministic [`MemoryFilesystem`], and OS [`NativeFilesystem`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod generated {
    include!(concat!(env!("OUT_DIR"), "/filesystem_hybrid.generated.rs"));
}
pub mod native;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub use generated::{
    box_filesystem_host_ops, DirectFilesystemClient, FileFilter, FilePickerOptions,
    FilesystemAsyncBackend, NveModFilesystemHostOps, SaveFileOptions, StandardPathKind,
    NVE_MOD_FILESYSTEM_SCHEMA_HASH, NVE_MOD_FILESYSTEM_SERVICE_ID,
};
use nve_abi::{NveModStatus, OwnedHostOps};
use nve_host_services::{ServiceError, ServiceSlot, ServiceSlotId, SLOT_FILESYSTEM};

pub use native::{native_standard_path, NativeFilesystem};

pub const METHOD_STANDARD_PATH: u32 = generated::NVE_MOD_FILESYSTEM_METHOD_STANDARD_PATH;
pub const METHOD_PICK_FILES: u32 = generated::NVE_MOD_FILESYSTEM_METHOD_PICK_FILES;
pub const METHOD_SAVE_FILE: u32 = generated::NVE_MOD_FILESYSTEM_METHOD_SAVE_FILE;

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

impl<B: FilesystemBackend + ?Sized> generated::FilesystemBackend for OwnedBackendAdapter<B> {
    #[inline]
    fn standard_path(&self, kind: StandardPathKind) -> Result<String, NveModStatus> {
        self.0.standard_path(kind).map_err(NveModStatus::from)
    }
}

impl<B: FilesystemBackend + ?Sized> generated::FilesystemAsyncBackend for OwnedBackendAdapter<B> {
    #[inline]
    fn pick_files(
        &self,
        opts: FilePickerOptions,
        on_done: Box<dyn FnOnce(Result<Vec<String>, NveModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(self.0.pick_files(&opts).map_err(NveModStatus::from));
        None
    }

    #[inline]
    fn save_file(
        &self,
        opts: SaveFileOptions,
        on_done: Box<dyn FnOnce(Result<Option<String>, NveModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(self.0.save_file(&opts).map_err(NveModStatus::from));
        None
    }
}

/// Boxes any [`FilesystemBackend`] into a Direct-First C-ABI [`NveModFilesystemHostOps`] table
/// (`pick_files` and `save_file` complete inline via `on_done` with zero thread spawn).
pub fn box_filesystem_backend_host_ops<B: FilesystemBackend + 'static>(
    backend: Arc<B>,
) -> OwnedHostOps<NveModFilesystemHostOps> {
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

