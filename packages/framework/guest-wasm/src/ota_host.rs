//! Real WASM guest OTA boot session, [`OtaAppInterfaceBridge`] (`nv_ota_guest_open_interface`),
//! re-exported authenticated [`VerifiedSlotAssetSource`], and transactional
//! [`WasmGuestHotSwapHooks`] backed by [`WasmGuestApp`].

use core::ffi::c_void;
use core::slice;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use nativeview_abi::{FrameId, SurfaceId, ValidatedEvents};
use nativeview_engine::{AppFrame, NvApp, RuntimeApp};
use nativeview_resources::{AssetError, AssetPayload, AssetSourceChain};
use nativeview_updater::error::UpdaterError;
use nativeview_updater::ota::hot_swap::{
    HotSwapGuestHooks, HotSwapResult, OTA_ASSET_SOURCE_NAME, OtaHotSwapCoordinator,
};
use nativeview_updater::ota::slots::{BootToken, OtaSlotManager, ResolvedBootSlot};
use nativeview_updater::spec::ActiveSlotInfo;

pub use nativeview_updater::ota::VerifiedSlotAssetSource;

use crate::policy::PermissionStore;
use crate::runner::{WasmGuestApp, WasmGuestConfig};

/// C-ABI `NvGetInterfaceFn` signature returned to native host shells (`AppModule::from_interface`).
pub type NvOtaGetInterfaceFn = unsafe extern "C" fn(u32) -> *const c_void;

struct ActiveOtaGuestBlueprint {
    wasm_bytes: Vec<u8>,
    config: WasmGuestConfig,
    prebuilt: Option<WasmGuestApp>,
    release_tag: String,
}

fn active_ota_blueprint() -> &'static Mutex<Option<ActiveOtaGuestBlueprint>> {
    static BLUEPRINT: OnceLock<Mutex<Option<ActiveOtaGuestBlueprint>>> = OnceLock::new();
    BLUEPRINT.get_or_init(|| Mutex::new(None))
}

struct OtaGuestNvApp {
    guest: Option<WasmGuestApp>,
    snapshot_buf: Vec<u8>,
}

impl NvApp for OtaGuestNvApp {
    fn create(_surface_id: SurfaceId) -> Self {
        let guest = {
            let mut guard = active_ota_blueprint()
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(ref mut bp) = *guard {
                if let Some(prebuilt) = bp.prebuilt.take() {
                    Some(prebuilt)
                } else {
                    WasmGuestApp::load(&bp.wasm_bytes, bp.config.clone()).ok()
                }
            } else {
                None
            }
        };
        Self {
            guest,
            snapshot_buf: Vec::new(),
        }
    }

    fn render(&mut self, frame_id: FrameId) -> &[u8] {
        let Some(ref mut g) = self.guest else {
            return &[];
        };
        let has_wire = matches!(g.render_frame(frame_id), AppFrame::Wire(_));
        if g.is_trapped() || !has_wire {
            return &[];
        }
        g.last_render_wire()
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let Some(ref mut g) = self.guest else {
            return false;
        };
        if g.is_trapped() {
            return false;
        }
        let dirty = g.dispatch_events(events);
        !g.is_trapped() && dirty
    }

    fn tick(&mut self, now_ms: u64) -> bool {
        let Some(ref mut g) = self.guest else {
            return false;
        };
        if g.is_trapped() {
            return false;
        }
        let dirty = g.tick(now_ms);
        !g.is_trapped() && dirty
    }

    fn snapshot_state(&mut self) -> &[u8] {
        self.snapshot_buf.clear();
        if let Some(ref mut g) = self.guest
            && !g.is_trapped()
            && let Ok(snap) = g.snapshot_state()
        {
            self.snapshot_buf.extend_from_slice(snap);
        }
        &self.snapshot_buf
    }

    fn restore_state(&mut self, state: &[u8]) {
        if let Some(ref mut g) = self.guest
            && !g.is_trapped()
            && !state.is_empty()
        {
            let _ = g.restore_state(state);
        }
    }
}

nativeview_engine::export_nv_app!(OtaGuestNvApp, symbol = nv_ota_guest_get_interface);

unsafe extern "C" {
    fn nv_ota_guest_get_interface(interface_id: u32) -> *const c_void;
}

/// Native host shell bridge validating and exposing a booted OTA `app.wasm` bundle as an
/// `NvGetInterfaceFn` compatible with `nv::host::AppModule::from_interface`.
pub struct OtaAppInterfaceBridge;

impl OtaAppInterfaceBridge {
    /// Reads, validates, and instantiates `wasm_path` (plus verifies `assets_dir`'s authenticated
    /// `assets.nvmanifest` when present), returning [`nv_ota_guest_get_interface`] strictly after
    /// guest startup and initial frame validation succeed without trapping.
    pub fn open(
        wasm_path: &Path,
        assets_dir: Option<&Path>,
        release_tag: &str,
        config: WasmGuestConfig,
    ) -> Result<NvOtaGetInterfaceFn, UpdaterError> {
        let wasm_bytes = fs::read(wasm_path)?;
        nativeview_updater::ota::validate_ota_wasm(&wasm_bytes)?;

        // Fail closed on unverified/tampered OTA assets BEFORE instantiating the guest.
        if let Some(assets) = assets_dir
            && !assets.as_os_str().is_empty()
        {
            let slot_dir = if assets.file_name().and_then(|n| n.to_str()) == Some("assets") {
                assets.parent().unwrap_or(assets)
            } else {
                assets
            };
            let manifest_path = slot_dir.join("assets.nvmanifest");
            if manifest_path.is_file() {
                let _ = VerifiedSlotAssetSource::from_slot_dir(slot_dir, None)?;
            } else if assets.is_dir() && dir_has_any_file(assets) {
                return Err(UpdaterError::InvalidSignature(format!(
                    "OTA assets directory `{}` is missing authenticated `assets.nvmanifest`",
                    assets.display()
                )));
            }
        }

        let mut guest = WasmGuestApp::load(&wasm_bytes, config.clone()).map_err(|e| {
            UpdaterError::StateError(format!("failed instantiating OTA WASM guest: {e}"))
        })?;
        if guest.is_trapped() {
            return Err(UpdaterError::StateError(
                "OTA WASM guest trapped during startup".into(),
            ));
        }
        let _ = guest.render_frame(FrameId(1));
        if guest.is_trapped() {
            return Err(UpdaterError::StateError(
                "OTA WASM guest trapped during initial render_frame validation".into(),
            ));
        }

        let mut guard = active_ota_blueprint()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = Some(ActiveOtaGuestBlueprint {
            wasm_bytes,
            config,
            prebuilt: Some(guest),
            release_tag: release_tag.to_owned(),
        });
        Ok(nv_ota_guest_get_interface)
    }

    /// Returns the active OTA release tag currently loaded in the bridge, if any.
    #[must_use]
    pub fn active_release_tag() -> Option<String> {
        active_ota_blueprint()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|bp| bp.release_tag.clone())
    }

    /// Clears any cached OTA guest blueprint (useful for isolated tests).
    pub fn clear() {
        *active_ota_blueprint()
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// C ABI entry point invoked by native C++/ObjC++ host shells (`nv::updater::load_ota_app_interface`)
/// to load and validate an OTA slot's `app.wasm` into a real [`WasmGuestApp`] and return an
/// `NvGetInterfaceFn` (`Option<unsafe extern "C" fn(u32) -> *const c_void>`).
///
/// Returns `None` (`NULL`) if reading, verification, or startup validation fails so the shell
/// rolls back and falls back cleanly to the embedded native app.
///
/// # Safety
/// All non-empty input byte slices must point to valid readable UTF-8 memory for the call duration.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_ota_guest_open_interface(
    wasm_path_ptr: *const u8,
    wasm_path_len: usize,
    assets_dir_ptr: *const u8,
    assets_dir_len: usize,
    release_tag_ptr: *const u8,
    release_tag_len: usize,
) -> Option<NvOtaGetInterfaceFn> {
    // SAFETY: Caller upholds C-ABI UTF-8 slice contract for all three inputs.
    let Ok(wasm_path) = (unsafe { read_utf8_slice(wasm_path_ptr, wasm_path_len) }) else {
        return None;
    };
    if wasm_path.is_empty() {
        return None;
    }
    // SAFETY: Caller upholds C-ABI UTF-8 slice contract.
    let Ok(assets_dir) = (unsafe { read_utf8_slice(assets_dir_ptr, assets_dir_len) }) else {
        return None;
    };
    // SAFETY: Caller upholds C-ABI UTF-8 slice contract.
    let Ok(release_tag) = (unsafe { read_utf8_slice(release_tag_ptr, release_tag_len) }) else {
        return None;
    };
    let assets_opt = (!assets_dir.is_empty()).then(|| PathBuf::from(assets_dir));
    let default_cfg = WasmGuestConfig::new(
        SurfaceId::new(1, 0),
        "https://ota.nativeview.local",
        Arc::new(PermissionStore::in_memory()),
    );
    OtaAppInterfaceBridge::open(
        Path::new(wasm_path),
        assets_opt.as_deref(),
        release_tag,
        default_cfg,
    )
    .ok()
}

unsafe fn read_utf8_slice<'a>(ptr: *const u8, len: usize) -> Result<&'a str, ()> {
    if len == 0 {
        return Ok("");
    }
    if ptr.is_null() {
        return Err(());
    }
    // SAFETY: Non-null caller pointer readable for `len` bytes.
    core::str::from_utf8(unsafe { slice::from_raw_parts(ptr, len) }).map_err(|_| ())
}

fn dir_has_any_file(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if dir_has_any_file(&p) {
                return true;
            }
        } else {
            return true;
        }
    }
    false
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
        self.staged = None;
        self.staged = Some(guest_prepare_replacement(wasm_bytes, snapshot, &self.config)?);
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
    let _ = candidate.render_frame(FrameId(1));
    if candidate.is_trapped() {
        return Err(UpdaterError::StateError(
            "OTA replacement guest trapped during initial render_frame validation".into(),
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

        let guest = WasmGuestApp::load(&wasm_bytes, guest_config).map_err(|e| {
            UpdaterError::StateError(format!("failed instantiating OTA WASM guest: {e}"))
        })?;
        if guest.is_trapped() {
            return Err(UpdaterError::StateError(
                "OTA WASM guest trapped during startup".into(),
            ));
        }

        // Only mount verified assets AFTER guest initialization succeeds!
        mount_verified_assets(&slot_manager, &resolved, &asset_chain)?;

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
        self.staged = None;
        self.staged = Some(guest_prepare_replacement(wasm_bytes, snapshot, &self.config)?);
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
