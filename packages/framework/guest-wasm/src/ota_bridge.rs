//! Digest-revalidated native host shell bridge ([`OtaAppInterfaceBridge`] /
//! [`nv_ota_guest_open_interface`]) exposing a verified OTA `app.wasm` bundle as an
//! `NvGetInterfaceFn` compatible with `nv::host::AppModule::from_interface`.

use core::ffi::c_void;
use core::slice;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use nativeview_abi::{FrameId, SurfaceId, ValidatedEvents};
use nativeview_engine::{AppFrame, NvApp, RuntimeApp};
use nativeview_updater::crypto::verify_sha256_bytes;
use nativeview_updater::error::UpdaterError;
use nativeview_updater::ota::VerifiedSlotAssetSource;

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

    fn take_close_request(&mut self) -> bool {
        self.guest
            .as_mut()
            .is_some_and(|g| !g.is_trapped() && g.take_close_request())
    }

    fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
        self.guest
            .as_mut()
            .filter(|g| !g.is_trapped())
            .map_or(nativeview_abi::KeyOutcome::Consumed, |g| g.take_key_outcome())
    }

    fn drain_pointer_capture_requests(
        &mut self,
        sink: &mut dyn FnMut(nativeview_engine::tracker::PointerCaptureRequest),
    ) {
        if let Some(ref mut g) = self.guest
            && !g.is_trapped()
        {
            g.drain_pointer_capture_requests(sink);
        }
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
    /// Reads, revalidates the exact `app.wasm` bytes against `expected_wasm_sha256` (and
    /// `assets.nvmanifest` against `expected_assets_manifest_sha256` when present), and
    /// instantiates `WasmGuestApp`, returning [`nv_ota_guest_get_interface`] strictly after
    /// guest startup and initial frame validation succeed without trapping.
    pub fn open(
        wasm_path: &Path,
        assets_dir: Option<&Path>,
        release_tag: &str,
        expected_wasm_sha256: &str,
        expected_assets_manifest_sha256: Option<&str>,
        config: WasmGuestConfig,
    ) -> Result<NvOtaGetInterfaceFn, UpdaterError> {
        if expected_wasm_sha256.trim().is_empty() {
            return Err(UpdaterError::InvalidSignature(
                "OTA guest open requires authenticated `expected_wasm_sha256`".into(),
            ));
        }
        let wasm_bytes = fs::read(wasm_path)?;
        nativeview_updater::ota::validate_ota_wasm(&wasm_bytes)?;
        verify_sha256_bytes(&wasm_bytes, expected_wasm_sha256)?;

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
            if let Some(expected_manifest_sha) = expected_assets_manifest_sha256 {
                let _ = VerifiedSlotAssetSource::from_slot_dir(slot_dir, Some(expected_manifest_sha))?;
            } else if manifest_path.is_file() || (assets.is_dir() && dir_has_any_file(assets)) {
                return Err(UpdaterError::InvalidSignature(format!(
                    "OTA assets directory `{}` lacks authenticated `expected_assets_manifest_sha256`",
                    assets.display()
                )));
            }
        } else if expected_assets_manifest_sha256.is_some() {
            return Err(UpdaterError::InvalidSignature(
                "authenticated `expected_assets_manifest_sha256` provided without an assets directory".into(),
            ));
        }

        let mut guest = WasmGuestApp::load(&wasm_bytes, config.clone()).map_err(|e| {
            UpdaterError::StateError(format!("failed instantiating OTA WASM guest: {e}"))
        })?;
        if guest.is_trapped() {
            return Err(UpdaterError::StateError(
                "OTA WASM guest trapped during startup".into(),
            ));
        }
        // Prime & preserve the initial keyframe so the first real host surface render receives it
        // intact instead of discarding a one-shot initial keyframe (P0.6)!
        guest.prime_initial_frame(None);
        if guest.is_trapped() {
            return Err(UpdaterError::StateError(
                "OTA WASM guest trapped during initial frame priming".into(),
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
/// to revalidate `app.wasm` against `expected_wasm_sha256` (and `assets.nvmanifest` against
/// `expected_assets_manifest_sha256`), instantiate a real [`WasmGuestApp`], and return an
/// `NvGetInterfaceFn`.
///
/// Returns `None` (`NULL`) if reading, digest revalidation, or startup validation fails so the
/// shell rolls back via its exact `BootToken` and falls back cleanly to the embedded native app.
///
/// # Safety
/// All non-empty input byte slices must point to valid readable UTF-8 memory for the call duration.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn nv_ota_guest_open_interface(
    wasm_path_ptr: *const u8,
    wasm_path_len: usize,
    assets_dir_ptr: *const u8,
    assets_dir_len: usize,
    release_tag_ptr: *const u8,
    release_tag_len: usize,
    expected_wasm_sha256_ptr: *const u8,
    expected_wasm_sha256_len: usize,
    expected_assets_manifest_sha256_ptr: *const u8,
    expected_assets_manifest_sha256_len: usize,
) -> Option<NvOtaGetInterfaceFn> {
    // SAFETY: Caller upholds C-ABI UTF-8 slice contracts for all five inputs.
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
    // SAFETY: Caller upholds C-ABI UTF-8 slice contract.
    let Ok(expected_wasm_sha) = (unsafe {
        read_utf8_slice(expected_wasm_sha256_ptr, expected_wasm_sha256_len)
    }) else {
        return None;
    };
    if expected_wasm_sha.is_empty() {
        return None;
    }
    // SAFETY: Caller upholds C-ABI UTF-8 slice contract.
    let Ok(expected_assets_sha) = (unsafe {
        read_utf8_slice(
            expected_assets_manifest_sha256_ptr,
            expected_assets_manifest_sha256_len,
        )
    }) else {
        return None;
    };
    let assets_opt = (!assets_dir.is_empty()).then(|| PathBuf::from(assets_dir));
    let assets_sha_opt = (!expected_assets_sha.is_empty()).then_some(expected_assets_sha);
    let default_cfg = WasmGuestConfig::for_ota(
        SurfaceId::new(1, 0),
        Arc::new(PermissionStore::in_memory()),
    );
    OtaAppInterfaceBridge::open(
        Path::new(wasm_path),
        assets_opt.as_deref(),
        release_tag,
        expected_wasm_sha,
        assets_sha_opt,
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
