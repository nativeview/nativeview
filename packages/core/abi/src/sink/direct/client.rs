//! Generic Direct-First client core ([`DirectHostOps`], [`DirectAsyncRoute`], [`DirectClientCore`])
//! and shared sync/async client call helpers lifted out of generated `Direct<Name>Client` bindings.

use core::ffi::c_void;
use core::mem::size_of;
use std::sync::Arc;

use crate::host::HostServiceId;
use crate::id::InterfaceId;

use super::{
    DirectOpsHeader, NvAsyncBytesDone, NvBytesSink, NvDirectCancelFn, NvDirectHostEnv,
    NvDirectSurfaceTeardownFn, NvModStatus,
};
use super::async_call::{
    direct_static_async_done, DirectStaticAsyncHub, StaticAsyncCallback,
};
use super::super::owned_ops::OwnedHostOps;
use super::super::protocol::{decode_async_opt_payload, decode_async_payload, LocalAsyncTable};
use super::super::lease::HostOpsKeepAlive;
use super::super::registry::DirectHostRegistry;
use super::super::{with_bytes_sink_once, BytesSinkError, SurfaceToken};

/// Implemented by every generated `#[repr(C)] NvMod<Name>HostOps` table.
///
/// # Safety
/// - `Self` must be `#[repr(C)]` starting with a 24-byte [`DirectOpsHeader`] at offset `0`
///   matching `Self::SERVICE_ID` and `Self::SCHEMA_HASH`.
/// - Every function pointer field in `Self` must satisfy the Direct-First C ABI contract.
pub unsafe trait DirectHostOps: Sized + Copy + Send + Sync {
    /// Service identifier (`InterfaceId(SERVICE_ID.0)`).
    const SERVICE_ID: HostServiceId;
    /// Deterministic XXH64 schema hash for this ops table.
    const SCHEMA_HASH: u64;
    /// Expected `DirectOpsHeader::reserved` flags bitmask (`NV_DIRECT_OPS_FLAG_SURFACE_SCOPED`
    /// for `surface_scoped = true` modules, `0` otherwise).
    const EXPECTED_RESERVED: u32 = 0;

    /// Returns the opaque host context pointer stored in the ops table.
    fn host_ctx(&self) -> *mut c_void;

    /// Returns the optional cancellation callback for async-capable ops tables (`None` for sync-only).
    #[inline]
    fn cancel_fn(&self) -> Option<NvDirectCancelFn> {
        None
    }

    /// Returns the optional surface-teardown callback for `surface_scoped = true` ops tables.
    #[inline]
    fn on_surface_teardown_fn(&self) -> Option<NvDirectSurfaceTeardownFn> {
        None
    }
}

/// Shared constructors of every generated `Direct<Name>Client`, so code that only knows the
/// client type (for example `DirectHostHandle::client::<DirectCameraClient>()` in
/// `nativeview-app`) can connect to any module.
///
/// # Safety
/// A client built by [`Self::from_env`] is only valid while its `env` stays bound, and safe
/// callers such as `DirectHostHandle::client` enforce that by lending it out as `&Self` for a
/// bounded borrow. Implementors must therefore keep every value derived from `env` behind that
/// borrow: no `Clone`/`Copy`, and no safe method returning an owned value (handle, sub-client,
/// `'static` closure) that still calls through `env` or its host-ops table.
pub unsafe trait DirectClient: Sized {
    /// Connects to the service registered in the process-wide host registry, scoped to
    /// `surface` (`SurfaceToken::NULL` for app-wide calls). `None` when no host registered it.
    fn for_surface(surface: SurfaceToken) -> Option<Self>;

    /// Connects through the host environment bound to one surface.
    ///
    /// # Safety
    /// `env` must be bound to the active host runtime for the lifetime of the returned client.
    unsafe fn from_env(env: NvDirectHostEnv, local_async: Arc<LocalAsyncTable>) -> Option<Self>;
}

/// Async completion routing mode for [`DirectClientCore`]: static integer-ID hub for standalone
/// single-binary clients, or reload-safe `NvDirectHostEnv` + [`LocalAsyncTable`] for `cdylib` apps.
pub enum DirectAsyncRoute {
    /// Route async completions through [`super::async_call::DirectStaticAsyncHub::global`].
    Static,
    /// Route async completions through a reload-safe host environment and app-local table.
    Env {
        /// Bound non-reloaded host environment callbacks.
        env: NvDirectHostEnv,
        /// App-local pending continuation table dropped before `dlclose`.
        local_async: Arc<LocalAsyncTable>,
    },
}

/// Zero-overhead routing slot stored inside [`DirectClientCore`]: `()` (0 bytes) for sync-only
/// modules, [`DirectAsyncRoute`] for async-capable modules.
pub trait AsyncRouteSlot: Sized {
    /// Constructs the static single-binary routing slot.
    fn static_route() -> Self;
    /// Constructs a reload-safe environment routing slot bound to `env` and `local_async`.
    fn env_route(env: NvDirectHostEnv, local_async: Arc<LocalAsyncTable>) -> Self;
}

impl AsyncRouteSlot for () {
    #[inline(always)]
    fn static_route() -> Self {}

    #[inline(always)]
    fn env_route(_env: NvDirectHostEnv, _local_async: Arc<LocalAsyncTable>) -> Self {}
}

impl AsyncRouteSlot for DirectAsyncRoute {
    #[inline(always)]
    fn static_route() -> Self {
        Self::Static
    }

    #[inline(always)]
    fn env_route(env: NvDirectHostEnv, local_async: Arc<LocalAsyncTable>) -> Self {
        Self::Env { env, local_async }
    }
}

/// Shared lifetime-sound core of every generated `Direct<Name>Client`.
///
/// Uses `Route = ()` (zero-sized) for sync-only modules and `Route = DirectAsyncRoute` for
/// async-capable modules, eliminating per-module validation, lease, and async-dispatch boilerplate.
pub struct DirectClientCore<Ops: DirectHostOps, Route: AsyncRouteSlot = ()> {
    ops: *const Ops,
    _keep_alive: Option<HostOpsKeepAlive>,
    surface: SurfaceToken,
    route: Route,
}

// SAFETY: `ops` is validated at construction and kept alive by `_keep_alive` or static host lifetime.
unsafe impl<Ops: DirectHostOps, Route: AsyncRouteSlot + Send> Send
    for DirectClientCore<Ops, Route>
{
}
// SAFETY: `ops` points to an immutable C-ABI function table safe to invoke concurrently.
unsafe impl<Ops: DirectHostOps, Route: AsyncRouteSlot + Sync> Sync
    for DirectClientCore<Ops, Route>
{
}

impl<Ops: DirectHostOps, Route: AsyncRouteSlot> DirectClientCore<Ops, Route> {
    /// Validates alignment and the 24-byte [`DirectOpsHeader`] prefix of `ops`.
    ///
    /// # Safety
    /// When `ops` is non-null and aligned to `Ops`, it must point to at least 24 readable bytes of
    /// a [`DirectOpsHeader`] prefix.
    #[must_use]
    #[inline]
    pub unsafe fn validate_ops(ops: *const Ops) -> bool {
        if ops.is_null() || !ops.is_aligned() {
            return false;
        }
        // SAFETY: Caller guarantees non-null aligned `ops` points to a readable `DirectOpsHeader`.
        unsafe {
            DirectOpsHeader::validate_prefix(
                ops.cast(),
                InterfaceId(Ops::SERVICE_ID.0),
                Ops::SCHEMA_HASH,
                size_of::<Ops>(),
            ) && (*ops.cast::<DirectOpsHeader>()).reserved == Ops::EXPECTED_RESERVED
        }
    }

    /// Constructs a client bound to a process-static (or externally pinned) `Ops` table.
    ///
    /// # Safety
    /// When `ops` is non-null and aligned, it must point to a readable [`DirectOpsHeader`] prefix,
    /// and if valid must remain live for the entire lifetime of the returned client.
    #[must_use]
    #[inline]
    pub unsafe fn from_static_ops(ops: *const Ops, surface: SurfaceToken) -> Option<Self> {
        // SAFETY: Caller guarantees `ops` points to a readable `DirectOpsHeader` when aligned.
        if !unsafe { Self::validate_ops(ops) } {
            return None;
        }
        Some(Self {
            ops,
            _keep_alive: None,
            surface: surface.canonicalize(),
            route: Route::static_route(),
        })
    }

    /// Safely constructs a client pinned to an owned Rust host-ops table (zero raw pointers).
    #[must_use]
    #[inline]
    pub fn from_owned_ops(owned: &OwnedHostOps<Ops>, surface: SurfaceToken) -> Option<Self> {
        let (ptr, ka) = owned.lease().into_parts();
        // SAFETY: `OwnedHostOps::lease` yields a valid aligned pointer kept alive by `ka`.
        if !unsafe { Self::validate_ops(ptr) } {
            return None;
        }
        Some(Self {
            ops: ptr,
            _keep_alive: Some(ka),
            surface: surface.canonicalize(),
            route: Route::static_route(),
        })
    }

    /// Resolves from [`DirectHostRegistry::global`] with a ref-counted keep-alive lease.
    #[must_use]
    #[inline]
    pub fn from_global(surface: SurfaceToken) -> Option<Self> {
        let (ptr, ka) = DirectHostRegistry::global()
            .acquire::<Ops>(InterfaceId(Ops::SERVICE_ID.0), Ops::SCHEMA_HASH)?
            .into_parts();
        // SAFETY: `DirectHostRegistry::acquire` yields a valid aligned pointer kept alive by `ka`.
        if !unsafe { Self::validate_ops(ptr) } {
            return None;
        }
        Some(Self {
            ops: ptr,
            _keep_alive: Some(ka),
            surface: surface.canonicalize(),
            route: Route::static_route(),
        })
    }

    /// Resolves from a reload-safe [`NvDirectHostEnv`] bound to an active host runtime.
    ///
    /// # Safety
    /// `env` must be a valid [`NvDirectHostEnv`] bound to the active host runtime for at least
    /// the lifetime of the returned client.
    #[must_use]
    #[inline]
    pub unsafe fn from_env(
        env: NvDirectHostEnv,
        local_async: Arc<LocalAsyncTable>,
    ) -> Option<Self> {
        let ops = env.resolve_ops::<Ops>(InterfaceId(Ops::SERVICE_ID.0), Ops::SCHEMA_HASH)?;
        // SAFETY: `env.resolve_ops` returns a live ops pointer valid for `env`'s host lifetime.
        if !unsafe { Self::validate_ops(ops) } {
            return None;
        }
        Some(Self {
            ops,
            _keep_alive: None,
            surface: env.surface.canonicalize(),
            route: Route::env_route(env, local_async),
        })
    }

    /// Returns a shared reference to the validated host-ops table.
    #[must_use]
    #[inline(always)]
    pub fn ops(&self) -> &Ops {
        // SAFETY: Validated non-null, aligned, and full-sized at construction; kept alive by
        // `_keep_alive` or the caller's static/env lifetime contract.
        unsafe { &*self.ops }
    }

    /// Returns the canonicalized surface token bound to this client.
    #[must_use]
    #[inline(always)]
    pub const fn surface(&self) -> SurfaceToken {
        self.surface
    }

    /// Forwards surface teardown to the ops table's `on_surface_teardown` slot when present.
    #[inline]
    pub fn on_surface_teardown(&self, surface: SurfaceToken) {
        let s = surface.canonicalize();
        if s.is_null() {
            return;
        }
        let ops = self.ops();
        if let Some(td) = ops.on_surface_teardown_fn() {
            // SAFETY: `ops` is validated and live for `&self`; `s` is canonical.
            unsafe { td(ops.host_ctx(), s) };
        }
    }
}

impl<Ops: DirectHostOps> DirectClientCore<Ops, DirectAsyncRoute> {
    /// Cancels an in-flight asynchronous request across either `Env` or `Static` routing.
    #[inline]
    pub fn cancel(&self, request_id: u64) {
        match &self.route {
            DirectAsyncRoute::Env { env, local_async } => {
                if let Some(c) = env.cancel_async_slot {
                    // SAFETY: `env` was validated at `from_env` construction.
                    let _ = unsafe { c(env.env_ctx, request_id) };
                }
                let _ = local_async.remove_by_slab_id(request_id);
            }
            DirectAsyncRoute::Static => {
                let ops = self.ops();
                if let Some(c) = ops.cancel_fn() {
                    // SAFETY: `ops` is valid and `self.surface` is canonical.
                    unsafe { c(ops.host_ctx(), self.surface, request_id) };
                }
                let _ = DirectStaticAsyncHub::global().cancel(request_id);
            }
        }
    }

    /// Dispatches one asynchronous direct-FFI call through either the reload-safe `Env` slab or
    /// the static integer-ID [`DirectStaticAsyncHub`], handling slot allocation, rollback on
    /// immediate start error, and single-shot completion delivery.
    #[inline]
    pub fn call_async(
        &self,
        on_complete: impl FnOnce(i32, Result<&[u8], BytesSinkError>) + Send + 'static,
        start: impl FnOnce(u64, NvAsyncBytesDone, *mut c_void) -> i32,
    ) -> Option<u64> {
        self.call_async_on(self.surface, on_complete, start)
    }

    /// Dispatches one asynchronous direct-FFI call scoped to `surface` (canonicalized before
    /// passing into `env.alloc_async_slot`).
    #[inline]
    pub fn call_async_on(
        &self,
        surface: SurfaceToken,
        on_complete: impl FnOnce(i32, Result<&[u8], BytesSinkError>) + Send + 'static,
        start: impl FnOnce(u64, NvAsyncBytesDone, *mut c_void) -> i32,
    ) -> Option<u64> {
        let surface = surface.canonicalize();
        match &self.route {
            DirectAsyncRoute::Env { env, local_async } => {
                let (Some(alloc_fn), Some(done_cb)) = (env.alloc_async_slot, env.async_done) else {
                    on_complete(NvModStatus::Unsupported.as_i32(), Ok(&[]));
                    return None;
                };
                let local_id = local_async.insert(Box::new(move |st, bytes| {
                    on_complete(st, Ok(bytes));
                }));
                let ops = self.ops();
                // SAFETY: `env` and `ops` were validated at client construction.
                let req_id = unsafe {
                    alloc_fn(
                        env.env_ctx,
                        surface,
                        local_id,
                        ops.cancel_fn(),
                        ops.host_ctx(),
                    )
                };
                if req_id == 0 {
                    let _ = local_async.complete(
                        local_id,
                        NvModStatus::InternalError.as_i32(),
                        &[],
                    );
                    return None;
                }
                local_async.bind_slab_id(local_id, req_id);
                let rc = start(req_id, done_cb, core::ptr::null_mut());
                if rc != 0 {
                    let err_st = if rc < 0 {
                        rc
                    } else {
                        NvModStatus::Codec.as_i32()
                    };
                    if let Some(c) = env.cancel_async_slot {
                        // SAFETY: `env` was validated at client construction.
                        let _ = unsafe { c(env.env_ctx, req_id) };
                    }
                    let _ = local_async.complete(local_id, err_st, &[]);
                    return None;
                }
                Some(req_id)
            }
            DirectAsyncRoute::Static => {
                let cb: StaticAsyncCallback = Box::new(move |_id, st, payload| {
                    on_complete(st, payload);
                });
                let req_id = match DirectStaticAsyncHub::global().alloc(cb) {
                    Ok(id) => id,
                    Err(cb) => {
                        cb(0, NvModStatus::InternalError.as_i32(), Ok(&[]));
                        return None;
                    }
                };
                let rc = start(req_id, direct_static_async_done, core::ptr::null_mut());
                if rc != 0 {
                    let err_st = if rc < 0 {
                        rc
                    } else {
                        NvModStatus::Codec.as_i32()
                    };
                    let _ = DirectStaticAsyncHub::global().complete(req_id, err_st, Ok(&[]));
                    return None;
                }
                Some(req_id)
            }
        }
    }
}

/// Runs a synchronous void or out-POD direct-FFI call whose error channel is `String`,
/// capturing the optional `on_err` UTF-8 detail with zero allocations on the `Ok` path.
#[inline]
pub fn direct_call_string_err_status(
    call: impl FnOnce(NvBytesSink, *mut c_void) -> i32,
) -> Result<i32, String> {
    let mut err_msg: Option<String> = None;
    let status = match with_bytes_sink_once(
        |eb| {
            err_msg = Some(String::from_utf8_lossy(eb).into_owned());
        },
        call,
    ) {
        Ok(s) => s,
        Err(_) => return Err(String::from(NvModStatus::Codec.label())),
    };
    if status < 0 {
        return Err(err_msg.unwrap_or_else(|| {
            NvModStatus::from_i32(status).or_codec_err().to_string()
        }));
    }
    Ok(status)
}

#[inline]
fn extract_async_string_err(status: i32, payload: Result<&[u8], BytesSinkError>) -> String {
    match payload {
        Ok(b) if !b.is_empty() => String::from_utf8_lossy(b).into_owned(),
        _ => NvModStatus::from_i32(status).or_codec_err().to_string(),
    }
}

/// Maps an [`NvAsyncBytesDone`] delivery into `Result<T, String>`, decoding UTF-8 error details
/// when `status < 0` and enforcing Delta 2.2 corrupt-slice surfacing.
#[inline]
pub fn decode_async_string_err_payload<T>(
    status: i32,
    payload: Result<&[u8], BytesSinkError>,
    decode: impl FnOnce(&[u8]) -> Result<T, String>,
) -> Result<T, String> {
    if payload.is_err() {
        return Err(String::from(NvModStatus::Codec.label()));
    }
    if status < 0 {
        return Err(extract_async_string_err(status, payload));
    }
    decode_async_payload(
        status,
        payload,
        decode,
        |st| NvModStatus::from_i32(st).or_codec_err().to_string(),
        || String::from(NvModStatus::Codec.label()),
    )
}

/// Maps an [`NvAsyncBytesDone`] delivery into `Result<Option<T>, String>`.
#[inline]
pub fn decode_async_opt_string_err_payload<T>(
    status: i32,
    payload: Result<&[u8], BytesSinkError>,
    decode: impl FnOnce(&[u8]) -> Result<T, String>,
) -> Result<Option<T>, String> {
    if payload.is_err() {
        return Err(String::from(NvModStatus::Codec.label()));
    }
    if status < 0 {
        return Err(extract_async_string_err(status, payload));
    }
    decode_async_opt_payload(
        status,
        payload,
        decode,
        |st| NvModStatus::from_i32(st).or_codec_err().to_string(),
        || String::from(NvModStatus::Codec.label()),
    )
}
