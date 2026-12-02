//! Reload-safe Direct-First Hybrid FFI runtime plumbing (`DirectAsyncSlab`, `DirectEventHub`,
//! `DirectSurfaceBinding`, process-unique `SurfaceToken` minting, and non-reloaded C runtime symbols).

pub mod async_slab;
pub mod event_hub;
pub mod small_bytes;
pub mod surface_queue;

use core::ffi::c_void;
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

use nve_abi::{
    sink_bytes, BytesSinkError, DirectHostRegistry, DirectWireBridgeRegistry, HostOpsKeepAlive,
    HostServiceId, InterfaceId, NveDirectCancelFn, NveDirectEventSink, NveDirectHostEnv,
    NveDirectWireBridgeFn, NveModStatus, SurfaceToken, NVE_DIRECT_ABI_VERSION,
};

use crate::app::RuntimeApp;
use crate::builder::RuntimeError;
use crate::host_router::{unbind_and_drop_app, OwnerBindingHandle, RuntimeHostRouter};
use crate::surface::SurfaceRuntime;
use crate::wake::WakeBridge;

pub use async_slab::DirectAsyncSlab;
pub use event_hub::{DirectDrainScratch, DirectEventHub, DirectSurfaceQueue};
pub use small_bytes::SmallBytes;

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

/// Heap-pinned non-reloaded context passed as `NveDirectHostEnv::env_ctx` to an attached app.
///
/// Deactivated BEFORE the app is unbound/dropped, and freed strictly AFTER `old_app` has been
/// dropped (so `old_app` can never observe a dangling `env_ctx` or host ops lease even inside `destroy`).
struct DirectEnvState {
    token: SurfaceToken,
    queue: Arc<DirectSurfaceQueue>,
    wake: Arc<WakeBridge>,
    active: AtomicBool,
    /// Refcounted leases pinning every `NveMod<Name>HostOps` table resolved by this app via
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
        let token = token.canonicalize();
        let queue = Arc::new(DirectSurfaceQueue::new(Arc::clone(&wake)));
        let _ = DirectAsyncSlab::global().register_surface(token);
        let seeded =
            DirectEventHub::global().register_surface_and_seed_retained(token, Arc::clone(&queue));
        let binding = Self {
            state: Box::new(DirectEnvState {
                token,
                queue,
                wake,
                active: AtomicBool::new(true),
                leases: Mutex::new(Vec::new()),
            }),
        };
        (binding, seeded)
    }

    #[inline]
    pub fn token(&self) -> SurfaceToken {
        self.state.token
    }

    #[inline]
    pub fn queue(&self) -> &DirectSurfaceQueue {
        &self.state.queue
    }

    #[inline]
    pub fn env(&self) -> NveDirectHostEnv {
        let env_ctx = (&*self.state as *const DirectEnvState)
            .cast_mut()
            .cast::<c_void>();
        NveDirectHostEnv {
            abi_version: NVE_DIRECT_ABI_VERSION,
            struct_size: size_of::<NveDirectHostEnv>() as u32,
            surface: self.state.token,
            env_ctx,
            get_host_ops: Some(direct_env_get_host_ops),
            alloc_async_slot: Some(direct_env_alloc_async),
            cancel_async_slot: Some(direct_env_cancel_async),
            async_done: Some(nve_runtime_direct_async_done),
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
            let _ = DirectEventHub::global().unregister_surface(token);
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
    cancel_fn: Option<NveDirectCancelFn>,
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
        return NveModStatus::InvalidArg.as_i32();
    }
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `DirectSurfaceBinding` keeps `DirectEnvState` alive until after `app.destroy`.
        let state = unsafe { &*(env_ctx.cast::<DirectEnvState>()) };
        if !state.active.load(Ordering::Acquire) {
            return NveModStatus::NotFound.as_i32();
        }
        if DirectAsyncSlab::global().cancel_for_surface(state.token, request_id) {
            NveModStatus::Ok.as_i32()
        } else {
            NveModStatus::NotFound.as_i32()
        }
    }))
    .unwrap_or_else(|_| NveModStatus::InternalError.as_i32())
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
// Non-reloaded C runtime symbols (`nve_runtime_*`)
// ============================================================================

/// Registers a native host's `NveMod<Name>HostOps` table in the non-reloaded global registry.
///
/// # Safety
/// `ops` must satisfy [`DirectHostRegistry::register`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_runtime_register_host_ops(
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
    .unwrap_or_else(|_| NveModStatus::InternalError.as_i32())
}

/// Unregisters a previously registered `NveMod<Name>HostOps` table if it is still the active entry,
/// waiting for active foreign-ops leases to drain before returning so foreign teardown is UAF-free.
#[unsafe(no_mangle)]
pub extern "C" fn nve_runtime_unregister_host_ops(
    interface_id: InterfaceId,
    schema_hash: u64,
    ops: *const c_void,
) -> u32 {
    catch_unwind(AssertUnwindSafe(|| {
        u32::from(DirectHostRegistry::global().unregister_and_wait(interface_id, schema_hash, ops))
    }))
    .unwrap_or(0)
}

/// Looks up a registered `NveMod<Name>HostOps` pointer matching `(interface_id, schema_hash)` and
/// `ops_size >= expected_size` (`NULL` if missing).
#[unsafe(no_mangle)]
pub extern "C" fn nve_runtime_get_host_ops(
    interface_id: InterfaceId,
    schema_hash: u64,
    expected_size: usize,
) -> *const c_void {
    catch_unwind(AssertUnwindSafe(|| {
        DirectHostRegistry::global().get_raw(interface_id, schema_hash, expected_size)
    }))
    .unwrap_or(core::ptr::null())
}

/// Non-reloaded [`nve_abi::NveAsyncBytesDone`] trampoline routed through [`DirectAsyncSlab::global`].
///
/// `_user_ctx` is intentionally never dereferenced — `request_id` alone identifies the slot and its
/// generation, so late invocations after `dlclose` are guaranteed safe and side-effect-free.
///
/// # Safety
/// When `(ptr, len)` is structurally valid, `ptr` must be readable for `len` bytes during this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_runtime_direct_async_done(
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

/// Non-reloaded [`nve_abi::NveDirectEventSinkFn`] routing host push events into
/// [`DirectEventHub::global`].
///
/// # Safety
/// When `(ptr, len)` is structurally valid, `ptr` must be readable for `len` bytes during this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_runtime_direct_event_emit(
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
            return NveModStatus::InvalidArg.as_i32();
        };
        DirectEventHub::global()
            .emit(target, service_id, event_id, flags, bytes)
            .as_i32()
    }))
    .unwrap_or_else(|_| NveModStatus::InternalError.as_i32())
}

/// Returns the non-reloaded global [`NveDirectEventSink`] for native hosts to emit typed push events.
#[unsafe(no_mangle)]
pub extern "C" fn nve_runtime_direct_event_sink() -> NveDirectEventSink {
    NveDirectEventSink {
        sink_ctx: core::ptr::null_mut(),
        emit_fn: Some(nve_runtime_direct_event_emit),
    }
}

/// Registers a generated `wire_to_direct_<snake>` bridge function in [`DirectWireBridgeRegistry::global`]
/// so `nve pair` thin clients can forward inbound wire RPCs to registered host ops without module crate deps.
///
/// # Safety
/// `bridge_fn` must be a valid [`NveDirectWireBridgeFn`] remaining valid for the process lifetime.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_runtime_register_wire_bridge(
    interface_id: InterfaceId,
    schema_hash: u64,
    bridge_fn: NveDirectWireBridgeFn,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        DirectWireBridgeRegistry::global()
            .register_wire_bridge(interface_id, schema_hash, bridge_fn)
            .as_i32()
    }))
    .unwrap_or_else(|_| NveModStatus::InternalError.as_i32())
}

impl SurfaceRuntime {
    /// Returns the active attached app's `(surface_id, reload_gen)` token, or [`SurfaceToken::NULL`]
    /// when no app is attached.
    pub fn direct_surface_token(&self) -> Result<SurfaceToken, RuntimeError> {
        self.check_not_poisoned()?;
        let _guard = self.lock.read_guard().ok_or(RuntimeError::SceneBusy)?;
        // SAFETY: Reader lock held for `_guard`'s lifetime.
        let inner = unsafe { &*self.inner.get() };
        Ok(inner
            .direct_binding
            .as_ref()
            .map_or(SurfaceToken::NULL, DirectSurfaceBinding::token))
    }

    pub(crate) fn attach_app_shared(
        &self,
        app: Box<dyn RuntimeApp>,
    ) -> Result<(), RuntimeError> {
        let new_binding = self.host_router.new_owner_binding();
        let new_tag = new_binding.owner_tag();
        let new_callbacks = new_binding.callbacks();
        let _attach_defer = self.wake.defer_guard();
        let (
            had_pending,
            app_requested_frame,
            was_non_empty,
            seeded_retained,
            latched_window,
            old_pair,
            old_app,
            old_binding,
            old_direct,
        ) = self.with_write(|inner| {
            let was_non_empty = inner.has_non_empty_scene();
            let old_pair = inner.pair.take();
            if let Some(ref pair) = old_pair {
                pair.disable_wake();
                inner.state.metrics.pair_connected = 0;
            }
            inner.reset_for_app_change();
            let next_gen = next_global_reload_gen();
            inner.state.direct_reload_gen = next_gen;
            let new_token = SurfaceToken::new(self.surface_id, next_gen);
            let (new_direct, seeded) =
                DirectSurfaceBinding::new(new_token, Arc::clone(&self.wake));
            let direct_env = new_direct.env();
            // Unwind guard guarantees that if `bind_host`, `bind_direct_host`, or
            // `install_wake_bridge` panics, `app` is unbound and dropped strictly BEFORE
            // `new_direct` (`DirectEnvState` / host-ops leases) is freed.
            let mut guard = AttachAppGuard {
                host_binding: Some(new_binding),
                direct_binding: Some(new_direct),
                app: Some(app),
                router: &self.host_router,
            };
            let Some(app_ref) = guard.app.as_mut() else {
                return Err(RuntimeError::Poisoned);
            };
            app_ref.bind_host(Some(new_callbacks));
            app_ref.bind_direct_host(Some(direct_env));
            let app_requested_frame = guard
                .host_binding
                .as_ref()
                .is_some_and(OwnerBindingHandle::take_frame_requested);
            let pending = app_ref.install_wake_bridge(Arc::clone(&self.wake));
            let Some(committed_app) = guard.app.take() else {
                return Err(RuntimeError::Poisoned);
            };
            let Some(committed_binding) = guard.host_binding.take() else {
                return Err(RuntimeError::Poisoned);
            };
            let Some(committed_direct) = guard.direct_binding.take() else {
                return Err(RuntimeError::Poisoned);
            };
            let old_app = inner.app.replace(committed_app);
            let old_binding = inner.host_binding.replace(committed_binding);
            let old_direct = inner.direct_binding.replace(committed_direct);
            inner.state.active_host_owner_tag = new_tag;
            let latched_window = self.host_router.on_app_attached();
            inner.state.needs_render = true;
            inner.state.needs_publish = true;
            Ok((
                pending,
                app_requested_frame,
                was_non_empty,
                seeded,
                latched_window,
                old_pair,
                old_app,
                old_binding,
                old_direct,
            ))
        })?;
        // Steps 3-5 outside lock: invalidate old SurfaceToken (cancels in-flight ops outside
        // slab lock while holding host-ops leases), unbind & destroy Gen1 (`LocalAsyncTable` drops
        // before `dlclose`), and drop old `DirectEnvState` + leases strictly AFTER `old_app` drops.
        unbind_and_drop_app_with_direct(old_app, old_binding, old_direct, &self.host_router);
        if let Some(mut pair) = old_pair {
            pair.shutdown();
            self.pair_connected.store(false, Ordering::Release);
            let _ = self.wake.take_pending();
        }
        if had_pending || app_requested_frame || seeded_retained > 0 || latched_window {
            self.wake.trigger();
        }
        drop(_attach_defer);
        if was_non_empty {
            self.intrinsic_size.notify();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use core::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use nve_abi::{HostServiceId, NveDirectHostEnv, SurfaceId, SurfaceToken};
    use nve_engine::Viewport;

    use super::{DirectEventHub, RuntimeError};
    use crate::app::{AppFrame, RuntimeApp};
    use crate::builder::RuntimeBuilder;
    use crate::wake::WakeBridge;

    struct DummyApp {
        env: Option<NveDirectHostEnv>,
        events: Arc<std::sync::Mutex<Vec<u32>>>,
    }
    impl RuntimeApp for DummyApp {
        fn render_frame(&mut self, _: nve_abi::FrameId) -> AppFrame<'_> {
            AppFrame::Clean
        }
        fn dispatch_events(&mut self, _: nve_abi::ValidatedEvents<'_>) -> bool {
            false
        }
        fn bind_direct_host(&mut self, env: Option<NveDirectHostEnv>) {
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
            env: Option<NveDirectHostEnv>,
        }
        impl RuntimeApp for PanicOnWakeApp {
            fn render_frame(&mut self, _: nve_abi::FrameId) -> AppFrame<'_> {
                AppFrame::Clean
            }
            fn dispatch_events(&mut self, _: nve_abi::ValidatedEvents<'_>) -> bool {
                false
            }
            fn bind_direct_host(&mut self, env: Option<NveDirectHostEnv>) {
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
