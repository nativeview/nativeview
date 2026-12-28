//! Reload-safe Direct-First Hybrid FFI runtime plumbing (`DirectAsyncSlab`, `DirectEventHub`,
//! `DirectSurfaceBinding`, process-unique `SurfaceToken` minting, and non-reloaded C runtime symbols).

pub mod async_slab;
mod attach;
pub mod event_hub;
pub mod small_bytes;
pub mod surface_queue;
pub mod wire_dispatch;

use core::ffi::c_void;
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    sink_bytes, BytesSinkError, DirectHostRegistry, DirectWireBridgeRegistry, HostOpsKeepAlive,
    HostServiceId, InterfaceId, NvDirectCancelFn, NvDirectEventSink, NvDirectHostEnv,
    NvDirectWireBridgeFn, NvModStatus, SurfaceToken, NV_DIRECT_ABI_VERSION,
};

use crate::app::RuntimeApp;
use crate::builder::RuntimeError;
use crate::host_router::{unbind_and_drop_app, OwnerBindingHandle, RuntimeHostRouter};
use crate::surface::SurfaceRuntime;
use crate::wake::WakeBridge;

pub use async_slab::DirectAsyncSlab;
pub use event_hub::{DirectDrainScratch, DirectEventHub, DirectSurfaceQueue};
pub use small_bytes::SmallBytes;
pub use wire_dispatch::{
    DirectCallId, DirectCallPolicy, DirectCallTag, DirectWireDispatchConfig, DirectWireDispatcher,
    DirectWireSink, DEFAULT_MAX_IN_FLIGHT,
};

/// Process-global monotonic generator for `SurfaceToken::reload_gen` so multiple `SurfaceRuntime`s
/// sharing default `SurfaceId::ROOT` never collide in `DirectEventHub` or `DirectAsyncSlab`.
static NEXT_GLOBAL_RELOAD_GEN: AtomicU64 = AtomicU64::new(1);

/// Mints a process-unique non-zero `reload_gen: u32` for a surface attachment or hot reload.
#[must_use]
#[inline]
pub fn next_global_reload_gen() -> u32 {
    loop {
        let g = NEXT_GLOBAL_RELOAD_GEN.fetch_add(1, Ordering::Relaxed) as u32;
        if g != 0 {
            return g;
        }
    }
}

/// Heap-pinned non-reloaded context passed as `NvDirectHostEnv::env_ctx` to an attached app.
///
/// Deactivated BEFORE the app is unbound/dropped, and freed strictly AFTER `old_app` has been
/// dropped (so `old_app` can never observe a dangling `env_ctx` or host ops lease even inside `destroy`).
struct DirectEnvState {
    token: SurfaceToken,
    queue: Arc<DirectSurfaceQueue>,
    wake: Arc<WakeBridge>,
    event_hub: Arc<DirectEventHub>,
    active: AtomicBool,
    /// Refcounted leases pinning every `NvMod<Name>HostOps` table resolved by this app via
    /// `get_host_ops`, released strictly after `old_app` has been destroyed.
    leases: Mutex<Vec<(*const c_void, HostOpsKeepAlive)>>,
}

// SAFETY: Raw `*const c_void` keys in `leases` are pointer-identity keys paired with `HostOpsKeepAlive`.
unsafe impl Send for DirectEnvState {}
// SAFETY: `leases` is synchronized by `Mutex` and all other fields are `Sync`.
unsafe impl Sync for DirectEnvState {}

/// Per-attached-app direct-FFI binding owned by `RuntimeInner` (and reusable by Rust shells).
pub struct DirectSurfaceBinding {
    state: Box<DirectEnvState>,
}

impl DirectSurfaceBinding {
    /// Creates a new binding, registers `token` in `DirectAsyncSlab`, and atomically registers +
    /// seeds retained snapshots in `DirectEventHub`. Returns `(binding, seeded_retained_count)`.
    pub fn new(token: SurfaceToken, wake: Arc<WakeBridge>) -> (Self, usize) {
        Self::new_with_hub(token, wake, Arc::clone(DirectEventHub::global_arc()))
    }

    /// Creates a new binding registered against an explicit [`DirectEventHub`].
    pub fn new_with_hub(
        token: SurfaceToken,
        wake: Arc<WakeBridge>,
        event_hub: Arc<DirectEventHub>,
    ) -> (Self, usize) {
        let token = token.canonicalize();
        let queue = Arc::new(DirectSurfaceQueue::new(Arc::clone(&wake)));
        let _ = DirectAsyncSlab::global().register_surface(token);
        let seeded = event_hub.register_surface_and_seed_retained(token, Arc::clone(&queue));
        let binding = Self {
            state: Box::new(DirectEnvState {
                token,
                queue,
                wake,
                event_hub,
                active: AtomicBool::new(true),
                leases: Mutex::new(Vec::new()),
            }),
        };
        (binding, seeded)
    }

    /// Returns the generation-stamped [`SurfaceToken`] identifying this direct binding.
    #[inline]
    pub fn token(&self) -> SurfaceToken {
        self.state.token
    }

    /// Borrows the bounded per-surface [`DirectSurfaceQueue`].
    #[inline]
    pub fn queue(&self) -> &DirectSurfaceQueue {
        &self.state.queue
    }

    /// Returns the C ABI [`NvDirectHostEnv`] vtable bound to this surface generation.
    #[inline]
    pub fn env(&self) -> NvDirectHostEnv {
        let env_ctx = (&*self.state as *const DirectEnvState)
            .cast_mut()
            .cast::<c_void>();
        NvDirectHostEnv {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: size_of::<NvDirectHostEnv>() as u32,
            surface: self.state.token,
            env_ctx,
            get_host_ops: Some(direct_env_get_host_ops),
            alloc_async_slot: Some(direct_env_alloc_async),
            cancel_async_slot: Some(direct_env_cancel_async),
            async_done: Some(nv_runtime_direct_async_done),
            wake: Some(direct_env_wake),
        }
    }

    /// Step 3 of the 6-step reload / teardown contract:
    /// deactivate `env_ctx`, unregister `token` from `DirectEventHub`, invalidate all in-flight
    /// async slots for `token` (invoking host `cancel_fn` strictly outside slab locks while
    /// holding host-ops leases), notify all registered `surface_scoped = true` host modules,
    /// and drop queued stale completions/events — all BEFORE `old_app` is destroyed or `dlclose`d.
    /// Leases in `state.leases` stay alive until `Drop` (AFTER `old_app` drops).
    pub fn deactivate_and_invalidate(&self) {
        if self.state.active.swap(false, Ordering::AcqRel) {
            let token = self.state.token;
            let _ = self.state.event_hub.unregister_surface(token);
            let _ = DirectAsyncSlab::global().invalidate_surface(token);
            DirectHostRegistry::global().notify_surface_teardown(token);
            self.state.queue.clear();
        }
    }
}

impl Drop for DirectSurfaceBinding {
    fn drop(&mut self) {
        self.deactivate_and_invalidate();
    }
}

/// Reusable headless Direct-FFI pump combining a reload-safe [`DirectSurfaceBinding`] with a
/// reusable [`DirectDrainScratch`] so tests and desktop showcases can drive async Direct-FFI
/// completions and push events into any [`RuntimeApp`] without duplicating queue-drain boilerplate.
pub struct DirectHostPump {
    binding: DirectSurfaceBinding,
    scratch: DirectDrainScratch,
}

impl Default for DirectHostPump {
    fn default() -> Self {
        Self::new()
    }
}

impl DirectHostPump {
    /// Creates a pump bound to `SurfaceId::ROOT` with a fresh process-unique reload generation.
    #[must_use]
    pub fn new() -> Self {
        Self::for_surface(nativeview_abi::SurfaceId::ROOT)
    }

    /// Creates a pump bound to `surface` with a fresh process-unique reload generation.
    #[must_use]
    pub fn for_surface(surface: nativeview_abi::SurfaceId) -> Self {
        let token = SurfaceToken::new(surface, next_global_reload_gen());
        let (binding, _) = DirectSurfaceBinding::new(token, Arc::new(WakeBridge::new()));
        Self { binding, scratch: DirectDrainScratch::default() }
    }

    /// Returns the C ABI [`NvDirectHostEnv`] wired to the process global ops table and async slab.
    #[must_use]
    #[inline]
    pub fn env(&self) -> NvDirectHostEnv {
        self.binding.env()
    }

    /// Drains up to 8 bounded rounds of Direct-FFI async completions and push events into `app`,
    /// returning `true` if any delivered item dirtied `app`.
    pub fn drain<A: RuntimeApp + ?Sized>(&mut self, app: &mut A) -> bool {
        let mut dirty = false;
        for _ in 0..8 {
            let (round_dirty, has_more) = self.drain_round(app);
            dirty |= round_dirty;
            if !has_more {
                break;
            }
        }
        dirty
    }

    /// Delivers only what is queued now; work those deliveries start stays queued (`has_more`),
    /// so tests can observe the state between two host answers. Returns `(dirty, has_more)`.
    pub fn drain_round<A: RuntimeApp + ?Sized>(&mut self, app: &mut A) -> (bool, bool) {
        self.binding.queue().drain_with(
            &mut self.scratch,
            app,
            |a, req, st, payload| a.dispatch_direct_completion(req, st, payload),
            |a, svc, ev, flags, payload| a.dispatch_direct_event(svc, ev, flags, payload),
        )
    }
}

/// Unwind-safe guard ensuring that if attaching/initializing a new `RuntimeApp` panics after
/// `bind_direct_host(Some(env))`, the app is unbound and dropped strictly BEFORE `direct_binding`
/// (and its `DirectEnvState` / host-ops leases) are freed.
pub(crate) struct AttachAppGuard<'a> {
    pub(crate) host_binding: Option<OwnerBindingHandle>,
    pub(crate) direct_binding: Option<DirectSurfaceBinding>,
    pub(crate) app: Option<Box<dyn RuntimeApp>>,
    pub(crate) router: &'a RuntimeHostRouter,
}

impl Drop for AttachAppGuard<'_> {
    fn drop(&mut self) {
        if self.app.is_some() || self.host_binding.is_some() || self.direct_binding.is_some() {
            unbind_and_drop_app_with_direct(
                self.app.take(),
                self.host_binding.take(),
                self.direct_binding.take(),
                self.router,
            );
        }
    }
}

/// Executes the complete reload-safe teardown sequence strictly OUTSIDE the surface write lock:
/// 1. Invalidate `old_direct_binding` (cancels host in-flight ops & fires `cancel_fn` outside locks,
///    unregisters `old_token`, clears stale queued completions/events).
/// 2. Unbind `old_app` (`bind_direct_host(None)`, `bind_host(None)`), discard legacy host pending
///    records, and drop `old_app` (runs `destroy` + drops `LocalAsyncTable` BEFORE `dlclose`).
/// 3. Drop `old_direct_binding` (releasing `DirectEnvState` + host-ops leases) and `old_host_binding`
///    strictly AFTER `old_app` is destroyed.
pub(crate) fn unbind_and_drop_app_with_direct(
    mut old_app: Option<Box<dyn RuntimeApp>>,
    old_host_binding: Option<OwnerBindingHandle>,
    old_direct_binding: Option<DirectSurfaceBinding>,
    router: &RuntimeHostRouter,
) {
    if let Some(ref db) = old_direct_binding {
        db.deactivate_and_invalidate();
    }
    if let Some(ref mut app) = old_app {
        app.bind_direct_host(None);
    }
    unbind_and_drop_app(old_app, old_host_binding, router);
    drop(old_direct_binding);
}

unsafe extern "C" fn direct_env_get_host_ops(
    env_ctx: *mut c_void,
    interface_id: InterfaceId,
    schema_hash: u64,
    expected_size: usize,
) -> *const c_void {
    if env_ctx.is_null() {
        return core::ptr::null();
    }
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `DirectSurfaceBinding` keeps `DirectEnvState` alive until after `app.destroy`.
        let state = unsafe { &*(env_ctx.cast::<DirectEnvState>()) };
        if !state.active.load(Ordering::Acquire) {
            return core::ptr::null();
        }
        let Some((ptr, keep_alive)) =
            DirectHostRegistry::global().acquire_raw(interface_id, schema_hash, expected_size)
        else {
            return core::ptr::null();
        };
        let mut leases = state.leases.lock().unwrap_or_else(|e| e.into_inner());
        if !leases.iter().any(|(p, _)| *p == ptr) {
            leases.push((ptr, keep_alive));
        }
        ptr
    }))
    .unwrap_or(core::ptr::null())
}

unsafe extern "C" fn direct_env_alloc_async(
    env_ctx: *mut c_void,
    surface: SurfaceToken,
    local_req_id: u64,
    cancel_fn: Option<NvDirectCancelFn>,
    cancel_ctx: *mut c_void,
) -> u64 {
    if env_ctx.is_null() {
        return 0;
    }
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `DirectSurfaceBinding` keeps `DirectEnvState` alive until after `app.destroy`.
        let state = unsafe { &*(env_ctx.cast::<DirectEnvState>()) };
        if !state.active.load(Ordering::Acquire) {
            return 0;
        }
        let requested = surface.canonicalize();
        let effective = if requested.is_null() {
            state.token
        } else if requested == state.token {
            requested
        } else {
            // Never allow one surface generation to allocate slots under another generation's token.
            return 0;
        };
        let keep_alive = DirectHostRegistry::global().acquire_keep_alive_for_host_ctx(cancel_ctx);
        DirectAsyncSlab::global().alloc_surface_slot(
            effective,
            Arc::clone(&state.queue),
            local_req_id,
            cancel_fn,
            cancel_ctx,
            keep_alive,
        )
    }))
    .unwrap_or(0)
}

unsafe extern "C" fn direct_env_cancel_async(env_ctx: *mut c_void, request_id: u64) -> i32 {
    if env_ctx.is_null() || request_id == 0 {
        return NvModStatus::InvalidArg.as_i32();
    }
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `DirectSurfaceBinding` keeps `DirectEnvState` alive until after `app.destroy`.
        let state = unsafe { &*(env_ctx.cast::<DirectEnvState>()) };
        if !state.active.load(Ordering::Acquire) {
            return NvModStatus::NotFound.as_i32();
        }
        if DirectAsyncSlab::global().cancel_for_surface(state.token, request_id) {
            NvModStatus::Ok.as_i32()
        } else {
            NvModStatus::NotFound.as_i32()
        }
    }))
    .unwrap_or_else(|_| NvModStatus::InternalError.as_i32())
}

unsafe extern "C" fn direct_env_wake(env_ctx: *mut c_void) {
    if env_ctx.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `DirectSurfaceBinding` keeps `DirectEnvState` alive until after `app.destroy`.
        let state = unsafe { &*(env_ctx.cast::<DirectEnvState>()) };
        if state.active.load(Ordering::Acquire) {
            state.wake.trigger();
        }
    }));
}

// ============================================================================
// Non-reloaded C runtime symbols (`nv_runtime_*`)
// ============================================================================

/// Registers a native host's `NvMod<Name>HostOps` table in the non-reloaded global registry.
///
/// # Safety
/// `ops` must satisfy [`DirectHostRegistry::register`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_runtime_register_host_ops(
    interface_id: InterfaceId,
    schema_hash: u64,
    ops: *const c_void,
    ops_size: usize,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: Forwarded caller contract.
        unsafe { DirectHostRegistry::global().register(interface_id, schema_hash, ops, ops_size) }
            .as_i32()
    }))
    .unwrap_or_else(|_| NvModStatus::InternalError.as_i32())
}

/// Unregisters a previously registered `NvMod<Name>HostOps` table if it is still the active entry,
/// waiting for active foreign-ops leases to drain before returning so foreign teardown is UAF-free.
#[unsafe(no_mangle)]
pub extern "C" fn nv_runtime_unregister_host_ops(
    interface_id: InterfaceId,
    schema_hash: u64,
    ops: *const c_void,
) -> u32 {
    catch_unwind(AssertUnwindSafe(|| {
        u32::from(DirectHostRegistry::global().unregister_and_wait(interface_id, schema_hash, ops))
    }))
    .unwrap_or(0)
}

/// Looks up a registered `NvMod<Name>HostOps` pointer matching `(interface_id, schema_hash)` and
/// `ops_size >= expected_size` (`NULL` if missing).
#[unsafe(no_mangle)]
pub extern "C" fn nv_runtime_get_host_ops(
    interface_id: InterfaceId,
    schema_hash: u64,
    expected_size: usize,
) -> *const c_void {
    catch_unwind(AssertUnwindSafe(|| {
        DirectHostRegistry::global().get_raw(interface_id, schema_hash, expected_size)
    }))
    .unwrap_or(core::ptr::null())
}

/// Non-reloaded [`nativeview_abi::NvAsyncBytesDone`] trampoline routed through [`DirectAsyncSlab::global`].
///
/// `_user_ctx` is intentionally never dereferenced — `request_id` alone identifies the slot and its
/// generation, so late invocations after `dlclose` are guaranteed safe and side-effect-free.
///
/// # Safety
/// When `(ptr, len)` is structurally valid, `ptr` must be readable for `len` bytes during this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_runtime_direct_async_done(
    _user_ctx: *mut c_void,
    request_id: u64,
    status: i32,
    ptr: *const u8,
    len: usize,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: Foreign host guarantees `(ptr, len)` is readable when valid; corrupt pairs map to `Err`.
        let payload = unsafe { sink_bytes(ptr, len) }.ok_or(BytesSinkError::CorruptSlice { len });
        let _ = DirectAsyncSlab::global().complete(request_id, status, payload);
    }));
}

/// Non-reloaded [`nativeview_abi::NvDirectEventSinkFn`] routing host push events into
/// [`DirectEventHub::global`].
///
/// # Safety
/// When `(ptr, len)` is structurally valid, `ptr` must be readable for `len` bytes during this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_runtime_direct_event_emit(
    _sink_ctx: *mut c_void,
    target: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: Foreign host guarantees `(ptr, len)` is readable when valid.
        let Some(bytes) = (unsafe { sink_bytes(ptr, len) }) else {
            return NvModStatus::InvalidArg.as_i32();
        };
        DirectEventHub::global()
            .emit(target, service_id, event_id, flags, bytes)
            .as_i32()
    }))
    .unwrap_or_else(|_| NvModStatus::InternalError.as_i32())
}

/// Returns the non-reloaded global [`NvDirectEventSink`] for native hosts to emit typed push events.
#[unsafe(no_mangle)]
pub extern "C" fn nv_runtime_direct_event_sink() -> NvDirectEventSink {
    NvDirectEventSink {
        sink_ctx: core::ptr::null_mut(),
        emit_fn: Some(nv_runtime_direct_event_emit),
    }
}

/// Registers a generated `wire_to_direct_<snake>` bridge function in [`DirectWireBridgeRegistry::global`]
/// so `nv pair` thin clients can forward inbound wire RPCs to registered host ops without module crate deps.
///
/// # Safety
/// `bridge_fn` must be a valid [`NvDirectWireBridgeFn`] remaining valid for the process lifetime.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_runtime_register_wire_bridge(
    interface_id: InterfaceId,
    schema_hash: u64,
    bridge_fn: NvDirectWireBridgeFn,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        DirectWireBridgeRegistry::global()
            .register_wire_bridge(interface_id, schema_hash, bridge_fn)
            .as_i32()
    }))
    .unwrap_or_else(|_| NvModStatus::InternalError.as_i32())
}

impl SurfaceRuntime {
    /// Returns the active attached app's `(surface_id, reload_gen)` token, or [`SurfaceToken::NULL`]
    /// when no app is attached.
    pub fn direct_surface_token(&self) -> Result<SurfaceToken, RuntimeError> {
        self.check_not_poisoned()?;
        let _guard = self.core.lock.read_guard().ok_or(RuntimeError::SceneBusy)?;
        // SAFETY: Reader lock held for `_guard`'s lifetime.
        let inner = unsafe { &*self.core.inner.get() };
        Ok(inner
            .direct_binding
            .as_ref()
            .map_or(SurfaceToken::NULL, DirectSurfaceBinding::token))
    }
}

#[cfg(test)]
mod tests {
    use core::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use nativeview_abi::{HostServiceId, NvDirectHostEnv, SurfaceId, SurfaceToken};
    use nativeview_engine::Viewport;

    use super::{DirectEventHub, RuntimeError};
    use crate::app::{AppFrame, RuntimeApp};
    use crate::builder::RuntimeBuilder;
    use crate::wake::WakeBridge;

    struct DummyApp {
        env: Option<NvDirectHostEnv>,
        events: Arc<std::sync::Mutex<Vec<u32>>>,
    }
    impl RuntimeApp for DummyApp {
        fn render_frame(&mut self, _: nativeview_abi::FrameId) -> AppFrame<'_> {
            AppFrame::Clean
        }
        fn dispatch_events(&mut self, _: nativeview_abi::ValidatedEvents<'_>) -> bool {
            false
        }
        fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) {
            self.env = env;
        }
        fn dispatch_direct_event(&mut self, _: HostServiceId, event_id: u32, _: u32, _: &[u8]) -> bool {
            self.events.lock().unwrap_or_else(|e| e.into_inner()).push(event_id);
            true
        }
    }

    #[test]
    fn two_default_root_runtimes_receive_distinct_tokens_and_isolated_events() {
        let ev1 = Arc::new(std::sync::Mutex::new(Vec::new()));
        let ev2 = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut rt1 = RuntimeBuilder::new()
            .viewport(Viewport { width: 100.0, height: 100.0, scale_factor: 1.0 })
            .app(Box::new(DummyApp { env: None, events: Arc::clone(&ev1) }))
            .build();
        let mut rt2 = RuntimeBuilder::new()
            .viewport(Viewport { width: 100.0, height: 100.0, scale_factor: 1.0 })
            .app(Box::new(DummyApp { env: None, events: Arc::clone(&ev2) }))
            .build();

        let tok1 = rt1.direct_surface_token().expect("tok1");
        let tok2 = rt2.direct_surface_token().expect("tok2");
        assert_eq!(tok1.surface_id, SurfaceId::ROOT);
        assert_eq!(tok2.surface_id, SurfaceId::ROOT);
        assert_ne!(tok1, tok2, "default ROOT runtimes must receive distinct reload_gen tokens");

        let svc = HostServiceId(0x10DF_0001);
        DirectEventHub::global().emit(tok1, svc, 42, 0, b"a");
        DirectEventHub::global().emit(tok2, svc, 99, 0, b"b");
        let _ = rt1.tick(0.016);
        let _ = rt2.tick(0.016);
        assert_eq!(*ev1.lock().expect("ev1"), vec![42]);
        assert_eq!(*ev2.lock().expect("ev2"), vec![99]);
    }

    #[test]
    fn attach_app_unwind_unbinds_and_drops_app_before_direct_env() {
        struct PanicOnWakeApp {
            unbound: Arc<AtomicBool>,
            env: Option<NvDirectHostEnv>,
        }
        impl RuntimeApp for PanicOnWakeApp {
            fn render_frame(&mut self, _: nativeview_abi::FrameId) -> AppFrame<'_> {
                AppFrame::Clean
            }
            fn dispatch_events(&mut self, _: nativeview_abi::ValidatedEvents<'_>) -> bool {
                false
            }
            fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) {
                if env.is_none() {
                    self.unbound.store(true, Ordering::Release);
                }
                self.env = env;
            }
            fn install_wake_bridge(&mut self, _: Arc<WakeBridge>) -> bool {
                panic!("simulated panic in install_wake_bridge");
            }
        }
        impl Drop for PanicOnWakeApp {
            fn drop(&mut self) {
                assert!(
                    self.unbound.load(Ordering::Acquire),
                    "app must receive bind_direct_host(None) before Drop on attach unwind"
                );
            }
        }

        let unbound = Arc::new(AtomicBool::new(false));
        let mut rt = RuntimeBuilder::new()
            .viewport(Viewport { width: 100.0, height: 100.0, scale_factor: 1.0 })
            .build();
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = rt.attach_app(Box::new(PanicOnWakeApp {
                unbound: Arc::clone(&unbound),
                env: None,
            }));
        }));
        assert!(res.is_err());
        assert!(unbound.load(Ordering::Acquire));
        assert!(matches!(rt.direct_surface_token(), Err(RuntimeError::Poisoned)));
        let _ = SurfaceToken::NULL;
    }
}
