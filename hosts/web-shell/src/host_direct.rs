//! Lightweight `nve-abi`-only Direct-First Hybrid FFI host environment (`NVE_IFACE_DIRECT_HOST = 6`)
//! for `hosts/web-shell` (zero `nve-runtime` / `nve-layout` dependency so WASM bundles stay lean).
//!
//! Owns the 6 browser capability ops tables (`camera`, `clipboard`, `system-env`, `linking`,
//! `haptics`, `desktop-menu`)
//! scoped to a [`crate::host_services::WebHostServices`] instance and routes async completions and
//! retained push events through generation/handle-safe tables (`WEB_DIRECT_TARGETS` +
//! `WEB_ASYNC_SLOTS`) so neither `env_ctx` nor `sink_ctx` is ever dereferenced as a raw pointer.

use core::ffi::c_void;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use nve_abi::{
    get_direct_host_ops, sink_bytes, DirectOpsHeader, HostServiceId, InterfaceId,
    NveDirectCancelFn, NveDirectEventSink, NveDirectHostEnv, NveModStatus, OwnedHostOps,
    SurfaceId, SurfaceToken, NVE_DIRECT_ABI_VERSION, NVE_DIRECT_EVENT_FLAG_RETAINED,
};
use nve_camera::{box_camera_host_ops, NveModCameraHostOps};
use nve_camera_web::WebCamera;
use nve_clipboard::{box_clipboard_host_ops, NveModClipboardHostOps};
use nve_clipboard_web::WebClipboard;
use nve_desktop_menu::{box_desktop_menu_backend_host_ops, NveModDesktopMenuHostOps};
use nve_desktop_menu_web::WebDesktopMenu;
use nve_haptics::{box_haptics_backend_host_ops, NveModHapticsHostOps};
use nve_haptics_web::WebHaptics;
use nve_linking::{box_linking_backend_host_ops, NveModLinkingHostOps};
use nve_linking_web::WebLinking;
use nve_system_env::{box_system_env_backend_host_ops, NveModSystemEnvHostOps};
use nve_system_env_web::WebSystemEnv;

const MAX_QUEUED_EVENTS: usize = 1024;
const MAX_QUEUED_COMPLETIONS: usize = 4096;

static NEXT_TARGET_ID: AtomicUsize = AtomicUsize::new(1);
static NEXT_ASYNC_REQ_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_SURFACE_GEN: AtomicU32 = AtomicU32::new(1);

pub(crate) fn next_web_surface_gen() -> u32 {
    loop {
        let g = NEXT_SURFACE_GEN.fetch_add(1, Ordering::Relaxed);
        if g != 0 { return g; }
    }
}

fn next_target_id() -> usize {
    loop {
        let id = NEXT_TARGET_ID.fetch_add(1, Ordering::Relaxed);
        if id != 0 { return id; }
    }
}

fn next_async_req_id() -> u64 {
    loop {
        let id = NEXT_ASYNC_REQ_ID.fetch_add(1, Ordering::Relaxed);
        if id != 0 { return id; }
    }
}

/// One queued direct async completion ready to dispatch to the bound app's `LocalAsyncTable`.
#[derive(Debug, Clone)]
pub(crate) struct WebDirectCompletion {
    pub(crate) local_req_id: u64,
    pub(crate) status: i32,
    pub(crate) payload: Vec<u8>,
}

/// One queued direct push event ready to dispatch via `NveApp::dispatch_direct_event`.
#[derive(Debug, Clone)]
pub(crate) struct WebDirectEvent {
    pub(crate) service_id: HostServiceId,
    pub(crate) event_id: u32,
    pub(crate) flags: u32,
    pub(crate) payload: Vec<u8>,
}

struct WebAsyncSlot {
    target_id: usize,
    surface: SurfaceToken,
    local_req_id: u64,
    cancel_fn: Option<NveDirectCancelFn>,
    cancel_ctx: *mut c_void,
}

// SAFETY: `cancel_ctx` is a host-synchronized `OwnedHostOps` context kept alive by `WebDirectOps`
// until after `cancel_pending()` drains all slots for `target_id`.
unsafe impl Send for WebAsyncSlot {}

fn targets_map() -> &'static Mutex<HashMap<usize, Weak<WebDirectState>>> {
    static MAP: OnceLock<Mutex<HashMap<usize, Weak<WebDirectState>>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn async_slots_map() -> &'static Mutex<HashMap<u64, WebAsyncSlot>> {
    static MAP: OnceLock<Mutex<HashMap<u64, WebAsyncSlot>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lookup_target(target_id: usize) -> Option<Arc<WebDirectState>> {
    if target_id == 0 {
        return None;
    }
    let guard = targets_map().lock().unwrap_or_else(|e| e.into_inner());
    guard.get(&target_id).and_then(Weak::upgrade)
}

/// Surface-scoped owned Direct-FFI ops tables (`NveMod<Name>HostOps`) for web capabilities.
struct WebDirectOps {
    camera: OwnedHostOps<NveModCameraHostOps>,
    clipboard: OwnedHostOps<NveModClipboardHostOps>,
    system_env: OwnedHostOps<NveModSystemEnvHostOps>,
    linking: OwnedHostOps<NveModLinkingHostOps>,
    haptics: OwnedHostOps<NveModHapticsHostOps>,
    desktop_menu: OwnedHostOps<NveModDesktopMenuHostOps>,
}

#[inline]
fn match_ops<T>(ops: &OwnedHostOps<T>, id: InterfaceId, hash: u64) -> Option<*const c_void> {
    (ops.interface_id() == id && ops.schema_hash() == hash).then(|| ops.as_ptr().cast::<c_void>())
}

impl WebDirectOps {
    fn new(
        camera: Arc<WebCamera>,
        clipboard: Arc<WebClipboard>,
        system_env: Arc<WebSystemEnv>,
        linking: Arc<WebLinking>,
        haptics: Arc<WebHaptics>,
        desktop_menu: Arc<WebDesktopMenu>,
    ) -> Self {
        Self {
            camera: box_camera_host_ops(camera),
            clipboard: box_clipboard_host_ops(clipboard),
            system_env: box_system_env_backend_host_ops(system_env),
            linking: box_linking_backend_host_ops(linking),
            haptics: box_haptics_backend_host_ops(haptics),
            desktop_menu: box_desktop_menu_backend_host_ops(desktop_menu),
        }
    }

    fn resolve(&self, id: InterfaceId, hash: u64, expected_size: usize) -> *const c_void {
        let Some(candidate) = match_ops(&self.camera, id, hash)
            .or_else(|| match_ops(&self.clipboard, id, hash))
            .or_else(|| match_ops(&self.system_env, id, hash))
            .or_else(|| match_ops(&self.linking, id, hash))
            .or_else(|| match_ops(&self.haptics, id, hash))
            .or_else(|| match_ops(&self.desktop_menu, id, hash))
        else {
            return get_direct_host_ops(core::ptr::null_mut(), id, hash, expected_size);
        };
        // SAFETY: `candidate` points to an `OwnedHostOps` table owned by `self`.
        if unsafe { DirectOpsHeader::validate_prefix(candidate, id, hash, expected_size) } {
            candidate
        } else {
            core::ptr::null()
        }
    }

    fn notify_surface_teardown(&self, surface: SurfaceToken) {
        self.camera.notify_surface_teardown(surface);
        self.clipboard.notify_surface_teardown(surface);
        self.system_env.notify_surface_teardown(surface);
        self.linking.notify_surface_teardown(surface);
        self.haptics.notify_surface_teardown(surface);
        self.desktop_menu.notify_surface_teardown(surface);
    }
}

struct WebDirectQueues {
    completions: VecDeque<WebDirectCompletion>,
    events: VecDeque<WebDirectEvent>,
    on_ready: Option<Arc<dyn Fn() + Send + Sync>>,
}

/// Pinned Direct-FFI state for one [`crate::host_services::WebHostServices`] instance.
pub(crate) struct WebDirectState {
    target_id: usize,
    surface: SurfaceToken,
    active: AtomicBool,
    teardown_notified: AtomicBool,
    ops: WebDirectOps,
    queues: Mutex<WebDirectQueues>,
}

impl WebDirectState {
    pub(crate) fn new(
        surface: SurfaceToken,
        camera: Arc<WebCamera>,
        clipboard: Arc<WebClipboard>,
        system_env: Arc<WebSystemEnv>,
        linking: Arc<WebLinking>,
        haptics: Arc<WebHaptics>,
        desktop_menu: Arc<WebDesktopMenu>,
    ) -> Arc<Self> {
        let target_id = next_target_id();
        let canon = surface.canonicalize();
        let surface = if canon.is_null() { SurfaceToken::new(SurfaceId::ROOT, next_web_surface_gen()) } else { canon };
        let state = Arc::new(Self {
            target_id,
            surface,
            active: AtomicBool::new(true),
            teardown_notified: AtomicBool::new(false),
            ops: WebDirectOps::new(camera, clipboard, system_env, linking, haptics, desktop_menu),
            queues: Mutex::new(WebDirectQueues {
                completions: VecDeque::with_capacity(16),
                events: VecDeque::with_capacity(16),
                on_ready: None,
            }),
        });
        targets_map().lock().unwrap_or_else(|e| e.into_inner()).insert(target_id, Arc::downgrade(&state));
        state
    }

    pub(crate) fn direct_env(&self) -> NveDirectHostEnv {
        NveDirectHostEnv {
            abi_version: NVE_DIRECT_ABI_VERSION,
            struct_size: core::mem::size_of::<NveDirectHostEnv>() as u32,
            surface: self.surface,
            env_ctx: self.target_id as *mut c_void,
            get_host_ops: Some(web_direct_get_host_ops),
            alloc_async_slot: Some(web_direct_alloc_async_slot),
            cancel_async_slot: Some(web_direct_cancel_async_slot),
            async_done: Some(web_direct_async_done),
            wake: Some(web_direct_wake),
        }
    }

    pub(crate) fn event_sink(&self) -> NveDirectEventSink {
        NveDirectEventSink {
            sink_ctx: self.target_id as *mut c_void,
            emit_fn: Some(web_direct_event_emit),
        }
    }

    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn set_on_ready(&self, cb: Option<Arc<dyn Fn() + Send + Sync>>) {
        let mut guard = self.queues.lock().unwrap_or_else(|e| e.into_inner());
        guard.on_ready = cb;
    }

    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn has_queued(&self) -> bool {
        let guard = self.queues.lock().unwrap_or_else(|e| e.into_inner());
        !guard.completions.is_empty() || !guard.events.is_empty()
    }

    #[cfg(any(all(target_arch = "wasm32", feature = "dev"), test))]
    pub(crate) fn in_flight_count(&self) -> usize {
        let guard = async_slots_map().lock().unwrap_or_else(|e| e.into_inner());
        guard.values().filter(|slot| slot.target_id == self.target_id).count()
    }

    pub(crate) fn drain_into(
        &self,
        completions_out: &mut Vec<WebDirectCompletion>,
        events_out: &mut Vec<WebDirectEvent>,
    ) -> usize {
        let mut guard = self.queues.lock().unwrap_or_else(|e| e.into_inner());
        let before = completions_out.len() + events_out.len();
        completions_out.extend(guard.completions.drain(..));
        events_out.extend(guard.events.drain(..));
        (completions_out.len() + events_out.len()) - before
    }

    /// Cancels every in-flight async call owned by this [`WebDirectState`], invoking host
    /// cancellation callbacks strictly outside all locks.
    pub(crate) fn cancel_pending(&self) -> usize {
        let cancelled_slots: Vec<(u64, WebAsyncSlot)> = {
            let mut map = async_slots_map().lock().unwrap_or_else(|e| e.into_inner());
            let ids: Vec<u64> = map
                .iter()
                .filter_map(|(&id, slot)| (slot.target_id == self.target_id).then_some(id))
                .collect();
            let mut drained = Vec::with_capacity(ids.len());
            for id in ids {
                if let Some(slot) = map.remove(&id) {
                    drained.push((id, slot));
                }
            }
            drained
        };
        let count = cancelled_slots.len();
        for (req_id, slot) in cancelled_slots {
            if let Some(cancel) = slot.cancel_fn {
                // SAFETY: `cancel` and `cancel_ctx` belong to an `OwnedHostOps` owned by `self.ops`,
                // which stays alive for the entire duration of `&self`.
                unsafe { cancel(slot.cancel_ctx, slot.surface, req_id) };
            }
        }
        count
    }

    /// Invokes every registered `surface_scoped = true` ops teardown callback at most once.
    pub(crate) fn notify_surface_teardown(&self) {
        if !self.teardown_notified.swap(true, Ordering::AcqRel) {
            self.ops.notify_surface_teardown(self.surface);
        }
    }

    fn push_completion(&self, item: WebDirectCompletion) {
        let wake = {
            let mut guard = self.queues.lock().unwrap_or_else(|e| e.into_inner());
            if guard.completions.len() >= MAX_QUEUED_COMPLETIONS {
                let _ = guard.completions.pop_front();
            }
            guard.completions.push_back(item);
            guard.on_ready.clone()
        };
        if let Some(cb) = wake {
            cb();
        }
    }

    fn push_event(&self, item: WebDirectEvent) {
        let wake = {
            let mut guard = self.queues.lock().unwrap_or_else(|e| e.into_inner());
            let retained = (item.flags & NVE_DIRECT_EVENT_FLAG_RETAINED) != 0;
            if retained
                && let Some(existing) = guard
                    .events
                    .iter_mut()
                    .rev()
                    .find(|ev| {
                        (ev.flags & NVE_DIRECT_EVENT_FLAG_RETAINED) != 0
                            && ev.service_id == item.service_id
                            && ev.event_id == item.event_id
                    })
            {
                existing.flags = item.flags;
                existing.payload = item.payload;
            } else {
                if guard.events.len() >= MAX_QUEUED_EVENTS {
                    if let Some(idx) = guard
                        .events
                        .iter()
                        .position(|ev| (ev.flags & NVE_DIRECT_EVENT_FLAG_RETAINED) == 0)
                    {
                        let _ = guard.events.remove(idx);
                    } else {
                        let _ = guard.events.pop_front();
                    }
                }
                guard.events.push_back(item);
            }
            guard.on_ready.clone()
        };
        if let Some(cb) = wake {
            cb();
        }
    }

    fn trigger_wake(&self) {
        let wake = self.queues.lock().unwrap_or_else(|e| e.into_inner()).on_ready.clone();
        if let Some(cb) = wake { cb(); }
    }
}

impl Drop for WebDirectState {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        targets_map().lock().unwrap_or_else(|e| e.into_inner()).remove(&self.target_id);
        let _ = self.cancel_pending();
        self.notify_surface_teardown();
    }
}

unsafe extern "C" fn web_direct_get_host_ops(
    env_ctx: *mut c_void,
    interface_id: InterfaceId,
    schema_hash: u64,
    expected_size: usize,
) -> *const c_void {
    let Some(state) = lookup_target(env_ctx as usize) else {
        return core::ptr::null();
    };
    if !state.active.load(Ordering::Acquire) {
        return core::ptr::null();
    }
    state.ops.resolve(interface_id, schema_hash, expected_size)
}

unsafe extern "C" fn web_direct_alloc_async_slot(
    env_ctx: *mut c_void,
    surface: SurfaceToken,
    local_req_id: u64,
    cancel_fn: Option<NveDirectCancelFn>,
    cancel_ctx: *mut c_void,
) -> u64 {
    let target_id = env_ctx as usize;
    let Some(state) = lookup_target(target_id) else {
        return 0;
    };
    if !state.active.load(Ordering::Acquire) {
        return 0;
    }
    let req_id = next_async_req_id();
    let slot = WebAsyncSlot { target_id, surface: surface.canonicalize(), local_req_id, cancel_fn, cancel_ctx };
    async_slots_map().lock().unwrap_or_else(|e| e.into_inner()).insert(req_id, slot);
    req_id
}

unsafe extern "C" fn web_direct_cancel_async_slot(env_ctx: *mut c_void, request_id: u64) -> i32 {
    let target_id = env_ctx as usize;
    // Pin `WebDirectState` (and `self.ops`) before invoking `cancel_fn`; if the target has
    // already been dropped, bail out so `slot.cancel_ctx` is never dereferenced after free.
    let Some(_keep_alive) = lookup_target(target_id) else { return NveModStatus::NotFound.as_i32(); };
    let removed = {
        let mut map = async_slots_map().lock().unwrap_or_else(|e| e.into_inner());
        if map.get(&request_id).is_some_and(|slot| slot.target_id == target_id) { map.remove(&request_id) } else { None }
    };
    let Some(slot) = removed else { return NveModStatus::NotFound.as_i32(); };
    if let Some(cancel) = slot.cancel_fn {
        // SAFETY: `cancel` / `cancel_ctx` remain valid while `_keep_alive` holds `WebDirectOps`.
        unsafe { cancel(slot.cancel_ctx, slot.surface, request_id) };
    }
    NveModStatus::Ok.as_i32()
}

unsafe extern "C" fn web_direct_async_done(
    _user_ctx: *mut c_void,
    request_id: u64,
    status: i32,
    ptr: *const u8,
    len: usize,
) {
    let Some(slot) = async_slots_map().lock().unwrap_or_else(|e| e.into_inner()).remove(&request_id) else { return; };
    let Some(state) = lookup_target(slot.target_id) else { return; };
    if !state.active.load(Ordering::Acquire) { return; }
    // SAFETY: Direct-FFI callee guarantees `(ptr, len)` is valid for reads during this call.
    let (status, payload) = match unsafe { sink_bytes(ptr, len) } {
        Some(bytes) => (status, bytes.to_vec()),
        None => (NveModStatus::Codec.as_i32(), Vec::new()),
    };
    state.push_completion(WebDirectCompletion { local_req_id: slot.local_req_id, status, payload });
}

unsafe extern "C" fn web_direct_wake(env_ctx: *mut c_void) {
    if let Some(state) = lookup_target(env_ctx as usize)
        && state.active.load(Ordering::Acquire)
    {
        state.trigger_wake();
    }
}

unsafe extern "C" fn web_direct_event_emit(
    sink_ctx: *mut c_void,
    target: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    let Some(state) = lookup_target(sink_ctx as usize) else {
        return NveModStatus::NotFound.as_i32();
    };
    if !state.active.load(Ordering::Acquire) {
        return NveModStatus::Cancelled.as_i32();
    }
    let target = target.canonicalize();
    if !target.is_null() && target != state.surface {
        return NveModStatus::NotFound.as_i32();
    }
    // SAFETY: Direct-FFI caller guarantees `(ptr, len)` is readable for the call duration.
    let Some(bytes) = (unsafe { sink_bytes(ptr, len) }) else {
        return NveModStatus::Codec.as_i32();
    };
    state.push_event(WebDirectEvent { service_id, event_id, flags, payload: bytes.to_vec() });
    NveModStatus::Ok.as_i32()
}
