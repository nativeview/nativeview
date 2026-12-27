//! Digest-revalidated native host shell bridge ([`OtaAppInterfaceBridge`] /
//! [`nv_ota_guest_open_interface`]) exposing a verified OTA `app.wasm` bundle as an
//! `NvGetInterfaceFn` compatible with `nv::host::AppModule::from_interface`.

use core::ffi::c_void;
use core::slice;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use nativeview_abi::{
    ColorScheme, FrameId, HostServiceId, KeyOutcome, MemoryPressureLevel, NodeId, NvAnimKeyframe,
    NvCommitView, NvCompositorAnimation, NvDirectHostEnv, NvGestureDisposition, NvHostCallbacks,
    NvIntrinsicSize, NvLayoutRect, NvMapEntry, NvPropsRef, NvPublishOverride, NvRuntimeStatus,
    NvScrollContainer, NvScrollOffset, NvSizeConstraints, NvStrSlice, NvTickHookRegistrar,
    NvTickHookVtable, NvValue, SurfaceId, ValidatedEvents, NV_TICK_DEMAND_AFTER_MS,
    NV_TICK_DEMAND_NEXT_FRAME,
};
use nativeview_engine::tracker::PointerCaptureRequest;
use nativeview_engine::{
    AppFrame, AppTickHook, CompositorAnimSink, HostTextMeasurer, HotPatchMsg, NodePublishOverride,
    NvApp, PublishOverrideSink, RuntimeApp, TickDemand, TickHookRegistrar, TickHookWaker,
    TickPriority, WakeBridge,
};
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

/// [`NvApp`] wrapper forwarding every surface, frame-clock, tick-hook, props, event, host,
/// direct-FFI, theme, and scale-factor call to the verified OTA [`WasmGuestApp`].
pub struct OtaGuestNvApp {
    guest: Option<WasmGuestApp>,
    snapshot_buf: Vec<u8>,
    waker_slot: Arc<Mutex<Option<core::task::Waker>>>,
    wake_installed: bool,
    last_dpr: f32,
}

impl OtaGuestNvApp {
    #[inline]
    fn live_mut(&mut self) -> Option<&mut WasmGuestApp> {
        self.guest.as_mut().filter(|g| !g.is_trapped())
    }
    #[inline]
    fn live(&self) -> Option<&WasmGuestApp> {
        self.guest.as_ref().filter(|g| !g.is_trapped())
    }
}

#[inline]
fn decode_tick_demand(raw: u32, ms: u32) -> TickDemand {
    if raw == NV_TICK_DEMAND_NEXT_FRAME { TickDemand::NextFrame }
    else if raw == NV_TICK_DEMAND_AFTER_MS { TickDemand::AfterMs(ms) }
    else { TickDemand::Idle }
}

struct RawTickHookBridge {
    vtable: NvTickHookVtable,
    ctx: *mut c_void,
    waker_box: Option<Box<TickHookWaker>>,
}

// SAFETY: `NvTickHookVtable` + `ctx` come from `WasmGuestApp::install_tick_hooks` (`AppTickHook: Send`).
unsafe impl Send for RawTickHookBridge {}

impl Drop for RawTickHookBridge {
    fn drop(&mut self) {
        if let Some(destroy) = self.vtable.destroy && !self.ctx.is_null() {
            // SAFETY: Owns `ctx` registered via `WasmGuestApp::install_tick_hooks`.
            unsafe { destroy(self.ctx) };
            self.ctx = core::ptr::null_mut();
        }
        self.waker_box = None;
    }
}

unsafe extern "C" fn fwd_override(sink_ctx: *mut c_void, raw: *const NvPublishOverride) {
    if sink_ctx.is_null() || raw.is_null() { return; }
    // SAFETY: `sink_ctx` borrows the active `PublishOverrideSink`; `raw` is non-null.
    unsafe {
        let sink = &mut *sink_ctx.cast::<PublishOverrideSink<'_>>();
        if let Some(ov) = NodePublishOverride::from_abi(&*raw) { sink.emit(&ov); }
    }
}

unsafe extern "C" fn fwd_resource(
    sink_ctx: *mut c_void, node: NodeId, field: u32, kind: u64, words: *const u32, len: u32,
) {
    if sink_ctx.is_null() { return; }
    // SAFETY: `sink_ctx` borrows the active `PublishOverrideSink`; `words` has `len` items if non-null.
    unsafe {
        let sink = &mut *sink_ctx.cast::<PublishOverrideSink<'_>>();
        let data = if words.is_null() || len == 0 { &[] } else { slice::from_raw_parts(words, len as usize) };
        sink.emit_resource(node, field, kind, data);
    }
}

unsafe extern "C" fn fwd_settled(sink_ctx: *mut c_void, node: NodeId, mask: u32) {
    if sink_ctx.is_null() { return; }
    // SAFETY: `sink_ctx` borrows the active `PublishOverrideSink`.
    unsafe { &mut *sink_ctx.cast::<PublishOverrideSink<'_>>() }.settled(node, mask);
}

unsafe extern "C" fn fwd_anim(
    sink_ctx: *mut c_void, anim: *const NvCompositorAnimation, kfs: *const NvAnimKeyframe, n: u32,
) {
    if sink_ctx.is_null() || anim.is_null() { return; }
    // SAFETY: `sink_ctx` borrows `CompositorAnimSink`; `anim` and `kfs..n` are valid for this call.
    unsafe {
        let sink = &mut *sink_ctx.cast::<CompositorAnimSink<'_>>();
        let slice = if kfs.is_null() || n == 0 { &[] } else { slice::from_raw_parts(kfs, n as usize) };
        sink.emit(&*anim, slice);
    }
}

unsafe extern "C" fn fwd_waker(wake_ctx: *mut c_void) {
    if !wake_ctx.is_null() {
        // SAFETY: `wake_ctx` points to `RawTickHookBridge::waker_box` kept alive until after `destroy`.
        unsafe { &*wake_ctx.cast::<TickHookWaker>() }.wake();
    }
}

unsafe extern "C" fn collect_raw_tick_hook(
    reg_ctx: *mut c_void, hook: *const NvTickHookVtable, ctx: *mut c_void,
) -> i32 {
    if reg_ctx.is_null() || hook.is_null() { return NvRuntimeStatus::InvalidArg as i32; }
    // SAFETY: `reg_ctx` points to local `Vec<RawTickHookBridge>` and `hook` is a valid vtable.
    unsafe {
        (*reg_ctx.cast::<Vec<RawTickHookBridge>>()).push(RawTickHookBridge {
            vtable: *hook, ctx, waker_box: None,
        });
    }
    NvRuntimeStatus::Ok as i32
}

impl AppTickHook for RawTickHookBridge {
    const PRIORITY: TickPriority = TickPriority::MOTION;
    fn demand(&self) -> TickDemand {
        let mut ms = 0u32;
        // SAFETY: `self.ctx` is owned by this bridge.
        self.vtable.demand.map_or(TickDemand::Idle, |f| decode_tick_demand(unsafe { f(self.ctx, &mut ms) }, ms))
    }
    unsafe fn on_commit(&mut self, commit: &NvCommitView) -> TickDemand {
        let mut ms = 0u32;
        // SAFETY: Caller upholds `NvCommitView` validity for this synchronous call.
        self.vtable.on_commit.map_or_else(|| self.demand(), |f| decode_tick_demand(unsafe { f(self.ctx, &raw const *commit, &mut ms) }, ms))
    }
    fn on_layout(&mut self, rects: &[NvLayoutRect], box_kinds: &[u8], flags: u32) -> TickDemand {
        let mut ms = 0u32;
        let len = rects.len().min(box_kinds.len()) as u32;
        // SAFETY: Both slices are valid for `len` elements for this call.
        self.vtable.on_layout.map_or(TickDemand::Idle, |f| decode_tick_demand(unsafe { f(self.ctx, rects.as_ptr(), box_kinds.as_ptr(), len, flags, &mut ms) }, ms))
    }
    fn on_scroll(&mut self, offsets: &[NvScrollOffset], containers: &[NvScrollContainer]) -> TickDemand {
        let mut ms = 0u32;
        // SAFETY: Both slices are valid for their lengths for this call.
        self.vtable.on_scroll.map_or(TickDemand::Idle, |f| decode_tick_demand(unsafe { f(self.ctx, offsets.as_ptr(), offsets.len() as u32, containers.as_ptr(), containers.len() as u32, &mut ms) }, ms))
    }
    fn tick(&mut self, dt_s: f32, now_ms: u64) -> TickDemand {
        let mut ms = 0u32;
        // SAFETY: `self.ctx` is owned by this bridge.
        self.vtable.tick.map_or(TickDemand::Idle, |f| decode_tick_demand(unsafe { f(self.ctx, dt_s, now_ms, &mut ms) }, ms))
    }
    fn set_reduced_motion(&mut self, reduced: bool) -> TickDemand {
        let mut ms = 0u32;
        // SAFETY: `self.ctx` is owned by this bridge.
        self.vtable.set_reduced_motion.map_or(TickDemand::Idle, |f| decode_tick_demand(unsafe { f(self.ctx, u32::from(reduced), &mut ms) }, ms))
    }
    fn set_compositor_anim_caps(&mut self, caps: u32) -> TickDemand {
        let mut ms = 0u32;
        // SAFETY: `self.ctx` is owned by this bridge.
        self.vtable.set_compositor_anim_caps.map_or(TickDemand::Idle, |f| decode_tick_demand(unsafe { f(self.ctx, caps, &mut ms) }, ms))
    }
    fn has_publish_overrides(&self) -> bool {
        // SAFETY: `self.ctx` is owned by this bridge.
        self.vtable.has_publish_overrides.is_some_and(|f| unsafe { f(self.ctx) != 0 })
    }
    fn take_publish_dirty(&mut self) -> bool {
        // SAFETY: `self.ctx` is owned by this bridge.
        self.vtable.take_publish_dirty.is_some_and(|f| unsafe { f(self.ctx) != 0 })
    }
    fn collect_publish_overrides(&mut self, out: &mut PublishOverrideSink<'_>) {
        if let Some(f) = self.vtable.collect_publish_overrides {
            // SAFETY: `out` lives for the entire synchronous collect call.
            unsafe { f(self.ctx, (&raw mut *out).cast::<c_void>(), fwd_override, fwd_resource, fwd_settled) };
        }
    }
    fn collect_compositor_animations(&mut self, out: &mut CompositorAnimSink<'_>) {
        if let Some(f) = self.vtable.collect_compositor_animations {
            // SAFETY: `out` lives for the entire synchronous collect call.
            unsafe { f(self.ctx, (&raw mut *out).cast::<c_void>(), fwd_anim) };
        }
    }
    fn on_scene_reset(&mut self) {
        // SAFETY: `self.ctx` is owned by this bridge.
        if let Some(f) = self.vtable.on_scene_reset { unsafe { f(self.ctx) }; }
    }
    fn on_clock(&mut self, now_ms: u64) {
        // SAFETY: `self.ctx` is owned by this bridge.
        if let Some(f) = self.vtable.on_clock { unsafe { f(self.ctx, now_ms) }; }
    }
    fn bind_waker(&mut self, waker: TickHookWaker) {
        let Some(f) = self.vtable.bind_waker else { return };
        let boxed = Box::new(waker);
        let ptr = (&raw const *boxed).cast_mut().cast::<c_void>();
        // SAFETY: `boxed` stays pinned inside `self.waker_box` until after `destroy(ctx)`.
        unsafe { f(self.ctx, fwd_waker, ptr) };
        self.waker_box = Some(boxed);
    }
}

impl NvApp for OtaGuestNvApp {
    fn create(_surface_id: SurfaceId) -> Self {
        let guest = {
            let mut guard = active_ota_blueprint().lock().unwrap_or_else(|e| e.into_inner());
            guard.as_mut().and_then(|bp| {
                bp.prebuilt.take().or_else(|| WasmGuestApp::load(&bp.wasm_bytes, bp.config.clone()).ok())
            })
        };
        Self { guest, snapshot_buf: Vec::new(), waker_slot: Arc::new(Mutex::new(None)), wake_installed: false, last_dpr: 0.0 }
    }

    fn render(&mut self, frame_id: FrameId) -> &[u8] {
        let Some(g) = self.live_mut() else { return &[] };
        let has_wire = matches!(g.render_frame(frame_id), AppFrame::Wire(_));
        if g.is_trapped() || !has_wire { &[] } else { g.last_render_wire() }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.live_mut().is_some_and(|g| g.dispatch_events(events) && !g.is_trapped())
    }

    fn take_close_request(&mut self) -> bool {
        self.live_mut().is_some_and(|g| g.take_close_request())
    }

    fn take_key_outcome(&mut self) -> KeyOutcome {
        self.live_mut().map_or(KeyOutcome::Consumed, |g| g.take_key_outcome())
    }

    fn take_default_prevented(&mut self) -> bool {
        self.live_mut().is_some_and(|g| g.take_default_prevented())
    }

    fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
        if let Some(g) = self.live_mut() { g.drain_pointer_capture_requests(sink); }
    }

    fn tick(&mut self, now_ms: u64) -> bool {
        self.live_mut().is_some_and(|g| g.tick(now_ms) && !g.is_trapped())
    }

    fn tick_demand(&self, now_ms: u64) -> TickDemand {
        self.live().map_or(TickDemand::Idle, |g| g.tick_demand(now_ms))
    }

    fn install_tick_hooks(&mut self, hooks: &mut TickHookRegistrar<'_>) {
        let Some(g) = self.live_mut() else { return };
        let mut collected: Vec<RawTickHookBridge> = Vec::new();
        let reg = NvTickHookRegistrar { ctx: (&raw mut collected).cast::<c_void>(), add: collect_raw_tick_hook };
        g.install_tick_hooks(&reg);
        for bridge in collected { let _ = hooks.add(Box::new(bridge)); }
    }

    fn poll_work(&mut self, waker: &core::task::Waker) -> bool {
        let Some(ref mut g) = self.guest else { return false };
        if g.is_trapped() { return false; }
        *self.waker_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(waker.clone());
        let mut had_pending = false;
        if !self.wake_installed {
            let bridge = Arc::new(WakeBridge::new());
            let slot = Arc::clone(&self.waker_slot);
            bridge.set_sink(Arc::new(move || {
                if let Some(ref w) = *slot.lock().unwrap_or_else(|e| e.into_inner()) { w.wake_by_ref(); }
            }));
            had_pending = g.install_wake_bridge(bridge);
            self.wake_installed = true;
        }
        let dirty = g.poll_async_work();
        !g.is_trapped() && (dirty || had_pending)
    }

    fn notify_memory_pressure(&mut self, level: MemoryPressureLevel) {
        if let Some(g) = self.live_mut() { g.notify_memory_pressure(level); }
    }

    fn set_host_text_measurer(&mut self, measurer: Option<HostTextMeasurer>) {
        if let Some(g) = self.live_mut() { g.set_host_text_measurer(measurer); }
    }

    fn measure(&mut self, constraints: NvSizeConstraints) -> NvIntrinsicSize {
        if let Some(g) = self.live_mut() && let Some(m) = g.measure_surface(constraints, 0) {
            return NvIntrinsicSize { width: m.width, height: m.height };
        }
        nativeview_engine::default_measure_constraints(constraints)
    }

    fn hit_test(&mut self, _x: f32, _y: f32, _pointer_phase: u8) -> NvGestureDisposition {
        NvGestureDisposition::PassThrough
    }

    fn set_props(&mut self, props: NvPropsRef<'_>) -> bool {
        self.live_mut().is_some_and(|g| matches!(g.set_props(props), Ok(true)) && !g.is_trapped())
    }

    fn drain_emitted_events(&mut self) -> ValidatedEvents<'_> {
        self.live_mut().and_then(|g| g.drain_emitted_events().ok()).unwrap_or(ValidatedEvents::EMPTY)
    }

    fn apply_hot_patch(&mut self, patch: &HotPatchMsg) -> bool {
        self.live_mut().is_some_and(|g| matches!(g.apply_hot_patch(patch), Ok(true)) && !g.is_trapped())
    }

    fn snapshot_state(&mut self) -> &[u8] {
        self.snapshot_buf.clear();
        if let Some(ref mut g) = self.guest && !g.is_trapped() && let Ok(snap) = g.snapshot_state() {
            self.snapshot_buf.extend_from_slice(snap);
        }
        &self.snapshot_buf
    }

    fn restore_state(&mut self, state: &[u8]) {
        if !state.is_empty() && let Some(g) = self.live_mut() { let _ = g.restore_state(state); }
    }

    fn inspect(&self, _query: &[u8]) -> Vec<u8> { Vec::new() }

    fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        if let Some(ref mut g) = self.guest { g.bind_host(callbacks); }
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        self.live_mut().is_some_and(|g| g.dispatch_host_events(batch) && !g.is_trapped())
    }

    fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) {
        if let Some(ref mut g) = self.guest { g.bind_direct_host(env); }
    }

    fn dispatch_direct_completion(&mut self, local_req_id: u64, status: i32, payload: &[u8]) -> bool {
        self.live_mut().is_some_and(|g| g.dispatch_direct_completion(local_req_id, status, payload) && !g.is_trapped())
    }

    fn dispatch_direct_event(&mut self, service_id: HostServiceId, event_id: u32, flags: u32, payload: &[u8]) -> bool {
        self.live_mut().is_some_and(|g| g.dispatch_direct_event(service_id, event_id, flags, payload) && !g.is_trapped())
    }

    fn set_color_scheme(&mut self, scheme: ColorScheme) -> bool {
        self.live_mut().is_some_and(|g| g.set_color_scheme(scheme) && !g.is_trapped())
    }

    fn set_scale_factor(&mut self, dpr: f32) -> bool {
        if !dpr.is_finite() || dpr <= 0.0 || (dpr - self.last_dpr).abs() < f32::EPSILON { return false; }
        self.last_dpr = dpr;
        let entry = [NvMapEntry { key: NvStrSlice::from_str("dpr"), value: NvValue::f64(f64::from(dpr)) }];
        // SAFETY: Stack-owned `entry` borrows static `"dpr"` and inline `f64` for this call.
        let props = unsafe { NvPropsRef::from_slice(&entry) };
        self.live_mut().is_some_and(|g| matches!(g.set_props(props), Ok(true)) && !g.is_trapped())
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

        if let Some(assets) = assets_dir && !assets.as_os_str().is_empty() {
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
            return Err(UpdaterError::StateError("OTA WASM guest trapped during startup".into()));
        }
        guest.prime_initial_frame(None);
        if guest.is_trapped() {
            return Err(UpdaterError::StateError("OTA WASM guest trapped during initial frame priming".into()));
        }

        let mut guard = active_ota_blueprint().lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(ActiveOtaGuestBlueprint {
            wasm_bytes, config, prebuilt: Some(guest), release_tag: release_tag.to_owned(),
        });
        Ok(nv_ota_guest_get_interface)
    }

    /// Returns the active OTA release tag currently loaded in the bridge, if any.
    #[must_use]
    pub fn active_release_tag() -> Option<String> {
        active_ota_blueprint().lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|bp| bp.release_tag.clone())
    }

    /// Clears any cached OTA guest blueprint (useful for isolated tests).
    pub fn clear() {
        *active_ota_blueprint().lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// C ABI entry point invoked by native C++/ObjC++ host shells (`nv::updater::load_ota_app_interface`)
/// to revalidate `app.wasm` against `expected_wasm_sha256` (and `assets.nvmanifest` against
/// `expected_assets_manifest_sha256`), instantiate a real [`WasmGuestApp`], and return an
/// `NvGetInterfaceFn`.
///
/// # Safety
/// All non-empty input byte slices must point to valid readable UTF-8 memory for the call duration.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn nv_ota_guest_open_interface(
    wasm_path_ptr: *const u8, wasm_path_len: usize,
    assets_dir_ptr: *const u8, assets_dir_len: usize,
    release_tag_ptr: *const u8, release_tag_len: usize,
    expected_wasm_sha256_ptr: *const u8, expected_wasm_sha256_len: usize,
    expected_assets_manifest_sha256_ptr: *const u8, expected_assets_manifest_sha256_len: usize,
) -> Option<NvOtaGetInterfaceFn> {
    // SAFETY: Caller upholds C-ABI UTF-8 slice contracts for all five inputs.
    let Ok(wasm_path) = (unsafe { read_utf8_slice(wasm_path_ptr, wasm_path_len) }) else { return None };
    if wasm_path.is_empty() { return None; }
    // SAFETY: Caller upholds C-ABI UTF-8 slice contract.
    let Ok(assets_dir) = (unsafe { read_utf8_slice(assets_dir_ptr, assets_dir_len) }) else { return None };
    // SAFETY: Caller upholds C-ABI UTF-8 slice contract.
    let Ok(release_tag) = (unsafe { read_utf8_slice(release_tag_ptr, release_tag_len) }) else { return None };
    // SAFETY: Caller upholds C-ABI UTF-8 slice contract.
    let Ok(expected_wasm_sha) = (unsafe { read_utf8_slice(expected_wasm_sha256_ptr, expected_wasm_sha256_len) }) else { return None };
    if expected_wasm_sha.is_empty() { return None; }
    // SAFETY: Caller upholds C-ABI UTF-8 slice contract.
    let Ok(expected_assets_sha) = (unsafe { read_utf8_slice(expected_assets_manifest_sha256_ptr, expected_assets_manifest_sha256_len) }) else { return None };
    let assets_opt = (!assets_dir.is_empty()).then(|| PathBuf::from(assets_dir));
    let assets_sha_opt = (!expected_assets_sha.is_empty()).then_some(expected_assets_sha);
    let default_cfg = WasmGuestConfig::for_ota(SurfaceId::new(1, 0), Arc::new(PermissionStore::in_memory()));
    OtaAppInterfaceBridge::open(
        Path::new(wasm_path), assets_opt.as_deref(), release_tag, expected_wasm_sha, assets_sha_opt, default_cfg,
    ).ok()
}

unsafe fn read_utf8_slice<'a>(ptr: *const u8, len: usize) -> Result<&'a str, ()> {
    if len == 0 { return Ok(""); }
    if ptr.is_null() { return Err(()); }
    // SAFETY: Non-null caller pointer readable for `len` bytes.
    core::str::from_utf8(unsafe { slice::from_raw_parts(ptr, len) }).map_err(|_| ())
}

fn dir_has_any_file(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else { return false };
    entries.flatten().any(|e| { let p = e.path(); if p.is_dir() { dir_has_any_file(&p) } else { true } })
}
