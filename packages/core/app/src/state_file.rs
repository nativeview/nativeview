//! Crash-atomic disk persistence of verbatim [`nativeview_reactive::StateSlab::dump_persisted`]
//! bytes wrapped in [`nativeview_engine::StateFile`] (`NV_STATE` envelope + XXH64 checksum).

#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

pub use nativeview_engine::{
    PersistenceError, StateFile, StateRecoveryStats, StateSaveOutcome, DEFAULT_STATE_FILE_NAME,
};
use nativeview_view::ReactiveSurface;

use crate::ReactiveRuntimeApp;

/// Crash-atomic persisted state store over [`StateFile`] for [`ReactiveSurface`] /
/// [`ReactiveRuntimeApp`] (`StateSlab::dump_persisted()` verbatim bytes + XXH64 checksum).
pub struct ReactiveStateFile {
    file: StateFile,
}

impl ReactiveStateFile {
    /// Opens or creates a state file at `path` for `schema_version` with `fsync` enabled.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(path: impl AsRef<Path>, schema_version: u32) -> Result<Self, PersistenceError> {
        Ok(Self {
            file: StateFile::open(path, schema_version)?,
        })
    }

    /// Opens or creates a state file at `path` with explicit `sync_on_save` control.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_with_sync(
        path: impl AsRef<Path>,
        schema_version: u32,
        sync_on_save: bool,
    ) -> Result<Self, PersistenceError> {
        Ok(Self {
            file: StateFile::open_with_sync(path, schema_version, sync_on_save)?,
        })
    }

    /// Creates an in-memory [`ReactiveStateFile`] (usable on all targets including `wasm32`).
    #[must_use]
    pub fn in_memory(schema_version: u32) -> Self {
        Self {
            file: StateFile::new_in_memory(schema_version),
        }
    }

    /// Borrows the underlying [`StateFile`].
    #[inline]
    pub fn inner(&self) -> &StateFile {
        &self.file
    }

    /// Mutably borrows the underlying [`StateFile`].
    #[inline]
    pub fn inner_mut(&mut self) -> &mut StateFile {
        &mut self.file
    }

    #[inline]
    pub fn recovery_stats(&self) -> StateRecoveryStats {
        self.file.recovery_stats()
    }

    #[inline]
    pub fn generation(&self) -> u64 {
        self.file.generation()
    }

    /// Atomically saves all non-volatile (`dump_persisted`) slots of `surface`.
    pub fn save_surface(
        &mut self,
        surface: &ReactiveSurface,
    ) -> Result<StateSaveOutcome, PersistenceError> {
        surface.with_state_slab_mut(|slab| slab.save_to_state_file(&mut self.file))
    }

    /// Loads persisted slots into `surface`'s `StateSlab` for zero-copy Frame-0 adoption.
    ///
    /// Returns `Ok(true)` if state was staged, `Ok(false)` if no state file existed yet, or
    /// `Err(PersistenceError::Corrupt(_))` (quarantining the corrupt file) if the inner slab
    /// header or XXH64 checksum is invalid.
    pub fn load_into_surface(
        &mut self,
        surface: &ReactiveSurface,
    ) -> Result<bool, PersistenceError> {
        match surface.with_state_slab_mut(|slab| slab.load_from_state_file(&self.file)) {
            Ok(loaded) => Ok(loaded),
            Err(PersistenceError::Corrupt(msg)) => {
                let _ = self.file.quarantine_corrupt();
                Err(PersistenceError::Corrupt(msg))
            }
            Err(err) => Err(err),
        }
    }

    /// Atomically saves all non-volatile (`dump_persisted`) slots of `app`.
    pub fn save_app(
        &mut self,
        app: &ReactiveRuntimeApp,
    ) -> Result<StateSaveOutcome, PersistenceError> {
        self.save_surface(app.surface())
    }

    /// Loads persisted slots into `app`'s surface for zero-copy Frame-0 adoption.
    pub fn load_into_app(
        &mut self,
        app: &mut ReactiveRuntimeApp,
    ) -> Result<bool, PersistenceError> {
        self.load_into_surface(app.surface())
    }

    /// Deletes the backing file and clears cached bytes.
    pub fn reset(&mut self) -> Result<(), PersistenceError> {
        self.file.reset()
    }
}

/// One-shot convenience helper saving `surface`'s persisted (`dump_persisted`) slab atomically.
#[cfg(not(target_arch = "wasm32"))]
pub fn save_persisted_state(
    path: impl AsRef<Path>,
    schema_version: u32,
    surface: &ReactiveSurface,
) -> Result<StateSaveOutcome, PersistenceError> {
    let mut store = ReactiveStateFile::open(path, schema_version)?;
    store.save_surface(surface)
}

/// One-shot convenience helper loading persisted slab bytes from `path` into `surface`.
///
/// Rejects corrupt files (both corrupt `NV_STATE` envelopes and corrupt inner `NVSS` slabs).
#[cfg(not(target_arch = "wasm32"))]
pub fn load_persisted_state(
    path: impl AsRef<Path>,
    schema_version: u32,
    surface: &ReactiveSurface,
) -> Result<bool, PersistenceError> {
    let mut store = ReactiveStateFile::open(path, schema_version)?;
    if store.recovery_stats().recovered_from_corrupt {
        return Err(PersistenceError::Corrupt(
            "state file envelope corrupt and quarantined",
        ));
    }
    store.load_into_surface(surface)
}
