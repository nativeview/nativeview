//! Wire-free Direct-First Hybrid FFI C-ABI types: [`NvModStatus`], [`DirectOpsHeader`],
//! [`NvDirectEventSink`], [`NvDirectHostEnv`], [`NvDirectHostApi`] (`NV_IFACE_DIRECT_HOST = 6`),
//! and colocated `abi_consts!` / `abi_callbacks!` descriptors emitted into every host runtime.

use core::ffi::c_void;
use core::fmt;
use core::mem::{align_of, offset_of, size_of};

use nativeview_abi_macros::{NvAbi, NvCodec, ReprEnum};
use nativeview_codec::{CodecError, TransportError};

pub(super) mod async_call;
pub(super) mod client;
pub(super) mod event;
pub(super) mod handle;

use super::{BytesSinkError, SurfaceToken as NvSurfaceToken};
use crate::ffi::NvAppHandle;
use crate::host::{HostServiceId, NvHostStatus};
use crate::id::InterfaceId;
use crate::DecodeError;

/// Modular interface ID for the optional Direct-First host environment interface
/// (`const NvDirectHostApi*`).
pub const NV_IFACE_DIRECT_HOST: InterfaceId = InterfaceId(6);

nativeview_abi_macros::abi_consts! {
    pub(crate) const SINK_ABI_CONSTS;

    /// ABI version stamped into `NvMod*HostOps::abi_version` and `NvDirectHostEnv::abi_version`.
    pub const NV_DIRECT_ABI_VERSION: u32 = 1;
    /// Flag bit on `NvDirectEventSinkFn` marking a `#[event(retained)]` snapshot payload.
    pub const NV_DIRECT_EVENT_FLAG_RETAINED: u32 = 1 << 0;
    /// Flag bit on `DirectOpsHeader::reserved` marking a `surface_scoped = true` host-ops table
    /// carrying `on_surface_teardown: Option<NvDirectSurfaceTeardownFn>` right after `host_ctx`.
    pub const NV_DIRECT_OPS_FLAG_SURFACE_SCOPED: u32 = 1 << 0;
}

/// Signed status codes returned by Direct-First Hybrid FFI functions and host ops:
/// - `0` (`Ok`): success (or `Ok(Some(v))` for `Result<Option<T>, E>`)
/// - `1` (`OkNone`): `Ok(None)` for `Result<Option<T>, E>` (zero extra parameters or framing bytes)
/// - `< 0`: error (`-2..-9` locked identical to [`NvHostStatus`])
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvAbi, ReprEnum, NvCodec)]
#[nativeview_abi(c_prefix = "NV_MOD_")]
#[repr_enum(fallback = InternalError)]
pub enum NvModStatus {
    /// Operation succeeded (`0`, or `Ok(Some(v))` for fallible optional returns).
    Ok = 0,
    /// Operation succeeded with `Ok(None)` (`1`).
    OkNone = 1,
    /// Operation failed with a UTF-8 error message payload (`-1`).
    ErrMessage = -1,
    /// Capability or method is unsupported on this host (`-2`).
    Unsupported = -2,
    /// OS or user denied required permission (`-3`).
    PermissionDenied = -3,
    /// Caller supplied an invalid argument (`-4`).
    InvalidArg = -4,
    /// Requested resource or entry was not found (`-5`).
    NotFound = -5,
    /// Async operation was cancelled (`-6`).
    Cancelled = -6,
    /// Underlying platform I/O failure (`-7`).
    IoError = -7,
    /// Internal host or panic failure (`-8`).
    InternalError = -8,
    /// Ops table or batch schema hash mismatch (`-9`).
    SchemaMismatch = -9,
    /// Target opaque host handle was null (`-10`).
    NullHandle = -10,
    /// Binary codec framing or validation error (`-11`).
    Codec = -11,
}

const _: () = {
    assert!(size_of::<NvModStatus>() == 4);
    assert!(align_of::<NvModStatus>() == 4);
    assert!(NvModStatus::Unsupported as i32 == NvHostStatus::Unsupported as i32);
    assert!(NvModStatus::PermissionDenied as i32 == NvHostStatus::PermissionDenied as i32);
    assert!(NvModStatus::InvalidArg as i32 == NvHostStatus::InvalidArg as i32);
    assert!(NvModStatus::NotFound as i32 == NvHostStatus::NotFound as i32);
    assert!(NvModStatus::Cancelled as i32 == NvHostStatus::Cancelled as i32);
    assert!(NvModStatus::IoError as i32 == NvHostStatus::IoError as i32);
    assert!(NvModStatus::InternalError as i32 == NvHostStatus::InternalError as i32);
    assert!(NvModStatus::SchemaMismatch as i32 == NvHostStatus::SchemaMismatch as i32);
};

impl NvModStatus {
    /// Returns `true` when status is [`NvModStatus::Ok`].
    #[must_use]
    #[inline(always)]
    pub const fn is_ok(self) -> bool {
        matches!(self, Self::Ok)
    }

    /// Returns `true` when status is [`NvModStatus::OkNone`].
    #[must_use]
    #[inline(always)]
    pub const fn is_ok_none(self) -> bool {
        matches!(self, Self::OkNone)
    }

    /// Returns `true` when status represents an error (`< 0`).
    #[must_use]
    #[inline(always)]
    pub const fn is_err(self) -> bool {
        (self as i32) < 0
    }

    /// Returns a stable lowercase snake-case diagnostic label for this status code.
    #[must_use]
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::OkNone => "ok_none",
            Self::ErrMessage => "err_message",
            Self::Unsupported => "unsupported",
            Self::PermissionDenied => "permission_denied",
            Self::InvalidArg => "invalid_arg",
            Self::NotFound => "not_found",
            Self::Cancelled => "cancelled",
            Self::IoError => "io_error",
            Self::InternalError => "internal_error",
            Self::SchemaMismatch => "schema_mismatch",
            Self::NullHandle => "null_handle",
            Self::Codec => "codec",
        }
    }

    /// Normalizes a status value into an error [`NvModStatus`] (`Ok`/`OkNone` -> [`Self::Codec`]).
    #[must_use]
    #[inline]
    pub const fn or_codec_err(self) -> Self {
        if self.is_err() {
            self
        } else {
            Self::Codec
        }
    }
}

impl fmt::Display for NvModStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

impl std::error::Error for NvModStatus {}

impl From<BytesSinkError> for NvModStatus {
    #[inline]
    fn from(_: BytesSinkError) -> Self {
        Self::Codec
    }
}

impl From<DecodeError> for NvModStatus {
    #[inline]
    fn from(_: DecodeError) -> Self {
        Self::Codec
    }
}

impl From<CodecError> for NvModStatus {
    #[inline]
    fn from(_: CodecError) -> Self {
        Self::Codec
    }
}

/// Single source of truth for the bidirectional mapping between [`NvModStatus`] and
/// [`TransportError`] unit variants.
macro_rules! impl_mod_status_transport_conversions {
    ($( $status:ident <-> $transport:ident ),+ $(,)?) => {
        impl From<NvModStatus> for TransportError {
            #[inline]
            fn from(status: NvModStatus) -> Self {
                match status {
                    $( NvModStatus::$status => Self::$transport, )+
                    NvModStatus::InvalidArg => Self::Invalid(status.label().to_owned()),
                    NvModStatus::IoError => Self::Io(status.label().to_owned()),
                    other => Self::Status(other.as_i32()),
                }
            }
        }

        impl From<TransportError> for NvModStatus {
            #[inline]
            fn from(err: TransportError) -> Self {
                match err {
                    $( TransportError::$transport => Self::$status, )+
                    TransportError::Invalid(_) => Self::InvalidArg,
                    TransportError::Io(_) => Self::IoError,
                    TransportError::BufferOverflow { .. } | TransportError::Codec(_) => Self::Codec,
                    TransportError::Status(code) => Self::from_i32(code).or_codec_err(),
                    TransportError::Internal(_) => Self::InternalError,
                }
            }
        }
    };
}

impl_mod_status_transport_conversions! {
    Unsupported <-> Unsupported,
    PermissionDenied <-> PermissionDenied,
    NotFound <-> NotFound,
    Cancelled <-> Cancelled,
}

nativeview_abi_macros::abi_callbacks! {
    pub(crate) const SINK_ABI_CALLBACKS;

    /// Synchronous call-scoped borrowed byte-sink callback (`(user_ctx, ptr, len)`).
    pub type NvBytesSink =
        unsafe extern "C" fn(user_ctx: *mut c_void, ptr: *const u8, len: usize);

    /// Asynchronous completion callback delivering `(request_id, status, ptr, len)` at most once.
    pub type NvAsyncBytesDone = unsafe extern "C" fn(
        user_ctx: *mut c_void,
        request_id: u64,
        status: i32,
        ptr: *const u8,
        len: usize,
    );

    /// Host cancellation callback invoked when an in-flight direct async call is cancelled or its
    /// surface generation reloads/tears down.
    pub type NvDirectCancelFn = unsafe extern "C" fn(
        host_ctx: *mut c_void,
        surface: NvSurfaceToken,
        request_id: u64,
    );

    /// Host teardown callback invoked when a surface is deactivated, reloaded, or destroyed
    /// (`surface_scoped = true` modules only).
    pub type NvDirectSurfaceTeardownFn = unsafe extern "C" fn(
        host_ctx: *mut c_void,
        surface: NvSurfaceToken,
    );

    /// Non-reloaded push-event ingress callback registered by `nativeview-runtime`'s `DirectEventHub`.
    pub type NvDirectEventSinkFn = unsafe extern "C" fn(
        sink_ctx: *mut c_void,
        target: NvSurfaceToken,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        ptr: *const u8,
        len: usize,
    ) -> i32;

    /// Registers a `NvMod<Name>HostOps` table in the non-reloaded host registry.
    pub type NvDirectRegisterOpsFn = unsafe extern "C" fn(
        interface_id: InterfaceId,
        schema_hash: u64,
        ops: *const c_void,
        ops_size: usize,
    ) -> i32;

    /// Unregisters a previously registered `NvMod<Name>HostOps` table from the non-reloaded
    /// host registry (returns `1` if removed, `0` otherwise).
    pub type NvDirectUnregisterOpsFn = unsafe extern "C" fn(
        interface_id: InterfaceId,
        schema_hash: u64,
        ops: *const c_void,
    ) -> u32;

    /// Resolves a registered `NvMod<Name>HostOps` pointer by `(interface_id, schema_hash)`.
    pub type NvDirectGetHostOpsFn = unsafe extern "C" fn(
        env_ctx: *mut c_void,
        interface_id: InterfaceId,
        schema_hash: u64,
        expected_size: usize,
    ) -> *const c_void;

    /// Allocates a generation-tagged request ID in the non-reloaded `DirectAsyncSlab` (`0` = full).
    pub type NvDirectAllocAsyncFn = unsafe extern "C" fn(
        env_ctx: *mut c_void,
        surface: NvSurfaceToken,
        local_req_id: u64,
        cancel_fn: Option<NvDirectCancelFn>,
        cancel_ctx: *mut c_void,
    ) -> u64;

    /// Cancels a generation-tagged request ID in the non-reloaded `DirectAsyncSlab`.
    pub type NvDirectCancelAsyncFn =
        unsafe extern "C" fn(env_ctx: *mut c_void, request_id: u64) -> i32;

    /// Triggers the surface's coalesced `WakeBridge` from a direct-FFI client.
    pub type NvDirectWakeFn = unsafe extern "C" fn(env_ctx: *mut c_void);

    /// Type-erased wire-to-direct bridge function translating canonical wire request bytes to a
    /// direct `NvMod<Name>HostOps` call (used by `nv pair` thin clients without module crate deps).
    pub type NvDirectWireBridgeFn = unsafe extern "C" fn(
        ops: *const c_void,
        surface: NvSurfaceToken,
        request_id: u64,
        method_id: u32,
        req_ptr: *const u8,
        req_len: usize,
        on_done: NvAsyncBytesDone,
        done_ctx: *mut c_void,
    ) -> i32;

    /// Registers a `wire_to_direct_<snake>` bridge function in the non-reloaded global registry.
    pub type NvDirectRegisterWireBridgeFn = unsafe extern "C" fn(
        interface_id: InterfaceId,
        schema_hash: u64,
        bridge_fn: NvDirectWireBridgeFn,
    ) -> i32;
}

/// Fixed 24-byte header at offset `0` of every generated `NvMod<Name>HostOps` C struct.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NvAbi)]
#[nativeview_abi(name = "NvDirectOpsHeader", size = 24)]
pub struct DirectOpsHeader {
    /// Direct-FFI ABI version (must equal [`NV_DIRECT_ABI_VERSION`]).
    #[nativeview_abi(offset = 0)]
    pub abi_version: u32,
    /// Total byte size of the enclosing `NvMod<Name>HostOps` struct.
    #[nativeview_abi(offset = 4)]
    pub struct_size: u32,
    /// Module capability interface identifier.
    #[nativeview_abi(offset = 8, c_type = "NvInterfaceId")]
    pub interface_id: InterfaceId,
    /// Header flags (`NV_DIRECT_OPS_FLAG_*`; unknown bits are rejected).
    #[nativeview_abi(offset = 12)]
    pub reserved: u32,
    /// Compile-time XXH64 schema fingerprint of the module's Direct-FFI spec.
    #[nativeview_abi(offset = 16)]
    pub schema_hash: u64,
}

impl DirectOpsHeader {
    /// Safely reads only the 24-byte [`DirectOpsHeader`] prefix of `ops` (after verifying non-null
    /// and header alignment) and checks `abi_version`, `struct_size >= expected_size`,
    /// `interface_id`, and `schema_hash` before any caller dereferences the full ops struct.
    ///
    /// # Safety
    /// When `ops` is non-null and aligned to [`DirectOpsHeader`], at least 24 bytes at `ops` must
    /// be readable.
    #[must_use]
    #[inline]
    pub unsafe fn validate_prefix(
        ops: *const c_void,
        interface_id: InterfaceId,
        schema_hash: u64,
        expected_size: usize,
    ) -> bool {
        if ops.is_null() || !ops.cast::<Self>().is_aligned() {
            return false;
        }
        // SAFETY: Caller guarantees at least `size_of::<DirectOpsHeader>()` readable bytes.
        let hdr = unsafe { *ops.cast::<Self>() };
        hdr.abi_version == NV_DIRECT_ABI_VERSION
            && (hdr.struct_size as usize) >= expected_size
            && hdr.interface_id == interface_id
            && hdr.schema_hash == schema_hash
    }

    /// Validates `hdr.reserved` flag bits and, when [`NV_DIRECT_OPS_FLAG_SURFACE_SCOPED`] is set,
    /// extracts the `on_surface_teardown` callback at `offset = 24 + sizeof(void*)`.
    ///
    /// # Safety
    /// `ops` must be non-null, aligned to `DirectOpsHeader`, and readable for `ops_size` bytes.
    #[inline]
    pub(super) unsafe fn extract_surface_teardown_fn(
        self,
        ops: *const c_void,
        ops_size: usize,
    ) -> Result<Option<NvDirectSurfaceTeardownFn>, NvModStatus> {
        if (self.reserved & !NV_DIRECT_OPS_FLAG_SURFACE_SCOPED) != 0 {
            return Err(NvModStatus::InvalidArg);
        }
        if (self.reserved & NV_DIRECT_OPS_FLAG_SURFACE_SCOPED) == 0 {
            return Ok(None);
        }
        let td_offset = size_of::<Self>() + size_of::<*const c_void>();
        if ops_size < td_offset + size_of::<Option<NvDirectSurfaceTeardownFn>>() {
            return Err(NvModStatus::InvalidArg);
        }
        // SAFETY: `ops` is valid for `ops_size` bytes and `td_offset` is pointer-aligned (`24 + PTR`).
        let td_ptr = unsafe { ops.cast::<u8>().add(td_offset) }.cast::<Option<NvDirectSurfaceTeardownFn>>();
        if !td_ptr.is_aligned() {
            return Err(NvModStatus::InvalidArg);
        }
        // SAFETY: Checked bounds and alignment above.
        Ok(unsafe { *td_ptr })
    }
}

/// Non-reloaded push-event sink handed to native hosts to emit typed `#[event]` payloads.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 16)]
pub struct NvDirectEventSink {
    /// Opaque runtime sink context pointer forwarded to `emit_fn`.
    #[nativeview_abi(offset64 = 0)]
    pub sink_ctx: *mut c_void,
    /// Optional non-reloaded event ingress function pointer.
    #[nativeview_abi(offset64 = 8)]
    pub emit_fn: Option<NvDirectEventSinkFn>,
}

// SAFETY: `NvDirectEventSink` holds a host-synchronized opaque context pointer and static C fn.
unsafe impl Send for NvDirectEventSink {}
// SAFETY: `NvDirectEventSink` is safe to invoke concurrently from any host thread.
unsafe impl Sync for NvDirectEventSink {}

impl NvDirectEventSink {
    /// Empty no-op event sink (`sink_ctx = null`, `emit_fn = None`).
    pub const EMPTY: Self = Self {
        sink_ctx: core::ptr::null_mut(),
        emit_fn: None,
    };

    /// Emits one event payload through this sink, canonicalizing `target` and normalizing empty
    /// slices to `(NULL, 0)`.
    #[inline]
    pub fn emit_bytes(
        self,
        target: NvSurfaceToken,
        service_id: HostServiceId,
        event_id: u32,
        retained: bool,
        payload: &[u8],
    ) -> NvModStatus {
        let Some(f) = self.emit_fn else {
            return NvModStatus::Unsupported;
        };
        let target = target.canonicalize();
        let flags = if retained {
            NV_DIRECT_EVENT_FLAG_RETAINED
        } else {
            0
        };
        let ptr = crate::slab_ptr(payload);
        // SAFETY: `self.emit` and `self.sink_ctx` satisfy the `NvDirectEventSinkFn` contract.
        let rc = unsafe {
            f(
                self.sink_ctx,
                target,
                service_id,
                event_id,
                flags,
                ptr,
                payload.len(),
            )
        };
        NvModStatus::from_i32(rc)
    }
}

/// Non-reloaded direct-FFI environment bound to an app instance via `NvDirectHostApi::bind_direct_host`.
///
/// Gives reloaded `cdylib` apps lock-free access to registered `NvMod<Name>HostOps` tables and
/// the non-reloaded `DirectAsyncSlab` trampoline without ever passing Rust `ServiceSlots` or
/// `TypeId`s across `dlopen`.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 64)]
pub struct NvDirectHostEnv {
    /// Direct-FFI ABI version (must equal [`NV_DIRECT_ABI_VERSION`]).
    #[nativeview_abi(offset = 0)]
    pub abi_version: u32,
    /// Exact byte size of `NvDirectHostEnv`.
    #[nativeview_abi(offset = 4)]
    pub struct_size: u32,
    /// Generation-tagged token identifying the active surface binding.
    #[nativeview_abi(offset = 8, c_type = "NvSurfaceToken")]
    pub surface: NvSurfaceToken,
    /// Opaque runtime environment pointer passed to callbacks below.
    #[nativeview_abi(offset64 = 16)]
    pub env_ctx: *mut c_void,
    /// Optional host-ops table lookup callback.
    #[nativeview_abi(offset64 = 24)]
    pub get_host_ops: Option<NvDirectGetHostOpsFn>,
    /// Optional async completion slot allocator in `DirectAsyncSlab`.
    #[nativeview_abi(offset64 = 32)]
    pub alloc_async_slot: Option<NvDirectAllocAsyncFn>,
    /// Optional async completion slot canceller in `DirectAsyncSlab`.
    #[nativeview_abi(offset64 = 40)]
    pub cancel_async_slot: Option<NvDirectCancelAsyncFn>,
    /// Optional non-reloaded async completion trampoline passed to host ops.
    #[nativeview_abi(offset64 = 48)]
    pub async_done: Option<NvAsyncBytesDone>,
    /// Optional coalesced host wake callback.
    #[nativeview_abi(offset64 = 56)]
    pub wake: Option<NvDirectWakeFn>,
}

// SAFETY: `NvDirectHostEnv` carries non-reloaded runtime function pointers and an opaque token.
unsafe impl Send for NvDirectHostEnv {}
// SAFETY: `NvDirectHostEnv` callbacks are thread-safe or owner-thread-checked by `nativeview-runtime`.
unsafe impl Sync for NvDirectHostEnv {}

impl NvDirectHostEnv {
    /// Empty unbound direct-host environment with valid header version/size and null callbacks.
    pub const EMPTY: Self = Self {
        abi_version: NV_DIRECT_ABI_VERSION,
        struct_size: size_of::<Self>() as u32,
        surface: NvSurfaceToken::NULL,
        env_ctx: core::ptr::null_mut(),
        get_host_ops: None,
        alloc_async_slot: None,
        cancel_async_slot: None,
        async_done: None,
        wake: None,
    };

    /// Validates alignment and the 8-byte `(abi_version, struct_size)` prefix BEFORE reading the
    /// full [`NvDirectHostEnv`] struct from a foreign C pointer.
    ///
    /// # Safety
    /// When `env` is non-null and properly aligned, at least the 8-byte `(abi_version, struct_size)`
    /// prefix must be readable, and when `struct_size >= size_of::<Self>()` the full struct must
    /// be readable.
    #[must_use]
    #[inline]
    pub unsafe fn from_raw_checked(env: *const Self) -> Option<Self> {
        if env.is_null() || !env.is_aligned() {
            return None;
        }
        // SAFETY: Alignment of `Self` >= alignment of `u32`, and caller guarantees the 8-byte prefix is readable.
        let prefix = unsafe { *env.cast::<[u32; 2]>() };
        if prefix[0] != NV_DIRECT_ABI_VERSION || (prefix[1] as usize) < size_of::<Self>() {
            return None;
        }
        // SAFETY: Prefix confirmed `struct_size >= size_of::<Self>()` and pointer is aligned.
        Some(unsafe { *env })
    }

    /// Returns `true` when `other` carries the exact same ABI header, `SurfaceToken`, `env_ctx`
    /// pointer, and direct-host callback pointers.
    #[must_use]
    #[inline]
    pub fn same_binding(&self, other: &Self) -> bool {
        self.abi_version == other.abi_version
            && self.struct_size == other.struct_size
            && self.surface == other.surface
            && core::ptr::eq(self.env_ctx, other.env_ctx)
            && self.get_host_ops.map(|f| f as usize) == other.get_host_ops.map(|f| f as usize)
            && self.alloc_async_slot.map(|f| f as usize)
                == other.alloc_async_slot.map(|f| f as usize)
            && self.cancel_async_slot.map(|f| f as usize)
                == other.cancel_async_slot.map(|f| f as usize)
            && self.async_done.map(|f| f as usize) == other.async_done.map(|f| f as usize)
            && self.wake.map(|f| f as usize) == other.wake.map(|f| f as usize)
    }

    /// Invokes this environment's coalesced host wake callback, if present.
    ///
    /// # Safety
    /// The caller must guarantee `self.env_ctx` is still live (i.e. before `bind_direct_host(None)`
    /// returns).
    #[inline]
    pub unsafe fn wake_host(&self) {
        if let Some(wake_fn) = self.wake {
            // SAFETY: Caller upholds `self.env_ctx` liveness for the duration of the call.
            unsafe { wake_fn(self.env_ctx) };
        }
    }

    /// Cancels every host runtime slab slot recorded in `table` against this environment and then
    /// drops all pending local continuations.
    ///
    /// # Safety
    /// The caller must guarantee `self.env_ctx` is still live (e.g. during `bind_direct_host(None)`
    /// or before an A->B rebind finishes).
    pub unsafe fn cancel_async_slots(&self, table: &crate::LocalAsyncTable) {
        if let Some(cancel_fn) = self.cancel_async_slot {
            for slab_id in table.drain_slab_ids() {
                // SAFETY: Caller upholds `self.env_ctx` liveness for each cancellation call.
                unsafe { cancel_fn(self.env_ctx, slab_id) };
            }
        }
        table.clear();
    }

    /// Resolves a registered `NvMod<Name>HostOps` pointer matching `(interface_id, schema_hash)`
    /// and `size_of::<T>()` from this environment.
    #[inline]
    pub fn resolve_ops<T>(&self, interface_id: InterfaceId, schema_hash: u64) -> Option<*const T> {
        if self.abi_version != NV_DIRECT_ABI_VERSION
            || (self.struct_size as usize) < size_of::<Self>()
        {
            return None;
        }
        let f = self.get_host_ops?;
        // SAFETY: `self.get_host_ops` validates `interface_id`, `schema_hash`, and `size_of::<T>()`.
        let ptr = unsafe { f(self.env_ctx, interface_id, schema_hash, size_of::<T>()) };
        if ptr.is_null() || !ptr.cast::<T>().is_aligned() {
            return None;
        }
        Some(ptr.cast::<T>())
    }
}

/// Optional Direct-First host environment & owner-thread completion/event delivery interface
/// (`NV_IFACE_DIRECT_HOST = 6`).
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(interface = NV_IFACE_DIRECT_HOST)]
pub struct NvDirectHostApi {
    /// Binds the non-reloaded [`NvDirectHostEnv`] to `handle` (null clears and drains).
    pub bind_direct_host:
        unsafe extern "C" fn(handle: NvAppHandle, env: *const NvDirectHostEnv),
    /// Delivers a completed async direct-FFI reply on the owner thread; returns dirty bitmask.
    pub dispatch_direct_completion: unsafe extern "C" fn(
        handle: NvAppHandle,
        local_req_id: u64,
        status: i32,
        ptr: *const u8,
        len: usize,
    ) -> u32,
    /// Delivers a direct-FFI host push event on the owner thread; returns dirty bitmask.
    pub dispatch_direct_event: unsafe extern "C" fn(
        handle: NvAppHandle,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        ptr: *const u8,
        len: usize,
    ) -> u32,
}

const _: () = {
    const PTR: usize = size_of::<*const ()>();
    assert!(size_of::<DirectOpsHeader>() == 24);
    assert!(offset_of!(DirectOpsHeader, abi_version) == 0);
    assert!(offset_of!(DirectOpsHeader, struct_size) == 4);
    assert!(offset_of!(DirectOpsHeader, interface_id) == 8);
    assert!(offset_of!(DirectOpsHeader, reserved) == 12);
    assert!(offset_of!(DirectOpsHeader, schema_hash) == 16);
    assert!(size_of::<NvDirectEventSink>() == 2 * PTR);
    assert!(offset_of!(NvDirectEventSink, sink_ctx) == 0);
    assert!(offset_of!(NvDirectEventSink, emit_fn) == PTR);
    assert!(size_of::<NvDirectHostEnv>() == 16 + 6 * PTR);
    assert!(offset_of!(NvDirectHostEnv, surface) == 8);
    assert!(offset_of!(NvDirectHostEnv, env_ctx) == 16);
    assert!(offset_of!(NvDirectHostEnv, get_host_ops) == 16 + PTR);
    assert!(offset_of!(NvDirectHostEnv, alloc_async_slot) == 16 + 2 * PTR);
    assert!(offset_of!(NvDirectHostEnv, cancel_async_slot) == 16 + 3 * PTR);
    assert!(offset_of!(NvDirectHostEnv, async_done) == 16 + 4 * PTR);
    assert!(offset_of!(NvDirectHostEnv, wake) == 16 + 5 * PTR);
};
