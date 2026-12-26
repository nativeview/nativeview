//! Transactional live in-process WASM + [`AssetSourceChain`] OTA hot-swap coordinator.
//!
//! Prepares, restores state into, and validates the replacement guest BEFORE publishing it or
//! mutating [`AssetSourceChain`], retains the original guest & asset chain alive until commit,
//! and surfaces any rollback/restore error explicitly instead of swallowing failures.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nativeview_resources::{
    AssetError, AssetPayload, AssetSource, AssetSourceChain, decode_relative_asset_path,
    read_contained_file, strip_uri_scheme,
};

use crate::error::UpdaterError;
use crate::ota::slots::{BootToken, OtaSlotManager, SlotId};
use crate::policy::MAX_OTA_ASSET_BYTES;
use crate::spec::ActiveSlotInfo;

/// Stable source name registered at the head of [`AssetSourceChain`] during OTA hot-swaps.
pub const OTA_ASSET_SOURCE_NAME: &str = "nv.updater.ota_slot";

/// Guest runner hooks invoked by [`OtaHotSwapCoordinator`] to snapshot state, prepare/commit a
/// replacement WASM guest module, and restore state without coupling `nativeview-updater` directly
/// to a specific WASM runtime backend.
pub trait HotSwapGuestHooks {
    /// Captures serializable UI/app state from the currently running guest before swap.
    fn snapshot_state(&mut self) -> Result<Vec<u8>, UpdaterError>;

    /// Compiles and instantiates `wasm_bytes` as the active guest module.
    fn load_wasm(&mut self, wasm_bytes: &[u8]) -> Result<(), UpdaterError>;

    /// Restores previously snapshotted state into the newly loaded guest.
    fn restore_state(&mut self, snapshot: &[u8]) -> Result<(), UpdaterError>;

    /// Returns `true` when this guest runner implements two-phase transactional
    /// [`Self::prepare_replacement`] / [`Self::commit_replacement`] / [`Self::abort_replacement`]
    /// so the original live guest stays untouched until commit.
    fn supports_transactional_prepare(&self) -> bool {
        false
    }

    /// Prepares, restores `snapshot`, and validates the replacement guest WITHOUT publishing it
    /// or replacing the currently live guest.
    fn prepare_replacement(
        &mut self,
        _wasm_bytes: &[u8],
        _snapshot: &[u8],
    ) -> Result<(), UpdaterError> {
        Err(UpdaterError::Unsupported(
            "guest does not implement transactional prepare_replacement".into(),
        ))
    }

    /// Atomically publishes the previously prepared replacement guest as the live guest.
    fn commit_replacement(&mut self) -> Result<(), UpdaterError> {
        Err(UpdaterError::Unsupported(
            "guest does not implement transactional commit_replacement".into(),
        ))
    }

    /// Discards any prepared replacement guest while leaving the original live guest intact.
    fn abort_replacement(&mut self) -> Result<(), UpdaterError> {
        Ok(())
    }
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
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return "application/octet-stream";
    };
    if ext.eq_ignore_ascii_case("png") {
        "image/png"
    } else if ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") {
        "image/jpeg"
    } else if ext.eq_ignore_ascii_case("webp") {
        "image/webp"
    } else if ext.eq_ignore_ascii_case("svg") {
        "image/svg+xml"
    } else if ext.eq_ignore_ascii_case("json") {
        "application/json"
    } else if ext.eq_ignore_ascii_case("txt") {
        "text/plain"
    } else if ext.eq_ignore_ascii_case("ttf") {
        "font/ttf"
    } else if ext.eq_ignore_ascii_case("otf") {
        "font/otf"
    } else if ext.eq_ignore_ascii_case("woff2") {
        "font/woff2"
    } else {
        "application/octet-stream"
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
    /// Generation-bound [`BootToken`] for confirming health via `mark_healthy_with_token`.
    pub boot_token: BootToken,
}

/// Coordinates transactional live WASM + [`AssetSourceChain`] swapping over an [`OtaSlotManager`].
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

    /// Supplies embedded WASM bytes used to recover the guest if a non-transactional hot-swap
    /// traps when no previous healthy OTA slot exists.
    #[must_use]
    pub fn with_embedded_wasm_fallback(mut self, wasm: &'a [u8]) -> Self {
        self.embedded_wasm_fallback = Some(wasm);
        self
    }

    /// Executes a transactional live hot-swap into the currently pending OTA slot.
    ///
    /// - When `hooks.supports_transactional_prepare()` is `true`, prepares, restores state, and
    ///   validates the replacement guest BEFORE publishing it or touching `asset_chain`.
    /// - For legacy non-transactional guests, keeps `asset_chain` untouched until BOTH `load_wasm`
    ///   and `restore_state` succeed, and surfaces any guest restore or slot rollback errors
    ///   explicitly instead of swallowing them.
    pub fn perform_hot_swap(
        &mut self,
        hooks: &mut dyn HotSwapGuestHooks,
    ) -> Result<HotSwapResult, UpdaterError> {
        let pending = self.slots.state().pending_slot.ok_or_else(|| {
            UpdaterError::StateError("no pending OTA slot available for hot-swap".into())
        })?;
        let previous_slot = self.slots.state().active_slot;
        let previous_assets_dir = previous_slot.map(|prev| self.slots.slot_assets_dir(prev));

        // Read previous WASM fallibly up front so a non-transactional rollback can never fail
        // silently because the previous slot bytes were missing.
        let previous_wasm = match previous_slot {
            Some(prev) => Some(fs::read(self.slots.slot_wasm_path(prev))?),
            None => self.embedded_wasm_fallback.map(|b| b.to_vec()),
        };

        self.slots.verify_slot_integrity(pending)?;
        let next_wasm = fs::read(self.slots.slot_wasm_path(pending))?;
        let next_assets_dir = self.slots.slot_assets_dir(pending);

        let snapshot = hooks.snapshot_state()?;
        let snapshot_len = snapshot.len();

        if hooks.supports_transactional_prepare() {
            // Phase 1: Prepare & validate replacement while original guest & AssetSourceChain stay alive.
            if let Err(prepare_err) = hooks.prepare_replacement(&next_wasm, &snapshot) {
                let mut secondary_errs = Vec::new();
                if let Err(abort_err) = hooks.abort_replacement() {
                    secondary_errs.push(format!("abort_replacement failed: {abort_err}"));
                }
                if let Err(rb_err) = self
                    .slots
                    .rollback(Some("hot-swap prepare failed prior to commit"))
                {
                    secondary_errs.push(format!("slot rollback failed: {rb_err}"));
                }
                return Err(combine_swap_errors(prepare_err, &secondary_errs));
            }

            // Phase 2: Commit replacement guest, then publish new AssetSourceChain (or revert on commit error).
            if let Err(commit_err) = hooks.commit_replacement() {
                let mut secondary_errs = Vec::new();
                if let Err(abort_err) = hooks.abort_replacement() {
                    secondary_errs.push(format!("abort_replacement failed: {abort_err}"));
                }
                if let Err(rb_err) = self
                    .slots
                    .rollback(Some("hot-swap commit failed prior to mark_healthy"))
                {
                    secondary_errs.push(format!("slot rollback failed: {rb_err}"));
                }
                return Err(combine_swap_errors(commit_err, &secondary_errs));
            }

            if next_assets_dir.is_dir() {
                self.asset_chain
                    .register(Arc::new(OtaSlotAssetSource::new(&next_assets_dir)));
            }
        } else {
            // Legacy hooks path: keep AssetSourceChain untouched until BOTH load_wasm and
            // restore_state succeed; surface any restore or rollback failure explicitly!
            let swap_outcome = hooks
                .load_wasm(&next_wasm)
                .and_then(|()| hooks.restore_state(&snapshot));

            if let Err(swap_err) = swap_outcome {
                let mut secondary_errs = Vec::new();
                if let Some(prev_bytes) = previous_wasm {
                    if let Err(load_err) = hooks.load_wasm(&prev_bytes) {
                        secondary_errs.push(format!("restore previous wasm failed: {load_err}"));
                    } else if let Err(restore_err) = hooks.restore_state(&snapshot) {
                        secondary_errs
                            .push(format!("restore previous state failed: {restore_err}"));
                    }
                } else {
                    secondary_errs.push(
                        "no previous slot or embedded_wasm_fallback available to restore guest"
                            .to_owned(),
                    );
                }
                if let Err(rb_err) = self
                    .slots
                    .rollback(Some("hot-swap failed prior to mark_healthy"))
                {
                    secondary_errs.push(format!("slot rollback failed: {rb_err}"));
                }
                // AssetSourceChain was never mutated, but ensure previous slot assets stay intact.
                restore_asset_chain(self.asset_chain, previous_assets_dir.as_deref());
                return Err(combine_swap_errors(swap_err, &secondary_errs));
            }

            // Replacement guest is validated & live: now publish the new slot assets.
            if next_assets_dir.is_dir() {
                self.asset_chain
                    .register(Arc::new(OtaSlotAssetSource::new(&next_assets_dir)));
            }
        }

        let boot_token = self.slots.record_hot_swap_boot(pending)?;
        Ok(HotSwapResult {
            slot: pending,
            slot_info: self.slots.active_slot_info(),
            restored_state_bytes: snapshot_len,
            boot_token,
        })
    }
}

fn restore_asset_chain(chain: &AssetSourceChain, previous_assets_dir: Option<&Path>) {
    match previous_assets_dir {
        Some(dir) if dir.is_dir() => {
            chain.register(Arc::new(OtaSlotAssetSource::new(dir)));
        }
        _ => {
            chain.unregister(OTA_ASSET_SOURCE_NAME);
        }
    }
}

fn combine_swap_errors(primary: UpdaterError, secondary: &[String]) -> UpdaterError {
    if secondary.is_empty() {
        return primary;
    }
    UpdaterError::StateError(format!(
        "hot-swap failed ({primary}); recovery errors: {}",
        secondary.join("; ")
    ))
}
