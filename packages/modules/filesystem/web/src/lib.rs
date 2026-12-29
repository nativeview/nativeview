//! Browser leaf of `nativeview-filesystem`: generated `export_filesystem_web_host!` binding
//! (ADR-018) over `js/host.js` (+ `js/opfs.js`, `js/grants.js`, `js/pickers.js`), which bridges OPFS
//! (`navigator.storage.getDirectory()`), File System Access API pickers with DOM `<input>` and
//! `<a download>` fallbacks, URI-based file I/O, and IndexedDB handle persistence.
//!
//! [`WebFilesystem`] is `WebFilesystemHost` on `wasm32` and aliases
//! [`nativeview_filesystem::MemoryFilesystem`] elsewhere so cross-platform hosts name one type and
//! box it with [`web_filesystem_host_ops`].

#![warn(missing_docs)]

#[cfg(target_arch = "wasm32")]
mod dropped;
#[cfg(target_arch = "wasm32")]
pub use dropped::WebDroppedFile;
/// Cross-platform dropped-file reader alias on non-wasm targets (backed by
/// [`nativeview_filesystem::DroppedFile`]).
#[cfg(not(target_arch = "wasm32"))]
pub type WebDroppedFile = nativeview_filesystem::DroppedFile;

pub use nativeview_filesystem::{
    AsyncDroppedRead, DEFAULT_DROPPED_CHUNK_SIZE, DroppedFileCancelToken, DroppedFileStream,
};

use std::sync::Arc;

use nativeview_abi::OwnedHostOps;
use nativeview_filesystem::{FilesystemService, NvModFilesystemHostOps};

nativeview_filesystem::export_filesystem_web_host!(
    nativeview_filesystem::spec,
    "/js/host.js",
    files = ["/js/opfs.js", "/js/grants.js", "/js/pickers.js"]
);

/// Browser filesystem backend for `wasm32`, backed by `js/host.js`.
#[cfg(target_arch = "wasm32")]
pub type WebFilesystem = WebFilesystemHost;

/// Browser filesystem backend for non-wasm targets (deterministic in-memory backend).
#[cfg(not(target_arch = "wasm32"))]
pub type WebFilesystem = nativeview_filesystem::MemoryFilesystem;

/// Creates the page's browser filesystem backend.
pub fn web_filesystem() -> Arc<WebFilesystem> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = WebFilesystemHost::ensure();
        Arc::new(WebFilesystemHost)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        Arc::new(WebFilesystem::default())
    }
}

/// Wraps [`web_filesystem`] in a [`FilesystemService`] for `ServiceSlots`.
pub fn web_filesystem_service() -> FilesystemService {
    FilesystemService::new(web_filesystem())
}

/// Boxes [`WebFilesystem`] into a Direct-FFI `NvModFilesystemHostOps` table.
pub fn web_filesystem_host_ops(
    filesystem: Arc<WebFilesystem>,
) -> OwnedHostOps<NvModFilesystemHostOps> {
    nativeview_filesystem::box_filesystem_host_ops(filesystem)
}
