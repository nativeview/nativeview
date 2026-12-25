//! Live in-process WASM + [`AssetSourceChain`] OTA hot-swap coordinator with state snapshot /
//! restore and automatic rollback on trap before `mark_healthy()`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nativeview_resources::{
    AssetError, AssetPayload, AssetSource, AssetSourceChain, decode_relative_asset_path,
    read_contained_file, strip_uri_scheme,
};

use crate::error::UpdaterError;
use crate::ota::slots::{OtaSlotManager, SlotId};
use crate::policy::MAX_OTA_ASSET_BYTES;
use crate::spec::ActiveSlotInfo;

/// Stable source name registered at the head of [`AssetSourceChain`] during OTA hot-swaps.
pub const OTA_ASSET_SOURCE_NAME: &str = "nv.updater.ota_slot";

/// Guest runner hooks invoked by [`OtaHotSwapCoordinator`] to snapshot state, swap the WASM
/// guest module, and restore state without coupling `nativeview-updater` directly to a specific
/// WASM runtime backend.
pub trait HotSwapGuestHooks {
    /// Captures serializable UI/app state from the currently running guest before swap.
    fn snapshot_state(&mut self) -> Result<Vec<u8>, UpdaterError>;

    /// Compiles and instantiates `wasm_bytes` as the active guest module.
    fn load_wasm(&mut self, wasm_bytes: &[u8]) -> Result<(), UpdaterError>;

    /// Restores previously snapshotted state into the newly loaded guest.
    fn restore_state(&mut self, snapshot: &[u8]) -> Result<(), UpdaterError>;
}

/// [`AssetSource`] serving static files out of an active OTA slot's `assets/` directory.
#[derive(Debug, Clone)]
pub struct OtaSlotAssetSource {
    root: PathBuf,
}

impl OtaSlotAssetSource {
    /// Creates an [`OtaSlotAssetSource`] rooted at `assets_dir`.
    #[must_use]
    pub fn new(assets_dir: impl Into<PathBuf>) -> Self {
        Self {
            root: assets_dir.into(),
        }
    }

    /// Returns the slot asset directory path.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }
}

impl AssetSource for OtaSlotAssetSource {
    fn name(&self) -> &'static str {
        OTA_ASSET_SOURCE_NAME
    }

    fn can_load(&self, uri: &str) -> bool {
        strip_uri_scheme(uri, "asset://").is_some()
    }

    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        let rel = strip_uri_scheme(uri, "asset://")?;
        let clean = match decode_relative_asset_path(rel) {
            Ok(p) => p,
            Err(e) => return Some(Err(e)),
        };
        match read_contained_file(&self.root, &clean, MAX_OTA_ASSET_BYTES as usize) {
            Ok(mut payload) => {
                if payload.media_type.is_none() {
                    payload.media_type = Some(mime_hint_for_path(Path::new(&clean)).into());
                }
                Some(Ok(payload))
            }
            Err(AssetError::NotFound) => None,
            Err(e) => Some(Err(e)),
        }
    }
}

fn mime_hint_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("json") => "application/json",
        Some("txt") => "text/plain",
        Some("ttf") => "font/ttf",
        Some("otf") => "font/otf",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// Outcome of an [`OtaHotSwapCoordinator::perform_hot_swap`] operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotSwapResult {
    /// Slot now running after the hot-swap completed.
    pub slot: SlotId,
    /// Snapshot of active slot info (`healthy == false` until caller invokes `mark_healthy`).
    pub slot_info: ActiveSlotInfo,
    /// Byte size of the preserved guest state snapshot.
    pub restored_state_bytes: usize,
}

/// Coordinates live WASM + [`AssetSourceChain`] swapping over an [`OtaSlotManager`].
pub struct OtaHotSwapCoordinator<'a> {
    slots: &'a mut OtaSlotManager,
    asset_chain: &'a AssetSourceChain,
    embedded_wasm_fallback: Option<&'a [u8]>,
}

impl<'a> OtaHotSwapCoordinator<'a> {
    /// Creates a coordinator bound to `slots` and `asset_chain`.
    #[must_use]
    pub fn new(slots: &'a mut OtaSlotManager, asset_chain: &'a AssetSourceChain) -> Self {
        Self {
            slots,
            asset_chain,
            embedded_wasm_fallback: None,
        }
    }

    /// Supplies embedded WASM bytes used to recover the guest if hot-swap traps when no previous
    /// healthy OTA slot exists.
    #[must_use]
    pub fn with_embedded_wasm_fallback(mut self, wasm: &'a [u8]) -> Self {
        self.embedded_wasm_fallback = Some(wasm);
        self
    }

    /// Executes an atomic live hot-swap into the currently pending OTA slot.
    ///
    /// If `load_wasm` or `restore_state` returns an error (e.g. WASM trap during initialization or
    /// state migration), this automatically restores the previous asset source and WASM module,
    /// rolls back + blacklists the pending slot, and returns the failure.
    pub fn perform_hot_swap(
        &mut self,
        hooks: &mut dyn HotSwapGuestHooks,
    ) -> Result<HotSwapResult, UpdaterError> {
        let pending = self.slots.state().pending_slot.ok_or_else(|| {
            UpdaterError::StateError("no pending OTA slot available for hot-swap".into())
        })?;
        let previous_slot = self.slots.state().active_slot;
        let previous_wasm = match previous_slot {
            Some(prev) => fs::read(self.slots.slot_wasm_path(prev)).ok(),
            None => self.embedded_wasm_fallback.map(|b| b.to_vec()),
        };
        let previous_assets_dir = previous_slot.map(|prev| self.slots.slot_assets_dir(prev));

        self.slots.verify_slot_integrity(pending)?;
        let next_wasm = fs::read(self.slots.slot_wasm_path(pending))?;
        let next_assets_dir = self.slots.slot_assets_dir(pending);

        let snapshot = hooks.snapshot_state()?;
        let snapshot_len = snapshot.len();

        // Install the new OTA slot assets at the head of AssetSourceChain before booting new WASM.
        if next_assets_dir.is_dir() {
            self.asset_chain
                .register(Arc::new(OtaSlotAssetSource::new(&next_assets_dir)));
        }

        let swap_outcome = hooks
            .load_wasm(&next_wasm)
            .and_then(|()| hooks.restore_state(&snapshot));

        if let Err(err) = swap_outcome {
            // Automatic rollback on trap/error prior to mark_healthy().
            match previous_assets_dir {
                Some(ref dir) if dir.is_dir() => {
                    self.asset_chain
                        .register(Arc::new(OtaSlotAssetSource::new(dir)));
                }
                _ => {
                    self.asset_chain.unregister(OTA_ASSET_SOURCE_NAME);
                }
            }
            if let Some(prev_bytes) = previous_wasm {
                let _ = hooks.load_wasm(&prev_bytes);
                let _ = hooks.restore_state(&snapshot);
            }
            let _ = self.slots.rollback(Some("hot-swap failed prior to mark_healthy"));
            return Err(err);
        }

        Ok(HotSwapResult {
            slot: pending,
            slot_info: self.slots.active_slot_info(),
            restored_state_bytes: snapshot_len,
        })
    }
}
