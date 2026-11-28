//! File Picker & Standard Paths capability (`SERVICE_FILESYSTEM = 0x0011`) backed by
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

use std::any::{Any, TypeId};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub use generated::{
    box_filesystem_host_ops, DirectFilesystemClient, FileFilter, FilePickerOptions,
    NveModFilesystemHostOps, SaveFileOptions, StandardPathKind, NVE_MOD_FILESYSTEM_SCHEMA_HASH,
    NVE_MOD_FILESYSTEM_SERVICE_ID,
};
pub use nve_abi::SERVICE_FILESYSTEM;
use nve_abi::{NveModStatus, OwnedHostOps};
use nve_host_services::{
    dispatch_wire_to_reply, pack_typed, resolve_typed, CompletionSink, HandlerReply,
    HostServiceByteTransport, HostServiceHandler, HostServiceProvider, ServiceError, ServiceSlot,
    ServiceSlotId, SLOT_FILESYSTEM,
};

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

/// Direct zero-serialization in-process backend trait for [`SERVICE_FILESYSTEM`].
pub trait FilesystemBackend: Send + Sync {
    fn standard_path(&self, kind: StandardPathKind) -> Result<String, ServiceError>;
    fn pick_files(&self, opts: &FilePickerOptions) -> Result<Vec<String>, ServiceError>;
    fn save_file(&self, opts: &SaveFileOptions) -> Result<Option<String>, ServiceError>;
}

impl ServiceSlot for dyn FilesystemBackend {
    const SLOT: ServiceSlotId = SLOT_FILESYSTEM;
}

struct WireAdapter<'a, B: FilesystemBackend + ?Sized>(&'a B);

impl<B: FilesystemBackend + ?Sized> generated::FilesystemBackend for WireAdapter<'_, B> {
    #[inline]
    fn standard_path(&self, kind: StandardPathKind) -> Result<String, NveModStatus> {
        self.0.standard_path(kind).map_err(NveModStatus::from)
    }

    #[inline]
    fn pick_files(&self, opts: FilePickerOptions) -> Result<Vec<String>, NveModStatus> {
        self.0.pick_files(&opts).map_err(NveModStatus::from)
    }

    #[inline]
    fn save_file(&self, opts: SaveFileOptions) -> Result<Option<String>, NveModStatus> {
        self.0.save_file(&opts).map_err(NveModStatus::from)
    }
}

struct OwnedBackendAdapter<B: FilesystemBackend + ?Sized>(Arc<B>);

impl<B: FilesystemBackend + ?Sized> generated::FilesystemBackend for OwnedBackendAdapter<B> {
    #[inline]
    fn standard_path(&self, kind: StandardPathKind) -> Result<String, NveModStatus> {
        self.0.standard_path(kind).map_err(NveModStatus::from)
    }

    #[inline]
    fn pick_files(&self, opts: FilePickerOptions) -> Result<Vec<String>, NveModStatus> {
        self.0.pick_files(&opts).map_err(NveModStatus::from)
    }

    #[inline]
    fn save_file(&self, opts: SaveFileOptions) -> Result<Option<String>, NveModStatus> {
        self.0.save_file(&opts).map_err(NveModStatus::from)
    }
}

/// Boxes any [`FilesystemBackend`] into a Direct-First C-ABI [`NveModFilesystemHostOps`] table.
pub fn box_filesystem_backend_host_ops<B: FilesystemBackend + 'static>(
    backend: Arc<B>,
) -> OwnedHostOps<NveModFilesystemHostOps> {
    box_filesystem_host_ops(Arc::new(OwnedBackendAdapter(backend)))
}

/// Dispatches a `SERVICE_FILESYSTEM` binary request via the generated zero-waste wire dispatcher.
#[inline]
pub fn dispatch_host_service<B: FilesystemBackend + ?Sized>(
    backend: &B,
    method_id: u32,
    request: &[u8],
) -> Result<HandlerReply, ServiceError> {
    dispatch_wire_to_reply(|on_reply| {
        generated::wire::dispatch_filesystem_wire(
            &WireAdapter(backend),
            method_id,
            request,
            on_reply,
        )
    })
}

/// Typed ergonomic client for standard platform directories and native file pickers.
#[derive(Debug, Clone, Copy)]
pub struct FilesystemClient<'a, P: HostServiceProvider + ?Sized> {
    provider: &'a P,
}

impl<'a, P: HostServiceProvider + ?Sized> FilesystemClient<'a, P> {
    pub const fn new(provider: &'a P) -> Self {
        Self { provider }
    }

    pub fn standard_path(&self, kind: StandardPathKind) -> Result<String, ServiceError> {
        use generated::FilesystemBackend as _;
        if let Some(b) = resolve_typed::<dyn FilesystemBackend>(
            self.provider,
            SERVICE_FILESYSTEM,
            METHOD_STANDARD_PATH,
        ) {
            return b.standard_path(kind);
        }
        let wire = generated::wire::WireFilesystemClient::new(HostServiceByteTransport::new(
            self.provider,
        ));
        let res = wire.standard_path(kind);
        wire.into_inner().finish(res)
    }

    pub fn pick_files(&self, opts: &FilePickerOptions) -> Result<Vec<String>, ServiceError> {
        use generated::FilesystemBackend as _;
        if let Some(b) = resolve_typed::<dyn FilesystemBackend>(
            self.provider,
            SERVICE_FILESYSTEM,
            METHOD_PICK_FILES,
        ) {
            return b.pick_files(opts);
        }
        let wire = generated::wire::WireFilesystemClient::new(HostServiceByteTransport::new(
            self.provider,
        ));
        let res = wire.pick_files(opts.clone());
        wire.into_inner().finish(res)
    }

    pub fn save_file(&self, opts: &SaveFileOptions) -> Result<Option<String>, ServiceError> {
        use generated::FilesystemBackend as _;
        if let Some(b) = resolve_typed::<dyn FilesystemBackend>(
            self.provider,
            SERVICE_FILESYSTEM,
            METHOD_SAVE_FILE,
        ) {
            return b.save_file(opts);
        }
        let wire = generated::wire::WireFilesystemClient::new(HostServiceByteTransport::new(
            self.provider,
        ));
        let res = wire.save_file(opts.clone());
        wire.into_inner().finish(res)
    }
}

struct MemoryFilesystemState {
    standard_paths: BTreeMap<u8, String>,
    pick_files_result: Result<Vec<String>, ServiceError>,
    save_file_result: Result<Option<String>, ServiceError>,
}

/// Deterministic in-memory [`HostServiceHandler`] for [`SERVICE_FILESYSTEM`].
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

impl HostServiceHandler for MemoryFilesystem {
    fn service_id(&self) -> u32 {
        SERVICE_FILESYSTEM
    }

    fn handle(
        &self,
        method_id: u32,
        _request_id: u64,
        request: &[u8],
        _done: &CompletionSink,
    ) -> Result<HandlerReply, ServiceError> {
        dispatch_host_service(self, method_id, request)
    }

    fn typed_backend(self: Arc<Self>) -> Option<(TypeId, Arc<dyn Any + Send + Sync>)> {
        Some(pack_typed::<dyn FilesystemBackend>(self))
    }
}
