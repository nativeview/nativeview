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
    unreported_outer_corrupt: bool,
}

impl ReactiveStateFile {
    /// Opens or creates a state file at `path` for `schema_version` with `fsync` enabled.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(path: impl AsRef<Path>, schema_version: u32) -> Result<Self, PersistenceError> {
        let file = StateFile::open(path, schema_version)?;
        let unreported_outer_corrupt = file.recovery_stats().recovered_from_corrupt;
        Ok(Self {
            file,
            unreported_outer_corrupt,
        })
    }

    /// Opens or creates a state file at `path` with explicit `sync_on_save` control.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_with_sync(
        path: impl AsRef<Path>,
        schema_version: u32,
        sync_on_save: bool,
    ) -> Result<Self, PersistenceError> {
        let file = StateFile::open_with_sync(path, schema_version, sync_on_save)?;
        let unreported_outer_corrupt = file.recovery_stats().recovered_from_corrupt;
        Ok(Self {
            file,
            unreported_outer_corrupt,
        })
    }

    /// Creates an in-memory [`ReactiveStateFile`] (usable on all targets including `wasm32`).
    #[must_use]
    pub fn in_memory(schema_version: u32) -> Self {
        Self {
            file: StateFile::new_in_memory(schema_version),
            unreported_outer_corrupt: false,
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

    /// Returns recovery statistics from the most recent state-file load.
    #[inline]
    pub fn recovery_stats(&self) -> StateRecoveryStats {
        self.file.recovery_stats()
    }

    /// Returns the monotonic generation counter of the underlying [`StateFile`].
    #[inline]
    pub fn generation(&self) -> u64 {
        self.file.generation()
    }

    /// Atomically saves all non-volatile (`dump_persisted`) slots of `surface`.
    pub fn save_surface(
        &mut self,
        surface: &ReactiveSurface,
    ) -> Result<StateSaveOutcome, PersistenceError> {
        let outcome = surface.with_state_slab_mut(|slab| slab.save_to_state_file(&mut self.file))?;
        self.unreported_outer_corrupt = false;
        Ok(outcome)
    }

    /// Loads persisted slots into `surface`'s `StateSlab` (staging for Frame-0 pre-mount or
    /// hydrating live slots post-mount).
    ///
    /// Returns `Ok(true)` if state was loaded, `Ok(false)` if no state file existed yet, or
    /// `Err(PersistenceError::Corrupt(_))` if either the outer `NV_STATE` envelope was corrupt on
    /// open or the inner `NVSS` slab header / XXH64 checksum is invalid (quarantining it).
    pub fn load_into_surface(
        &mut self,
        surface: &ReactiveSurface,
    ) -> Result<bool, PersistenceError> {
        if self.unreported_outer_corrupt {
            self.unreported_outer_corrupt = false;
            return Err(PersistenceError::Corrupt(
                "state file envelope corrupt and quarantined",
            ));
        }
        let Some(raw) = self.file.load()? else {
            return Ok(false);
        };
        let res = if surface.is_mounted() {
            surface
                .runtime()
                .hydrate_live_state_snapshot(&raw)
                .map(|_| ())
        } else {
            surface.load_state_snapshot(&raw)
        };
        match res {
            Ok(()) => Ok(true),
            Err(err) => {
                let _ = self.file.quarantine_corrupt();
                Err(PersistenceError::Corrupt(err.as_str()))
            }
        }
    }

    /// Atomically saves all non-volatile (`dump_persisted`) slots of `app`.
    pub fn save_app(
        &mut self,
        app: &ReactiveRuntimeApp,
    ) -> Result<StateSaveOutcome, PersistenceError> {
        self.save_surface(app.surface())
    }

    /// Loads persisted slots into `app` (staging for Frame-0 pre-mount or hydrating live slots
    /// post-mount), reporting unreported outer `NV_STATE` corruption and quarantining corrupt
    /// inner `NVSS` slabs while recording `app.last_state_error()`.
    pub fn load_into_app(
        &mut self,
        app: &mut ReactiveRuntimeApp,
    ) -> Result<bool, PersistenceError> {
        if self.unreported_outer_corrupt {
            self.unreported_outer_corrupt = false;
            return Err(PersistenceError::Corrupt(
                "state file envelope corrupt and quarantined",
            ));
        }
        app.load_from_state_file(&mut self.file)
    }

    /// Deletes the backing file and clears cached bytes.
    pub fn reset(&mut self) -> Result<(), PersistenceError> {
        self.unreported_outer_corrupt = false;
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
    store.load_into_surface(surface)
}
