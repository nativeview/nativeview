//! Real WASM guest OTA boot session, authenticated [`VerifiedSlotAssetSource`], and
//! transactional [`WasmGuestHotSwapHooks`] backed by [`WasmGuestApp`].

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nativeview_abi::FrameId;
use nativeview_assets::AssetManifest;
use nativeview_engine::{AppFrame, RuntimeApp};
use nativeview_resources::{
    AssetError, AssetPayload, AssetSource, AssetSourceChain, decode_relative_asset_path,
    read_contained_file, strip_uri_scheme,
};
use nativeview_updater::crypto::verify_sha256_bytes;
use nativeview_updater::error::UpdaterError;
use nativeview_updater::ota::hot_swap::{
    HotSwapGuestHooks, HotSwapResult, OTA_ASSET_SOURCE_NAME, OtaHotSwapCoordinator,
};
use nativeview_updater::ota::slots::{BootToken, OtaSlotManager, ResolvedBootSlot};
use nativeview_updater::policy::MAX_OTA_ASSET_BYTES;
use nativeview_updater::spec::ActiveSlotInfo;

use crate::runner::{WasmGuestApp, WasmGuestConfig};

/// Authenticated [`AssetSource`] serving files strictly declared in a verified `NVAM0001`
/// `assets.nvmanifest` inside an OTA slot directory.
///
/// Any `asset://` path not present in the authenticated manifest is rejected, and every read
/// verifies exact byte length and SHA-256 digest before returning bytes to the guest/host.
#[derive(Debug, Clone)]
pub struct VerifiedSlotAssetSource {
    assets_root: PathBuf,
    declared: HashMap<String, (u64, String)>,
}

impl VerifiedSlotAssetSource {
    /// Loads and authenticates `<slot_dir>/assets.nvmanifest` against `expected_manifest_sha256`
    /// (when provided), building a fail-closed asset lookup table rooted at `<slot_dir>/assets`.
    pub fn from_slot_dir(
        slot_dir: impl AsRef<Path>,
        expected_manifest_sha256: Option<&str>,
    ) -> Result<Self, UpdaterError> {
        let slot_dir = slot_dir.as_ref();
        let manifest_path = slot_dir.join("assets.nvmanifest");
        let manifest_raw = fs::read(&manifest_path).map_err(|e| {
            UpdaterError::NotFound(format!(
                "missing authenticated `assets.nvmanifest` at `{}`: {e}",
                manifest_path.display()
            ))
        })?;
        if let Some(expected) = expected_manifest_sha256 {
            verify_sha256_bytes(&manifest_raw, expected)?;
        }
        let manifest = AssetManifest::decode(&manifest_raw).map_err(|e| {
            UpdaterError::InvalidArg(format!("invalid NVAM0001 assets.nvmanifest: {e}"))
        })?;
        let mut declared = HashMap::with_capacity(manifest.entries().len());
        let mut total = 0u64;
        for entry in manifest.entries() {
            nativeview_updater::ota::validate_ota_rel_path(&entry.path)?;
            total = total
                .checked_add(entry.size)
                .ok_or(UpdaterError::PayloadTooLarge {
                    actual: u64::MAX,
                    max: u64::from(MAX_OTA_ASSET_BYTES),
                })?;
            if total > u64::from(MAX_OTA_ASSET_BYTES) {
                return Err(UpdaterError::PayloadTooLarge {
                    actual: total,
                    max: u64::from(MAX_OTA_ASSET_BYTES),
                });
            }
            declared.insert(entry.path.clone(), (entry.size, entry.sha256_hex()));
        }
        Ok(Self {
            assets_root: slot_dir.join("assets"),
            declared,
        })
    }

    /// Returns the number of authenticated assets declared in `assets.nvmanifest`.
    #[must_use]
    pub fn declared_count(&self) -> usize {
        self.declared.len()
    }

    /// Returns `true` if `rel_path` is declared in the authenticated `assets.nvmanifest`.
    #[must_use]
    pub fn contains_declared(&self, rel_path: &str) -> bool {
        self.declared.contains_key(rel_path)
    }

    /// Returns the slot `assets/` directory path.
    #[must_use]
    pub fn assets_root(&self) -> &Path {
        &self.assets_root
    }
}

impl AssetSource for VerifiedSlotAssetSource {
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
        let Some((expected_size, expected_sha)) = self.declared.get(&clean) else {
            return Some(Err(AssetError::InvalidUri(format!(
                "OTA asset `{clean}` is not declared in authenticated assets.nvmanifest"
            ))));
        };
        match read_contained_file(&self.assets_root, &clean, MAX_OTA_ASSET_BYTES as usize) {
            Ok(mut payload) => {
                if payload.bytes.len() as u64 != *expected_size {
                    return Some(Err(AssetError::Io(format!(
                        "OTA asset `{clean}` size mismatch: expected {expected_size}, got {}",
                        payload.bytes.len()
                    ))));
                }
                if let Err(err) = verify_sha256_bytes(&payload.bytes, expected_sha) {
                    return Some(Err(AssetError::Io(format!(
                        "OTA asset `{clean}` digest verification failed: {err}"
                    ))));
                }
                if payload.media_type.is_none() {
                    payload.media_type = Some(mime_hint_for_path(Path::new(&clean)).into());
                }
                Some(Ok(payload))
            }
            Err(e) => Some(Err(e)),
        }
    }
}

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
    #[must_use]
    pub fn live(&self) -> Option<&WasmGuestApp> {
        self.live.as_ref()
    }

    /// Mutably borrows the currently live [`WasmGuestApp`].
    #[must_use]
    pub fn live_mut(&mut self) -> Option<&mut WasmGuestApp> {
        self.live.as_mut()
    }

    /// Consumes the hooks and returns the active live [`WasmGuestApp`].
    pub fn into_live(self) -> Result<WasmGuestApp, UpdaterError> {
        self.live
            .ok_or_else(|| UpdaterError::StateError("no live WasmGuestApp available".into()))
    }
}

impl HotSwapGuestHooks for WasmGuestHotSwapHooks {
    fn snapshot_state(&mut self) -> Result<Vec<u8>, UpdaterError> {
        let live = self
            .live
            .as_mut()
            .ok_or_else(|| UpdaterError::StateError("no live WasmGuestApp to snapshot".into()))?;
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

    fn load_wasm(&mut self, wasm_bytes: &[u8]) -> Result<(), UpdaterError> {
        let next = WasmGuestApp::load(wasm_bytes, self.config.clone())
            .map_err(|e| UpdaterError::StateError(format!("failed loading OTA WASM guest: {e}")))?;
        if next.is_trapped() {
            return Err(UpdaterError::StateError(
                "OTA WASM guest trapped during initial instantiation".into(),
            ));
        }
        self.live = Some(next);
        Ok(())
    }

    fn restore_state(&mut self, snapshot: &[u8]) -> Result<(), UpdaterError> {
        let live = self
            .live
            .as_mut()
            .ok_or_else(|| UpdaterError::StateError("no live WasmGuestApp to restore".into()))?;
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

    fn supports_transactional_prepare(&self) -> bool {
        true
    }

    fn prepare_replacement(
        &mut self,
        wasm_bytes: &[u8],
        snapshot: &[u8],
    ) -> Result<(), UpdaterError> {
        self.staged = None;
        let mut candidate = WasmGuestApp::load(wasm_bytes, self.config.clone()).map_err(|e| {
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
        let _ = candidate.render_frame(FrameId(1));
        if candidate.is_trapped() {
            return Err(UpdaterError::StateError(
                "OTA replacement guest trapped during initial render_frame validation".into(),
            ));
        }
        self.staged = Some(candidate);
        Ok(())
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
    /// Resolves the active/pending OTA slot, binds the process [`BootToken`], verifies and mounts
    /// [`VerifiedSlotAssetSource`], and instantiates the real [`WasmGuestApp`] (falling back to
    /// `embedded_wasm` when running on the embedded slot).
    pub fn boot(
        mut slot_manager: OtaSlotManager,
        embedded_wasm: &[u8],
        guest_config: WasmGuestConfig,
        asset_chain: Arc<AssetSourceChain>,
    ) -> Result<Self, UpdaterError> {
        let resolved = slot_manager.resolve_boot_and_bind_process()?;
        let wasm_bytes = match resolved.wasm_path.as_deref() {
            Some(path) => fs::read(path)?,
            None => embedded_wasm.to_vec(),
        };

        mount_verified_assets(&slot_manager, &resolved, &asset_chain)?;

        let guest = WasmGuestApp::load(&wasm_bytes, guest_config).map_err(|e| {
            UpdaterError::StateError(format!("failed instantiating OTA WASM guest: {e}"))
        })?;
        if guest.is_trapped() {
            return Err(UpdaterError::StateError(
                "OTA WASM guest trapped during startup".into(),
            ));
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
    #[must_use]
    pub fn resolved(&self) -> &ResolvedBootSlot {
        &self.resolved
    }

    /// Borrows the generation-bound [`BootToken`] minted for this boot.
    #[must_use]
    pub fn boot_token(&self) -> &BootToken {
        &self.resolved.boot_token
    }

    /// Borrows the underlying [`OtaSlotManager`].
    #[must_use]
    pub fn slot_manager(&self) -> &OtaSlotManager {
        &self.slot_manager
    }

    /// Mutably borrows the underlying [`OtaSlotManager`].
    #[must_use]
    pub fn slot_manager_mut(&mut self) -> &mut OtaSlotManager {
        &mut self.slot_manager
    }

    /// Borrows the running [`WasmGuestApp`].
    #[must_use]
    pub fn guest(&self) -> &WasmGuestApp {
        &self.guest
    }

    /// Mutably borrows the running [`WasmGuestApp`].
    #[must_use]
    pub fn guest_mut(&mut self) -> &mut WasmGuestApp {
        &mut self.guest
    }

    /// Borrows the mounted [`AssetSourceChain`].
    #[must_use]
    pub fn asset_chain(&self) -> &Arc<AssetSourceChain> {
        &self.asset_chain
    }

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
    /// transactional [`HotSwapGuestHooks`] and re-mounts [`VerifiedSlotAssetSource`] for the
    /// swapped slot, keeping the existing live guest intact on any prepare/commit error.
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
        let slot_dir = self.slot_manager.slot_dir(res.slot);
        let expected_manifest_sha = self
            .slot_manager
            .state()
            .slot_meta(res.slot)
            .and_then(|m| m.assets_manifest_sha256.clone());
        if let Some(sha) = expected_manifest_sha {
            let src = VerifiedSlotAssetSource::from_slot_dir(&slot_dir, Some(&sha))?;
            self.asset_chain.register(Arc::new(src));
        } else {
            self.asset_chain.unregister(OTA_ASSET_SOURCE_NAME);
        }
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
        let snap = self
            .live
            .snapshot_state()
            .map_err(|_| UpdaterError::Unsupported("guest does not support state snapshot".into()))?
            .to_vec();
        if self.live.is_trapped() {
            return Err(UpdaterError::StateError(
                "live WasmGuestApp trapped while snapshotting state".into(),
            ));
        }
        Ok(snap)
    }

    fn load_wasm(&mut self, wasm_bytes: &[u8]) -> Result<(), UpdaterError> {
        let next = WasmGuestApp::load(wasm_bytes, self.config.clone())
            .map_err(|e| UpdaterError::StateError(format!("failed loading OTA WASM guest: {e}")))?;
        if next.is_trapped() {
            return Err(UpdaterError::StateError(
                "OTA WASM guest trapped during initial instantiation".into(),
            ));
        }
        *self.live = next;
        Ok(())
    }

    fn restore_state(&mut self, snapshot: &[u8]) -> Result<(), UpdaterError> {
        if !snapshot.is_empty() {
            self.live.restore_state(snapshot).map_err(|_| {
                UpdaterError::Unsupported("guest does not support state restore".into())
            })?;
        }
        if self.live.is_trapped() {
            return Err(UpdaterError::StateError(
                "OTA WASM guest trapped while restoring state".into(),
            ));
        }
        Ok(())
    }

    fn supports_transactional_prepare(&self) -> bool {
        true
    }

    fn prepare_replacement(
        &mut self,
        wasm_bytes: &[u8],
        snapshot: &[u8],
    ) -> Result<(), UpdaterError> {
        self.staged = None;
        let mut candidate = WasmGuestApp::load(wasm_bytes, self.config.clone()).map_err(|e| {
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
        let _ = candidate.render_frame(FrameId(1));
        if candidate.is_trapped() {
            return Err(UpdaterError::StateError(
                "OTA replacement guest trapped during initial render_frame validation".into(),
            ));
        }
        self.staged = Some(candidate);
        Ok(())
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
