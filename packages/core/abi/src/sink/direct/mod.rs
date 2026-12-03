//! Wire-free Direct-First Hybrid FFI C-ABI types: [`NveModStatus`], [`DirectOpsHeader`],
//! [`NveDirectEventSink`], [`NveDirectHostEnv`], [`NveDirectHostApi`] (`NVE_IFACE_DIRECT_HOST = 6`),
//! and colocated `abi_consts!` / `abi_callbacks!` descriptors emitted into every host runtime.

use core::ffi::c_void;
use core::fmt;
use core::mem::{align_of, offset_of, size_of};

use nve_abi_macros::{NveAbi, NveCodec, ReprEnum};
use nve_codec::{CodecError, TransportError};

pub(super) mod async_call;
pub(super) mod client;
pub(super) mod event;

use super::{BytesSinkError, SurfaceToken as NveSurfaceToken};
use crate::ffi::NveAppHandle;
use crate::host::{HostServiceId, NveHostStatus};
use crate::id::InterfaceId;
use crate::DecodeError;

/// Modular interface ID for the optional Direct-First host environment interface
/// (`const NveDirectHostApi*`).
pub const NVE_IFACE_DIRECT_HOST: InterfaceId = InterfaceId(6);

nve_abi_macros::abi_consts! {
    pub(crate) const SINK_ABI_CONSTS;

    /// ABI version stamped into `NveMod*HostOps::abi_version` and `NveDirectHostEnv::abi_version`.
    pub const NVE_DIRECT_ABI_VERSION: u32 = 1;
    /// Flag bit on `NveDirectEventSinkFn` marking a `#[event(retained)]` snapshot payload.
    pub const NVE_DIRECT_EVENT_FLAG_RETAINED: u32 = 1 << 0;
    /// Flag bit on `DirectOpsHeader::reserved` marking a `surface_scoped = true` host-ops table
    /// carrying `on_surface_teardown: Option<NveDirectSurfaceTeardownFn>` right after `host_ctx`.
    pub const NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED: u32 = 1 << 0;
}

/// Signed status codes returned by Direct-First Hybrid FFI functions and host ops:
/// - `0` (`Ok`): success (or `Ok(Some(v))` for `Result<Option<T>, E>`)
/// - `1` (`OkNone`): `Ok(None)` for `Result<Option<T>, E>` (zero extra parameters or framing bytes)
/// - `< 0`: error (`-2..-8` locked identical to [`NveHostStatus`])
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NveAbi, ReprEnum, NveCodec)]
#[nve_abi(c_prefix = "NVE_MOD_")]
#[repr_enum(fallback = InternalError)]
pub enum NveModStatus {
    Ok = 0,
    OkNone = 1,
    ErrMessage = -1,
    Unsupported = -2,
    PermissionDenied = -3,
    InvalidArg = -4,
    NotFound = -5,
    Cancelled = -6,
    IoError = -7,
    InternalError = -8,
    SchemaMismatch = -9,
    NullHandle = -10,
    Codec = -11,
}

const _: () = {
    assert!(size_of::<NveModStatus>() == 4);
    assert!(align_of::<NveModStatus>() == 4);
    assert!(NveModStatus::Unsupported as i32 == NveHostStatus::Unsupported as i32);
    assert!(NveModStatus::PermissionDenied as i32 == NveHostStatus::PermissionDenied as i32);
    assert!(NveModStatus::InvalidArg as i32 == NveHostStatus::InvalidArg as i32);
    assert!(NveModStatus::NotFound as i32 == NveHostStatus::NotFound as i32);
    assert!(NveModStatus::Cancelled as i32 == NveHostStatus::Cancelled as i32);
    assert!(NveModStatus::IoError as i32 == NveHostStatus::IoError as i32);
    assert!(NveModStatus::InternalError as i32 == NveHostStatus::InternalError as i32);
};

impl NveModStatus {
    #[must_use]
    #[inline(always)]
    pub const fn is_ok(self) -> bool {
        matches!(self, Self::Ok)
    }

    #[must_use]
    #[inline(always)]
    pub const fn is_ok_none(self) -> bool {
        matches!(self, Self::OkNone)
    }

    #[must_use]
    #[inline(always)]
    pub const fn is_err(self) -> bool {
        (self as i32) < 0
    }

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

    /// Normalizes a status value into an error [`NveModStatus`] (`Ok`/`OkNone` -> [`Self::Codec`]).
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

impl fmt::Display for NveModStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

impl std::error::Error for NveModStatus {}

impl From<BytesSinkError> for NveModStatus {
    #[inline]
    fn from(_: BytesSinkError) -> Self {
        Self::Codec
    }
}

impl From<DecodeError> for NveModStatus {
    #[inline]
    fn from(_: DecodeError) -> Self {
        Self::Codec
    }
}

impl From<CodecError> for NveModStatus {
    #[inline]
    fn from(_: CodecError) -> Self {
        Self::Codec
    }
}

/// Single source of truth for the bidirectional mapping between [`NveModStatus`] and
/// [`TransportError`] unit variants.
macro_rules! impl_mod_status_transport_conversions {
    ($( $status:ident <-> $transport:ident ),+ $(,)?) => {
        impl From<NveModStatus> for TransportError {
            #[inline]
            fn from(status: NveModStatus) -> Self {
                match status {
                    $( NveModStatus::$status => Self::$transport, )+
                    NveModStatus::InvalidArg => Self::Invalid(status.label().to_owned()),
                    NveModStatus::IoError => Self::Io(status.label().to_owned()),
                    other => Self::Status(other.as_i32()),
                }
            }
        }

        impl From<TransportError> for NveModStatus {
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

nve_abi_macros::abi_callbacks! {
    pub(crate) const SINK_ABI_CALLBACKS;

    /// Synchronous call-scoped borrowed byte-sink callback (`(user_ctx, ptr, len)`).
    pub type NveBytesSink =
        unsafe extern "C" fn(user_ctx: *mut c_void, ptr: *const u8, len: usize);

    /// Asynchronous completion callback delivering `(request_id, status, ptr, len)` at most once.
    pub type NveAsyncBytesDone = unsafe extern "C" fn(
        user_ctx: *mut c_void,
        request_id: u64,
        status: i32,
        ptr: *const u8,
        len: usize,
    );

    /// Host cancellation callback invoked when an in-flight direct async call is cancelled or its
    /// surface generation reloads/tears down.
    pub type NveDirectCancelFn = unsafe extern "C" fn(
        host_ctx: *mut c_void,
        surface: NveSurfaceToken,
        request_id: u64,
    );

    /// Host teardown callback invoked when a surface is deactivated, reloaded, or destroyed
    /// (`surface_scoped = true` modules only).
    pub type NveDirectSurfaceTeardownFn = unsafe extern "C" fn(
        host_ctx: *mut c_void,
        surface: NveSurfaceToken,
    );

    /// Non-reloaded push-event ingress callback registered by `nve-runtime`'s `DirectEventHub`.
    pub type NveDirectEventSinkFn = unsafe extern "C" fn(
        sink_ctx: *mut c_void,
        target: NveSurfaceToken,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        ptr: *const u8,
        len: usize,
    ) -> i32;

    /// Registers a `NveMod<Name>HostOps` table in the non-reloaded host registry.
    pub type NveDirectRegisterOpsFn = unsafe extern "C" fn(
        interface_id: InterfaceId,
        schema_hash: u64,
        ops: *const c_void,
        ops_size: usize,
    ) -> i32;

    /// Unregisters a previously registered `NveMod<Name>HostOps` table from the non-reloaded
    /// host registry (returns `1` if removed, `0` otherwise).
    pub type NveDirectUnregisterOpsFn = unsafe extern "C" fn(
        interface_id: InterfaceId,
        schema_hash: u64,
        ops: *const c_void,
    ) -> u32;

    /// Resolves a registered `NveMod<Name>HostOps` pointer by `(interface_id, schema_hash)`.
    pub type NveDirectGetHostOpsFn = unsafe extern "C" fn(
        env_ctx: *mut c_void,
        interface_id: InterfaceId,
        schema_hash: u64,
        expected_size: usize,
    ) -> *const c_void;

    /// Allocates a generation-tagged request ID in the non-reloaded `DirectAsyncSlab` (`0` = full).
    pub type NveDirectAllocAsyncFn = unsafe extern "C" fn(
        env_ctx: *mut c_void,
        surface: NveSurfaceToken,
        local_req_id: u64,
        cancel_fn: Option<NveDirectCancelFn>,
        cancel_ctx: *mut c_void,
    ) -> u64;

    /// Cancels a generation-tagged request ID in the non-reloaded `DirectAsyncSlab`.
    pub type NveDirectCancelAsyncFn =
        unsafe extern "C" fn(env_ctx: *mut c_void, request_id: u64) -> i32;

    /// Triggers the surface's coalesced `WakeBridge` from a direct-FFI client.
    pub type NveDirectWakeFn = unsafe extern "C" fn(env_ctx: *mut c_void);

    /// Type-erased wire-to-direct bridge function translating canonical wire request bytes to a
    /// direct `NveMod<Name>HostOps` call (used by `nve pair` thin clients without module crate deps).
    pub type NveDirectWireBridgeFn = unsafe extern "C" fn(
        ops: *const c_void,
        surface: NveSurfaceToken,
        request_id: u64,
        method_id: u32,
        req_ptr: *const u8,
        req_len: usize,
        on_done: NveAsyncBytesDone,
        done_ctx: *mut c_void,
    ) -> i32;

    /// Registers a `wire_to_direct_<snake>` bridge function in the non-reloaded global registry.
    pub type NveDirectRegisterWireBridgeFn = unsafe extern "C" fn(
        interface_id: InterfaceId,
        schema_hash: u64,
        bridge_fn: NveDirectWireBridgeFn,
    ) -> i32;
}

/// Fixed 24-byte header at offset `0` of every generated `NveMod<Name>HostOps` C struct.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NveAbi)]
#[nve_abi(name = "NveDirectOpsHeader", size = 24)]
pub struct DirectOpsHeader {
    #[nve_abi(offset = 0)]
    pub abi_version: u32,
    #[nve_abi(offset = 4)]
    pub struct_size: u32,
    #[nve_abi(offset = 8, c_type = "NveInterfaceId")]
    pub interface_id: InterfaceId,
    #[nve_abi(offset = 12)]
    pub reserved: u32,
    #[nve_abi(offset = 16)]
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
        hdr.abi_version == NVE_DIRECT_ABI_VERSION
            && (hdr.struct_size as usize) >= expected_size
            && hdr.interface_id == interface_id
            && hdr.schema_hash == schema_hash
    }

    /// Validates `hdr.reserved` flag bits and, when [`NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED`] is set,
    /// extracts the `on_surface_teardown` callback at `offset = 24 + sizeof(void*)`.
    ///
    /// # Safety
    /// `ops` must be non-null, aligned to `DirectOpsHeader`, and readable for `ops_size` bytes.
    #[inline]
    pub(super) unsafe fn extract_surface_teardown_fn(
        self,
        ops: *const c_void,
        ops_size: usize,
    ) -> Result<Option<NveDirectSurfaceTeardownFn>, NveModStatus> {
        if (self.reserved & !NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED) != 0 {
            return Err(NveModStatus::InvalidArg);
        }
        if (self.reserved & NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED) == 0 {
            return Ok(None);
        }
        let td_offset = size_of::<Self>() + size_of::<*const c_void>();
        if ops_size < td_offset + size_of::<Option<NveDirectSurfaceTeardownFn>>() {
            return Err(NveModStatus::InvalidArg);
        }
        // SAFETY: `ops` is valid for `ops_size` bytes and `td_offset` is pointer-aligned (`24 + PTR`).
        let td_ptr = unsafe { ops.cast::<u8>().add(td_offset) }.cast::<Option<NveDirectSurfaceTeardownFn>>();
        if !td_ptr.is_aligned() {
            return Err(NveModStatus::InvalidArg);
        }
        // SAFETY: Checked bounds and alignment above.
        Ok(unsafe { *td_ptr })
    }
}

/// Non-reloaded push-event sink handed to native hosts to emit typed `#[event]` payloads.
#[repr(C)]
#[derive(Debug, Clone, Copy, NveAbi)]
#[nve_abi(size_64 = 16)]
pub struct NveDirectEventSink {
    #[nve_abi(offset64 = 0)]
    pub sink_ctx: *mut c_void,
    #[nve_abi(offset64 = 8)]
    pub emit_fn: Option<NveDirectEventSinkFn>,
}

// SAFETY: `NveDirectEventSink` holds a host-synchronized opaque context pointer and static C fn.
unsafe impl Send for NveDirectEventSink {}
// SAFETY: `NveDirectEventSink` is safe to invoke concurrently from any host thread.
unsafe impl Sync for NveDirectEventSink {}

impl NveDirectEventSink {
    pub const EMPTY: Self = Self {
        sink_ctx: core::ptr::null_mut(),
        emit_fn: None,
    };

    /// Emits one event payload through this sink, canonicalizing `target` and normalizing empty
    /// slices to `(NULL, 0)`.
    #[inline]
    pub fn emit_bytes(
        self,
        target: NveSurfaceToken,
        service_id: HostServiceId,
        event_id: u32,
        retained: bool,
        payload: &[u8],
    ) -> NveModStatus {
        let Some(f) = self.emit_fn else {
            return NveModStatus::Unsupported;
        };
        let target = target.canonicalize();
        let flags = if retained {
            NVE_DIRECT_EVENT_FLAG_RETAINED
        } else {
            0
        };
        let ptr = crate::slab_ptr(payload);
        // SAFETY: `self.emit` and `self.sink_ctx` satisfy the `NveDirectEventSinkFn` contract.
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
        NveModStatus::from_i32(rc)
    }
}

/// Non-reloaded direct-FFI environment bound to an app instance via `NveDirectHostApi::bind_direct_host`.
///
/// Gives reloaded `cdylib` apps lock-free access to registered `NveMod<Name>HostOps` tables and
/// the non-reloaded `DirectAsyncSlab` trampoline without ever passing Rust `ServiceSlots` or
/// `TypeId`s across `dlopen`.
#[repr(C)]
#[derive(Debug, Clone, Copy, NveAbi)]
#[nve_abi(size_64 = 64)]
pub struct NveDirectHostEnv {
    #[nve_abi(offset = 0)]
    pub abi_version: u32,
    #[nve_abi(offset = 4)]
    pub struct_size: u32,
    #[nve_abi(offset = 8, c_type = "NveSurfaceToken")]
    pub surface: NveSurfaceToken,
    #[nve_abi(offset64 = 16)]
    pub env_ctx: *mut c_void,
    #[nve_abi(offset64 = 24)]
    pub get_host_ops: Option<NveDirectGetHostOpsFn>,
    #[nve_abi(offset64 = 32)]
    pub alloc_async_slot: Option<NveDirectAllocAsyncFn>,
    #[nve_abi(offset64 = 40)]
    pub cancel_async_slot: Option<NveDirectCancelAsyncFn>,
    #[nve_abi(offset64 = 48)]
    pub async_done: Option<NveAsyncBytesDone>,
    #[nve_abi(offset64 = 56)]
    pub wake: Option<NveDirectWakeFn>,
}

// SAFETY: `NveDirectHostEnv` carries non-reloaded runtime function pointers and an opaque token.
unsafe impl Send for NveDirectHostEnv {}
// SAFETY: `NveDirectHostEnv` callbacks are thread-safe or owner-thread-checked by `nve-runtime`.
unsafe impl Sync for NveDirectHostEnv {}

impl NveDirectHostEnv {
    pub const EMPTY: Self = Self {
        abi_version: NVE_DIRECT_ABI_VERSION,
        struct_size: size_of::<Self>() as u32,
        surface: NveSurfaceToken::NULL,
        env_ctx: core::ptr::null_mut(),
        get_host_ops: None,
        alloc_async_slot: None,
        cancel_async_slot: None,
        async_done: None,
        wake: None,
    };

    /// Validates alignment and the 8-byte `(abi_version, struct_size)` prefix BEFORE reading the
    /// full [`NveDirectHostEnv`] struct from a foreign C pointer.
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
        if prefix[0] != NVE_DIRECT_ABI_VERSION || (prefix[1] as usize) < size_of::<Self>() {
            return None;
        }
        // SAFETY: Prefix confirmed `struct_size >= size_of::<Self>()` and pointer is aligned.
        Some(unsafe { *env })
    }

    /// Resolves a registered `NveMod<Name>HostOps` pointer matching `(interface_id, schema_hash)`
    /// and `size_of::<T>()` from this environment.
    #[inline]
    pub fn resolve_ops<T>(&self, interface_id: InterfaceId, schema_hash: u64) -> Option<*const T> {
        if self.abi_version != NVE_DIRECT_ABI_VERSION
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
/// (`NVE_IFACE_DIRECT_HOST = 6`).
#[repr(C)]
#[derive(Debug, Clone, Copy, NveAbi)]
#[nve_abi(interface = NVE_IFACE_DIRECT_HOST)]
pub struct NveDirectHostApi {
    pub bind_direct_host:
        unsafe extern "C" fn(handle: NveAppHandle, env: *const NveDirectHostEnv),
    pub dispatch_direct_completion: unsafe extern "C" fn(
        handle: NveAppHandle,
        local_req_id: u64,
        status: i32,
        ptr: *const u8,
        len: usize,
    ) -> u32,
    pub dispatch_direct_event: unsafe extern "C" fn(
        handle: NveAppHandle,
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
    assert!(size_of::<NveDirectEventSink>() == 2 * PTR);
    assert!(offset_of!(NveDirectEventSink, sink_ctx) == 0);
    assert!(offset_of!(NveDirectEventSink, emit_fn) == PTR);
    assert!(size_of::<NveDirectHostEnv>() == 16 + 6 * PTR);
    assert!(offset_of!(NveDirectHostEnv, surface) == 8);
    assert!(offset_of!(NveDirectHostEnv, env_ctx) == 16);
    assert!(offset_of!(NveDirectHostEnv, get_host_ops) == 16 + PTR);
    assert!(offset_of!(NveDirectHostEnv, alloc_async_slot) == 16 + 2 * PTR);
    assert!(offset_of!(NveDirectHostEnv, cancel_async_slot) == 16 + 3 * PTR);
    assert!(offset_of!(NveDirectHostEnv, async_done) == 16 + 4 * PTR);
    assert!(offset_of!(NveDirectHostEnv, wake) == 16 + 5 * PTR);
};
