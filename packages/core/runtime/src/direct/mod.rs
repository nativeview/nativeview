//! Reload-safe Direct-First Hybrid FFI runtime plumbing (`DirectAsyncSlab`, `DirectEventHub`,
//! `DirectSurfaceBinding`, and non-reloaded C runtime symbols).

pub mod async_slab;
pub mod event_hub;
pub mod small_bytes;

use core::ffi::c_void;
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, Ordering};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

use nve_abi::{
    get_direct_host_ops, sink_bytes, BytesSinkError, DirectHostRegistry, HostServiceId,
    InterfaceId, NveDirectCancelFn, NveDirectEventSink, NveDirectHostEnv, NveModStatus,
    SurfaceToken, NVE_DIRECT_ABI_VERSION,
};

use crate::app::RuntimeApp;
use crate::builder::RuntimeError;
use crate::host_router::{unbind_and_drop_app, OwnerBindingHandle, RuntimeHostRouter};
use crate::surface::SurfaceRuntime;
use crate::wake::WakeBridge;

pub use async_slab::DirectAsyncSlab;
pub use event_hub::{DirectEventHub, DirectSurfaceQueue};
pub use small_bytes::SmallBytes;

pub(crate) use event_hub::DirectDrainScratch;

/// Heap-pinned non-reloaded context passed as `NveDirectHostEnv::env_ctx` to an attached app.
///
/// Deactivated BEFORE the app is unbound/dropped, and freed strictly AFTER `old_app` has been
/// dropped (so `old_app` can never observe a dangling `env_ctx` even inside `destroy`).
struct DirectEnvState {
    token: SurfaceToken,
    queue: Arc<DirectSurfaceQueue>,
    wake: Arc<WakeBridge>,
    active: AtomicBool,
}

/// Per-attached-app direct-FFI binding owned by `RuntimeInner`.
pub(crate) struct DirectSurfaceBinding {
    state: Box<DirectEnvState>,
}

impl DirectSurfaceBinding {
    pub(crate) fn new(token: SurfaceToken, wake: Arc<WakeBridge>) -> Self {
        let token = token.canonicalize();
        let queue = Arc::new(DirectSurfaceQueue::new(Arc::clone(&wake)));
        DirectEventHub::global().register_surface(token, Arc::clone(&queue));
        Self {
            state: Box::new(DirectEnvState {
                token,
                queue,
                wake,
                active: AtomicBool::new(true),
            }),
        }
    }

    #[inline]
    pub(crate) fn token(&self) -> SurfaceToken {
        self.state.token
    }

    #[inline]
    pub(crate) fn queue(&self) -> &DirectSurfaceQueue {
        &self.state.queue
    }

    #[inline]
    pub(crate) fn env(&self) -> NveDirectHostEnv {
        let env_ctx = (&*self.state as *const DirectEnvState)
            .cast_mut()
            .cast::<c_void>();
        NveDirectHostEnv {
            abi_version: NVE_DIRECT_ABI_VERSION,
            struct_size: size_of::<NveDirectHostEnv>() as u32,
            surface: self.state.token,
            env_ctx,
            get_host_ops: Some(get_direct_host_ops),
            alloc_async_slot: Some(direct_env_alloc_async),
            cancel_async_slot: Some(direct_env_cancel_async),
            async_done: Some(nve_runtime_direct_async_done),
            wake: Some(direct_env_wake),
        }
    }

    /// Step 3 of the 6-step reload / teardown contract:
    /// deactivate `env_ctx`, unregister `token` from `DirectEventHub`, invalidate all in-flight
    /// async slots for `token` (invoking host `cancel_fn` strictly outside slab locks), and drop
    /// queued stale completions/events — all BEFORE `old_app` is destroyed or `dlclose`d.
    pub(crate) fn deactivate_and_invalidate(&self) {
        if self.state.active.swap(false, Ordering::AcqRel) {
            let token = self.state.token;
            let _ = DirectEventHub::global().unregister_surface(token);
            let _ = DirectAsyncSlab::global().invalidate_surface(token);
            self.state.queue.clear();
        }
    }
}

impl Drop for DirectSurfaceBinding {
    fn drop(&mut self) {
        self.deactivate_and_invalidate();
    }
}

/// Executes the complete reload-safe teardown sequence strictly OUTSIDE the surface write lock:
/// 1. Invalidate `old_direct_binding` (cancels host in-flight ops & fires `cancel_fn` outside locks,
///    unregisters `old_token`, clears stale queued completions/events).
/// 2. Unbind `old_app` (`bind_direct_host(None)`, `bind_host(None)`), discard legacy host pending
///    records, and drop `old_app` (runs `destroy` + drops `LocalAsyncTable` BEFORE `dlclose`).
/// 3. Drop `old_direct_binding` and `old_host_binding` strictly AFTER `old_app` is destroyed.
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
        DirectAsyncSlab::global().alloc_surface_slot(
            effective,
            Arc::clone(&state.queue),
            local_req_id,
            cancel_fn,
            cancel_ctx,
        )
    }))
    .unwrap_or(0)
}

unsafe extern "C" fn direct_env_cancel_async(env_ctx: *mut c_void, request_id: u64) -> i32 {
    if env_ctx.is_null() || request_id == 0 {
        return NveModStatus::InvalidArg.as_i32();
    }
    catch_unwind(AssertUnwindSafe(|| {
        if DirectAsyncSlab::global().cancel(request_id) {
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

/// Unregisters a previously registered `NveMod<Name>HostOps` table if it is still the active entry.
#[unsafe(no_mangle)]
pub extern "C" fn nve_runtime_unregister_host_ops(
    interface_id: InterfaceId,
    schema_hash: u64,
    ops: *const c_void,
) -> u32 {
    catch_unwind(AssertUnwindSafe(|| {
        u32::from(DirectHostRegistry::global().unregister(interface_id, schema_hash, ops))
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
        mut app: Box<dyn RuntimeApp>,
    ) -> Result<(), RuntimeError> {
        let new_binding = self.host_router.new_owner_binding();
        let new_tag = new_binding.owner_tag();
        let new_callbacks = new_binding.callbacks();
        let _attach_defer = self.wake.defer_guard();
        let (
            had_pending,
            app_requested_frame,
            was_non_empty,
            new_token,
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
            let next_gen = inner.state.direct_reload_gen.wrapping_add(1).max(1);
            inner.state.direct_reload_gen = next_gen;
            let new_token = SurfaceToken::new(self.surface_id, next_gen);
            let new_direct = DirectSurfaceBinding::new(new_token, Arc::clone(&self.wake));
            let direct_env = new_direct.env();
            app.bind_host(Some(new_callbacks));
            app.bind_direct_host(Some(direct_env));
            let app_requested_frame = new_binding.take_frame_requested();
            let pending = app.install_wake_bridge(Arc::clone(&self.wake));
            let old_app = inner.app.replace(app);
            let old_binding = inner.host_binding.replace(new_binding);
            let old_direct = inner.direct_binding.replace(new_direct);
            inner.state.active_host_owner_tag = new_tag;
            inner.state.needs_render = true;
            inner.state.needs_publish = true;
            Ok((
                pending,
                app_requested_frame,
                was_non_empty,
                new_token,
                old_pair,
                old_app,
                old_binding,
                old_direct,
            ))
        })?;
        // Steps 3-5 outside lock: invalidate old SurfaceToken (cancels in-flight ops outside
        // slab lock), unbind & destroy Gen1 (`LocalAsyncTable` drops before `dlclose`), then
        // step 6: replay retained snapshots into Gen2.
        unbind_and_drop_app_with_direct(old_app, old_binding, old_direct, &self.host_router);
        let replayed = DirectEventHub::global().replay_retained_into(new_token);
        if let Some(mut pair) = old_pair {
            pair.shutdown();
            self.pair_connected.store(false, Ordering::Release);
            let _ = self.wake.take_pending();
        }
        if had_pending || app_requested_frame || replayed > 0 {
            self.wake.trigger();
        }
        drop(_attach_defer);
        if was_non_empty {
            self.intrinsic_size.notify();
        }
        Ok(())
    }
}
