//! Real WASM guest OTA boot session, [`OtaAppInterfaceBridge`] (`nv_ota_guest_open_interface`),
//! re-exported authenticated [`VerifiedSlotAssetSource`], and transactional
//! [`WasmGuestHotSwapHooks`] backed by [`WasmGuestApp`].

use std::fs;
use std::sync::Arc;

use nativeview_abi::FrameId;
use nativeview_engine::{AppFrame, RuntimeApp};
use nativeview_resources::{AssetError, AssetPayload, AssetSourceChain};
use nativeview_updater::crypto::verify_sha256_bytes;
use nativeview_updater::error::UpdaterError;
use nativeview_updater::ota::hot_swap::{
    HotSwapGuestHooks, HotSwapResult, OTA_ASSET_SOURCE_NAME, OtaHotSwapCoordinator,
};
use nativeview_updater::ota::slots::{BootToken, OtaSlotManager, ResolvedBootSlot};
use nativeview_updater::spec::ActiveSlotInfo;

pub use crate::ota_bridge::{
    NvOtaGetInterfaceFn, OtaAppInterfaceBridge, nv_ota_guest_open_interface,
};
pub use nativeview_updater::ota::VerifiedSlotAssetSource;

use crate::runner::{WasmGuestApp, WasmGuestConfig};

/// Transactional [`HotSwapGuestHooks`] backed by a live [`WasmGuestApp`].
///
/// Compiles, instantiates, restores state into, and probes a replacement [`WasmGuestApp`] inside
/// `prepare_replacement` BEFORE publishing it in `commit_replacement`, leaving the currently live
/// guest completely untouched if preparation or validation traps.
pub struct WasmGuestHotSwapHooks {
    live: Option<WasmGuestApp>,
    staged: Option<WasmGuestApp>,
    config: WasmGuestConfig,
}

fn stage_guest_replacement(
    staged: &mut Option<WasmGuestApp>,
    wasm_bytes: &[u8],
    snapshot: &[u8],
    config: &WasmGuestConfig,
) -> Result<(), UpdaterError> {
    *staged = None;
    *staged = Some(guest_prepare_replacement(wasm_bytes, snapshot, config)?);
    Ok(())
}

impl WasmGuestHotSwapHooks {
    /// Wraps an already-running `live` [`WasmGuestApp`] and the `config` template used to
    /// instantiate replacement OTA guests.
    #[must_use]
    pub fn new(live: WasmGuestApp, config: WasmGuestConfig) -> Self {
        Self {
            live: Some(live),
            staged: None,
            config,
        }
    }

    /// Borrows the currently live [`WasmGuestApp`].
    #[must_use] pub fn live(&self) -> Option<&WasmGuestApp> { self.live.as_ref() }
    /// Mutably borrows the currently live [`WasmGuestApp`].
    #[must_use] pub fn live_mut(&mut self) -> Option<&mut WasmGuestApp> { self.live.as_mut() }
    /// Consumes the hooks and returns the active live [`WasmGuestApp`].
    pub fn into_live(self) -> Result<WasmGuestApp, UpdaterError> {
        self.live.ok_or_else(|| UpdaterError::StateError("no live WasmGuestApp available".into()))
    }
}

impl HotSwapGuestHooks for WasmGuestHotSwapHooks {
    fn snapshot_state(&mut self) -> Result<Vec<u8>, UpdaterError> {
        let live = self
            .live
            .as_mut()
            .ok_or_else(|| UpdaterError::StateError("no live WasmGuestApp to snapshot".into()))?;
        guest_snapshot_state(live)
    }

    fn load_wasm(&mut self, wasm_bytes: &[u8]) -> Result<(), UpdaterError> {
        self.live = Some(guest_load_wasm(wasm_bytes, &self.config)?);
        Ok(())
    }

    fn restore_state(&mut self, snapshot: &[u8]) -> Result<(), UpdaterError> {
        let live = self
            .live
            .as_mut()
            .ok_or_else(|| UpdaterError::StateError("no live WasmGuestApp to restore".into()))?;
        guest_restore_state(live, snapshot)
    }

    fn supports_transactional_prepare(&self) -> bool {
        true
    }

    fn prepare_replacement(
        &mut self,
        wasm_bytes: &[u8],
        snapshot: &[u8],
    ) -> Result<(), UpdaterError> {
        stage_guest_replacement(&mut self.staged, wasm_bytes, snapshot, &self.config)
    }

    fn commit_replacement(&mut self) -> Result<(), UpdaterError> {
        let next = self.staged.take().ok_or_else(|| {
            UpdaterError::StateError("commit_replacement called with no prepared guest".into())
        })?;
        self.live = Some(next);
        Ok(())
    }

    fn abort_replacement(&mut self) -> Result<(), UpdaterError> {
        self.staged = None;
        Ok(())
    }
}

fn guest_snapshot_state(live: &mut WasmGuestApp) -> Result<Vec<u8>, UpdaterError> {
    let snap = live
        .snapshot_state()
        .map_err(|_| UpdaterError::Unsupported("guest does not support state snapshot".into()))?
        .to_vec();
    if live.is_trapped() {
        return Err(UpdaterError::StateError(
            "live WasmGuestApp trapped while snapshotting state".into(),
        ));
    }
    Ok(snap)
}

fn guest_load_wasm(
    wasm_bytes: &[u8],
    config: &WasmGuestConfig,
) -> Result<WasmGuestApp, UpdaterError> {
    let next = WasmGuestApp::load(wasm_bytes, config.clone())
        .map_err(|e| UpdaterError::StateError(format!("failed loading OTA WASM guest: {e}")))?;
    if next.is_trapped() {
        return Err(UpdaterError::StateError(
            "OTA WASM guest trapped during initial instantiation".into(),
        ));
    }
    Ok(next)
}

fn guest_restore_state(live: &mut WasmGuestApp, snapshot: &[u8]) -> Result<(), UpdaterError> {
    if !snapshot.is_empty() {
        live.restore_state(snapshot).map_err(|_| {
            UpdaterError::Unsupported("guest does not support state restore".into())
        })?;
    }
    if live.is_trapped() {
        return Err(UpdaterError::StateError(
            "OTA WASM guest trapped while restoring state".into(),
        ));
    }
    Ok(())
}

fn guest_prepare_replacement(
    wasm_bytes: &[u8],
    snapshot: &[u8],
    config: &WasmGuestConfig,
) -> Result<WasmGuestApp, UpdaterError> {
    let mut candidate = WasmGuestApp::load(wasm_bytes, config.clone()).map_err(|e| {
        UpdaterError::StateError(format!("OTA replacement WASM load failed: {e}"))
    })?;
    if !snapshot.is_empty() {
        candidate.restore_state(snapshot).map_err(|_| {
            UpdaterError::Unsupported("replacement guest does not support state restore".into())
        })?;
    }
    if candidate.is_trapped() {
        return Err(UpdaterError::StateError(
            "OTA replacement guest trapped during restore_state".into(),
        ));
    }
    candidate.prime_initial_frame(None);
    if candidate.is_trapped() {
        return Err(UpdaterError::StateError(
            "OTA replacement guest trapped during initial frame priming".into(),
        ));
    }
    Ok(candidate)
}

/// Live OTA guest boot session coordinating [`OtaSlotManager`], [`WasmGuestApp`],
/// [`VerifiedSlotAssetSource`], and exact [`BootToken`] health confirmation.
pub struct OtaBootSession {
    slot_manager: OtaSlotManager,
    resolved: ResolvedBootSlot,
    guest: WasmGuestApp,
    asset_chain: Arc<AssetSourceChain>,
    confirmed: bool,
}

impl OtaBootSession {
    /// Resolves the active/pending OTA slot, binds the process [`BootToken`], revalidates the
    /// exact loaded `app.wasm` bytes against `resolved.metadata.wasm_sha256` BEFORE instantiating
    /// [`WasmGuestApp`], mounts [`VerifiedSlotAssetSource`] ONLY AFTER guest instantiation
    /// succeeds, and transactionally rolls back via the exact [`BootToken`] on failure.
    pub fn boot(
        mut slot_manager: OtaSlotManager,
        embedded_wasm: &[u8],
        guest_config: WasmGuestConfig,
        asset_chain: Arc<AssetSourceChain>,
    ) -> Result<Self, UpdaterError> {
        let resolved = slot_manager.resolve_boot_and_bind_process()?;
        let rollback_on_err = |mgr: &mut OtaSlotManager, chain: &AssetSourceChain| {
            chain.unregister(OTA_ASSET_SOURCE_NAME);
            if let Some(slot) = resolved.slot {
                let _ = mgr.rollback_transaction(
                    slot,
                    &resolved.boot_token.update_id,
                    resolved.boot_token.generation,
                );
            }
        };

        let wasm_bytes = match resolved.wasm_path.as_deref() {
            Some(path) => {
                let bytes = match fs::read(path) {
                    Ok(b) => b,
                    Err(e) => {
                        rollback_on_err(&mut slot_manager, &asset_chain);
                        return Err(e.into());
                    }
                };
                let expected_sha = match resolved.metadata.as_ref().map(|m| m.wasm_sha256.as_str()) {
                    Some(sha) if !sha.is_empty() => sha,
                    _ => {
                        rollback_on_err(&mut slot_manager, &asset_chain);
                        return Err(UpdaterError::InvalidSignature(
                            "resolved OTA slot missing authenticated `wasm_sha256`".into(),
                        ));
                    }
                };
                if let Err(err) = nativeview_updater::ota::validate_ota_wasm(&bytes)
                    .and_then(|()| verify_sha256_bytes(&bytes, expected_sha))
                {
                    rollback_on_err(&mut slot_manager, &asset_chain);
                    return Err(err);
                }
                bytes
            }
            None => embedded_wasm.to_vec(),
        };

        let guest = match WasmGuestApp::load(&wasm_bytes, guest_config) {
            Ok(g) if !g.is_trapped() => g,
            Ok(_) => {
                rollback_on_err(&mut slot_manager, &asset_chain);
                return Err(UpdaterError::StateError(
                    "OTA WASM guest trapped during startup".into(),
                ));
            }
            Err(e) => {
                rollback_on_err(&mut slot_manager, &asset_chain);
                return Err(UpdaterError::StateError(format!(
                    "failed instantiating OTA WASM guest: {e}"
                )));
            }
        };

        // Only mount verified assets AFTER guest initialization succeeds!
        if let Err(err) = mount_verified_assets(&slot_manager, &resolved, &asset_chain) {
            rollback_on_err(&mut slot_manager, &asset_chain);
            return Err(err);
        }

        Ok(Self {
            slot_manager,
            resolved,
            guest,
            asset_chain,
            confirmed: false,
        })
    }

    /// Borrows the resolved [`ResolvedBootSlot`] metadata and [`BootToken`].
    #[must_use] pub fn resolved(&self) -> &ResolvedBootSlot { &self.resolved }
    /// Borrows the generation-bound [`BootToken`] minted for this boot.
    #[must_use] pub fn boot_token(&self) -> &BootToken { &self.resolved.boot_token }
    /// Borrows the underlying [`OtaSlotManager`].
    #[must_use] pub fn slot_manager(&self) -> &OtaSlotManager { &self.slot_manager }
    /// Mutably borrows the underlying [`OtaSlotManager`].
    #[must_use] pub fn slot_manager_mut(&mut self) -> &mut OtaSlotManager { &mut self.slot_manager }
    /// Borrows the running [`WasmGuestApp`].
    #[must_use] pub fn guest(&self) -> &WasmGuestApp { &self.guest }
    /// Mutably borrows the running [`WasmGuestApp`].
    #[must_use] pub fn guest_mut(&mut self) -> &mut WasmGuestApp { &mut self.guest }
    /// Borrows the mounted [`AssetSourceChain`].
    #[must_use] pub fn asset_chain(&self) -> &Arc<AssetSourceChain> { &self.asset_chain }

    /// Renders one frame from the booted [`WasmGuestApp`].
    pub fn render_frame(&mut self, frame_id: FrameId) -> Result<AppFrame<'_>, UpdaterError> {
        let has_frame = matches!(self.guest.render_frame(frame_id), AppFrame::Wire(_));
        if self.guest.is_trapped() {
            return Err(UpdaterError::StateError(
                "booted OTA WASM guest trapped during render_frame".into(),
            ));
        }
        if has_frame {
            Ok(AppFrame::Wire(self.guest.last_render_wire()))
        } else {
            Ok(AppFrame::Clean)
        }
    }

    /// Advances the booted [`WasmGuestApp`] by one tick, returning `Err` if the guest traps.
    pub fn tick(&mut self, now_ms: u64) -> Result<bool, UpdaterError> {
        let dirty = self.guest.tick(now_ms);
        if self.guest.is_trapped() {
            return Err(UpdaterError::StateError(
                "booted OTA WASM guest trapped during tick".into(),
            ));
        }
        Ok(dirty)
    }

    /// Loads an `asset://` URI through the mounted [`AssetSourceChain`].
    #[must_use]
    pub fn load_asset(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        self.asset_chain.load(uri)
    }

    /// Confirms this booted slot healthy using its exact generation-bound [`BootToken`],
    /// refusing confirmation if the running [`WasmGuestApp`] has trapped.
    pub fn confirm_healthy(&mut self) -> Result<ActiveSlotInfo, UpdaterError> {
        if self.guest.is_trapped() {
            return Err(UpdaterError::StateError(
                "refusing to confirm health for trapped OTA WASM guest".into(),
            ));
        }
        let info = self
            .slot_manager
            .mark_healthy_with_token(&self.resolved.boot_token)?;
        self.confirmed = true;
        Ok(info)
    }

    /// Returns `true` if [`Self::confirm_healthy`] has succeeded for the current boot.
    #[must_use]
    pub const fn is_confirmed(&self) -> bool {
        self.confirmed
    }

    /// Performs a live transactional hot-swap into the currently pending OTA slot using
    /// transactional [`HotSwapGuestHooks`] (which already prepares and mounts
    /// [`VerifiedSlotAssetSource`] atomically via [`OtaHotSwapCoordinator`]).
    pub fn hot_swap_pending(
        &mut self,
        guest_config: WasmGuestConfig,
    ) -> Result<HotSwapResult, UpdaterError> {
        let mut hooks = BorrowedWasmHotSwapHooks {
            live: &mut self.guest,
            staged: None,
            config: guest_config,
        };
        let res = {
            let mut coord = OtaHotSwapCoordinator::new(&mut self.slot_manager, &self.asset_chain);
            coord.perform_hot_swap(&mut hooks)?
        };
        self.resolved.slot = Some(res.slot);
        self.resolved.boot_token = res.boot_token.clone();
        self.resolved.slot_info = res.slot_info.clone();
        self.confirmed = false;
        Ok(res)
    }
}

struct BorrowedWasmHotSwapHooks<'a> {
    live: &'a mut WasmGuestApp,
    staged: Option<WasmGuestApp>,
    config: WasmGuestConfig,
}

impl HotSwapGuestHooks for BorrowedWasmHotSwapHooks<'_> {
    fn snapshot_state(&mut self) -> Result<Vec<u8>, UpdaterError> {
        guest_snapshot_state(self.live)
    }

    fn load_wasm(&mut self, wasm_bytes: &[u8]) -> Result<(), UpdaterError> {
        *self.live = guest_load_wasm(wasm_bytes, &self.config)?;
        Ok(())
    }

    fn restore_state(&mut self, snapshot: &[u8]) -> Result<(), UpdaterError> {
        guest_restore_state(self.live, snapshot)
    }

    fn supports_transactional_prepare(&self) -> bool {
        true
    }

    fn prepare_replacement(
        &mut self,
        wasm_bytes: &[u8],
        snapshot: &[u8],
    ) -> Result<(), UpdaterError> {
        stage_guest_replacement(&mut self.staged, wasm_bytes, snapshot, &self.config)
    }

    fn commit_replacement(&mut self) -> Result<(), UpdaterError> {
        let next = self.staged.take().ok_or_else(|| {
            UpdaterError::StateError("commit_replacement called with no prepared guest".into())
        })?;
        *self.live = next;
        Ok(())
    }

    fn abort_replacement(&mut self) -> Result<(), UpdaterError> {
        self.staged = None;
        Ok(())
    }
}

fn mount_verified_assets(
    slot_manager: &OtaSlotManager,
    resolved: &ResolvedBootSlot,
    asset_chain: &AssetSourceChain,
) -> Result<(), UpdaterError> {
    let Some(slot) = resolved.slot else {
        asset_chain.unregister(OTA_ASSET_SOURCE_NAME);
        return Ok(());
    };
    let expected_manifest_sha = resolved
        .metadata
        .as_ref()
        .and_then(|m| m.assets_manifest_sha256.as_deref());
    if let Some(expected_sha) = expected_manifest_sha {
        let source = VerifiedSlotAssetSource::from_slot_dir(
            slot_manager.slot_dir(slot),
            Some(expected_sha),
        )?;
        asset_chain.register(Arc::new(source));
    } else {
        asset_chain.unregister(OTA_ASSET_SOURCE_NAME);
    }
    Ok(())
}
