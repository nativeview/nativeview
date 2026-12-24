//! Error and reload-outcome types for the `cdylib` hot-swap loader.

use std::path::PathBuf;

/// Error returned when staging, loading, or querying a dynamic application `cdylib`.
#[derive(Debug)]
pub enum LoaderError {
    /// The library could not be staged (missing / unreadable source, temp dir failure).
    Io(std::io::Error),
    /// The OS loader rejected the staged copy (`dlopen` / `LoadLibraryW`).
    Load(libloading::Error),
    /// The requested symbol does not match `nv_get_interface` or `nv_get_interface_[A-Za-z0-9_]+`.
    InvalidSymbol,
    /// The library loaded but exports no matching `nv_get_interface` entry point.
    MissingEntry(libloading::Error),
    /// The process image does not export the requested `nv_get_interface*` symbol.
    MissingSymbol,
    /// Module's `nv_get_interface` did not provide the required `NV_IFACE_SURFACE` vtable.
    MissingSurfaceInterface,
    /// Module's `NvSurfaceApi::create` returned a null app handle.
    NullHandle,
    /// Loading in place (no staging root) a file whose bytes changed since this process already
    /// loaded that inode or canonical path in place: the OS loader would hand back the mapped
    /// image, silently running the old code.
    AlreadyLoadedInPlace(PathBuf),
}

impl From<crate::app::c_abi::CAbiAppError> for LoaderError {
    fn from(err: crate::app::c_abi::CAbiAppError) -> Self {
        match err {
            crate::app::c_abi::CAbiAppError::MissingSurfaceInterface => {
                Self::MissingSurfaceInterface
            }
            crate::app::c_abi::CAbiAppError::NullHandle => Self::NullHandle,
        }
    }
}

impl std::fmt::Display for LoaderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // Windows does not name the symbol it did not find.
            Self::MissingEntry(e) => write!(f, "the library exports no `nv_get_interface`: {e:?}"),
            _ => write!(f, "{self:?}"),
        }
    }
}

impl std::error::Error for LoaderError {}

/// Summary returned after a successful transactional [`super::HotAppInstance::reload`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReloadOutcome {
    /// Module generation active prior to the hot-swap.
    pub previous_generation: u64,
    /// Newly activated module generation.
    pub generation: u64,
    /// Number of serialized application state bytes transferred across the reload.
    pub preserved_state_bytes: usize,
}
