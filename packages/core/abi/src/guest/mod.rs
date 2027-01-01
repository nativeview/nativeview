//! Shared `nv_guest` v1 WASM ABI constants, header, lossless bit-packed tick outcome, compact
//! binary codecs, and runtime guest environment hooks shared single-sourced between the host
//! (`guest-wasm`) and guest (`engine` `export_nv_wasm_app!`).

mod codec;
mod env;

use core::mem::{align_of, offset_of, size_of};

use nativeview_abi_macros::NvAbi;
use nativeview_codec::CodecError;

use crate::runtime::{
    NV_SETTLED_PARAMS, NV_SETTLED_RECT, NV_SETTLED_TRANSFORM, NV_SETTLED_TYPOGRAPHY,
    NV_SETTLED_VISUAL, NV_TICK_DEMAND_AFTER_MS, NV_TICK_DEMAND_IDLE, NV_TICK_DEMAND_NEXT_FRAME,
};

pub use codec::{
    decode_pointer_captures, decode_pointer_captures_with, decode_publish_overrides,
    decode_publish_overrides_with, encode_pointer_captures, encode_publish_overrides,
    GuestPublishOverridesBatch, GuestResourceOverride, ResourceOverrideSlice, NV_GUEST_POINTER_CAPTURE_RECORD_BYTES,
};
pub use env::{
    clear_guest_timer_driver, clear_runtime_color_scheme, clear_runtime_dpr,
    clear_runtime_platform_kind_raw, clear_runtime_platform_os_raw,
    is_guest_timer_driver_registered, next_registered_guest_timer_delay_ms,
    poll_registered_guest_timers, register_guest_timer_driver, replace_thread_platform_kind_raw,
    replace_thread_platform_os_raw, runtime_color_scheme, runtime_dpr, runtime_platform_kind_raw,
    runtime_platform_os_raw, set_runtime_color_scheme, set_runtime_dpr,
    set_runtime_platform_kind_raw, set_runtime_platform_os_raw, set_thread_platform_kind_raw,
    set_thread_platform_os_raw, GuestTimerDriver, RUNTIME_ENV_UNSET,
};

/// Current `nv_guest` WASM ABI version validated via `nv_guest_abi_info` before `nv_guest_create`.
pub const NV_GUEST_ABI_VERSION: u32 = 1;

/// Exact byte length of [`NvGuestAbiInfo`] written by `nv_guest_abi_info(out_ptr)`.
pub const NV_GUEST_ABI_INFO_BYTES: usize = 16;

/// Hard maximum byte size (4 MiB) for synchronous or asynchronous `nv_host_call` request and
/// reply payloads across the WASM guest boundary.
pub const MAX_HOST_RPC_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;

/// Largest `.wasm` guest (16 MiB, decompressed) a Companion downloads and starts. It bounds what an
/// unknown origin can make the app decompress, keep and compile.
pub const MAX_GUEST_WASM_BYTES: usize = 16 * 1024 * 1024;

/// Linear memory a guest gets (64 MiB) unless the host is told otherwise. Growing above it fails,
/// which ends the guest, so a guest gives memory back before (`WasmGuestApp` in `nativeview-engine`).
pub const DEFAULT_GUEST_MEMORY_BYTES: usize = 64 * 1024 * 1024;

/// Distinct positive status code returned by `nv_host_call` when a synchronous reply exceeds the
/// guest's scratch buffer capacity (`resp_cap`).
///
/// Kept strictly distinct from `NvModStatus::Ok` (`0`), `NvModStatus::OkNone` (`1`), and every
/// negative `NvModStatus` error code (including `NvModStatus::ErrMessage = -1`). When returned,
/// the host writes the exact required byte length to `*resp_len_out` and stashes the reply for an
/// immediate non-re-entrant `nv_host_take_reply(resp_ptr, resp_len)` drain.
pub const NV_GUEST_STATUS_BUFFER_TOO_SMALL: i32 = 2;

/// `nv_host_clock_ms(kind)`: monotonic clock in milliseconds since surface start.
pub const NV_HOST_CLOCK_MONOTONIC: u32 = 0;

/// `nv_host_clock_ms(kind)`: UTC wall clock in milliseconds since Unix epoch.
pub const NV_HOST_CLOCK_WALL_UTC: u32 = 1;

/// `nv_host_log(level, ...)`: error log severity.
pub const NV_HOST_LOG_ERROR: u32 = 0;

/// `nv_host_log(level, ...)`: warning log severity.
pub const NV_HOST_LOG_WARN: u32 = 1;

/// `nv_host_log(level, ...)`: informational log severity.
pub const NV_HOST_LOG_INFO: u32 = 2;

/// `nv_host_log(level, ...)`: debug log severity.
pub const NV_HOST_LOG_DEBUG: u32 = 3;

/// `nv_guest_tick(..., phase_flags)`: poll pending guest async tasks.
pub const NV_GUEST_TICK_PHASE_POLL_ASYNC: u32 = 1 << 0;

/// `nv_guest_tick(..., phase_flags)`: advance `app.tick(now_ms)`, guest timer wheel, and guest
/// `AppTickHook`s.
pub const NV_GUEST_TICK_PHASE_FRAME: u32 = 1 << 1;

/// `nv_guest_set_props(..., kind, ...)`: `NvBinValue` map payload (e.g. `route`, `initial_props`).
pub const NV_GUEST_PROPS_BIN_MAP: u32 = 0;

/// `nv_guest_set_props(..., kind, ...)`: ambient `ColorScheme` update (`ptr` = scheme enum).
pub const NV_GUEST_PROPS_COLOR_SCHEME: u32 = 1;

/// `nv_guest_set_props(..., kind, ...)`: serialized state snapshot passed to `restore_state`.
pub const NV_GUEST_PROPS_RESTORE_STATE: u32 = 2;

/// `nv_guest_direct_msg(..., msg_kind, ...)`: Direct-FFI async completion `(local_req_id, status, payload)`.
pub const NV_GUEST_DIRECT_MSG_COMPLETION: u32 = 0;

/// `nv_guest_direct_msg(..., msg_kind, ...)`: Direct-FFI push event `(service_id, event_id, flags, payload)`.
pub const NV_GUEST_DIRECT_MSG_EVENT: u32 = 1;

/// `nv_guest_direct_msg(..., msg_kind, ...)`: canonical `NV_IFACE_HOST = 5` `NVHB` v1 batch
/// (delivers `SERVICE_WINDOW` `SafeAreaInsets` and `KeyboardInsets`).
pub const NV_GUEST_DIRECT_MSG_HOST_BATCH: u32 = 2;

/// Bitmask of every valid `NV_SETTLED_*` channel bit.
pub const NV_SETTLED_ALL_MASK: u32 = NV_SETTLED_VISUAL
    | NV_SETTLED_TRANSFORM
    | NV_SETTLED_TYPOGRAPHY
    | NV_SETTLED_RECT
    | NV_SETTLED_PARAMS;

/// Bit mask for `GuestTickResult` demand kind (`bits 0..2`).
const TICK_KIND_MASK: u64 = 0x3;
/// Bit position of `dirty` inside a packed `nv_guest_tick` return value.
const TICK_DIRTY_BIT: u64 = 1 << 2;
/// Bit position of `has_overrides` inside a packed `nv_guest_tick` return value.
const TICK_HAS_OVERRIDES_BIT: u64 = 1 << 3;
/// Reserved bits `4..8` and `40..64` that must remain zero in a packed `nv_guest_tick` value.
const TICK_RESERVED_MASK: u64 = 0xF0 | (!0u64 << 40);
/// Bit shift of the 32-bit `after_ms` delay inside a packed `nv_guest_tick` value.
const TICK_AFTER_MS_SHIFT: u32 = 8;

/// 16-byte ABI handshake header written by `nv_guest_abi_info(out_ptr)`.
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NvAbi)]
#[nativeview_abi(size = 16)]
pub struct NvGuestAbiInfo {
    /// Guest ABI version (must equal [`NV_GUEST_ABI_VERSION`]).
    #[nativeview_abi(offset = 0)]
    pub abi_version: u32,
    /// Reserved capability flags (`0` in v1).
    #[nativeview_abi(offset = 4)]
    pub flags: u32,
    /// Core table schema fingerprint (`nativeview_tables::tables::core_tables_schema_hash()`).
    #[nativeview_abi(offset = 8)]
    pub table_schema_hash: u64,
}

const _: () = {
    assert!(size_of::<NvGuestAbiInfo>() == NV_GUEST_ABI_INFO_BYTES);
    assert!(align_of::<NvGuestAbiInfo>() == 8);
    assert!(offset_of!(NvGuestAbiInfo, abi_version) == 0);
    assert!(offset_of!(NvGuestAbiInfo, flags) == 4);
    assert!(offset_of!(NvGuestAbiInfo, table_schema_hash) == 8);
};

impl NvGuestAbiInfo {
    /// Constructs a v1 [`NvGuestAbiInfo`] header for `table_schema_hash`.
    #[must_use]
    #[inline]
    pub const fn new(table_schema_hash: u64) -> Self {
        Self {
            abi_version: NV_GUEST_ABI_VERSION,
            flags: 0,
            table_schema_hash,
        }
    }

    /// Encodes this header into its canonical 16-byte little-endian wire representation.
    #[must_use]
    #[inline]
    pub const fn to_le_bytes(self) -> [u8; NV_GUEST_ABI_INFO_BYTES] {
        let v = self.abi_version.to_le_bytes();
        let f = self.flags.to_le_bytes();
        let h = self.table_schema_hash.to_le_bytes();
        [
            v[0], v[1], v[2], v[3], f[0], f[1], f[2], f[3], h[0], h[1], h[2], h[3], h[4], h[5],
            h[6], h[7],
        ]
    }

    /// Decodes a canonical 16-byte little-endian [`NvGuestAbiInfo`] header.
    #[inline]
    pub fn from_le_bytes(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() < NV_GUEST_ABI_INFO_BYTES {
            return Err(CodecError::Truncated {
                needed: NV_GUEST_ABI_INFO_BYTES,
                remaining: bytes.len(),
            });
        }
        if bytes.len() > NV_GUEST_ABI_INFO_BYTES {
            return Err(CodecError::TrailingBytes(bytes.len() - NV_GUEST_ABI_INFO_BYTES));
        }
        let abi_version = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let flags = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        let table_schema_hash = u64::from_le_bytes([
            bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
        ]);
        Ok(Self {
            abi_version,
            flags,
            table_schema_hash,
        })
    }
}

/// Scheduling demand packed inside [`GuestTickResult`] (`nv_guest_tick` return value).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GuestTickDemand {
    /// No pending frame or timed work; host may sleep at 0% CPU.
    #[default]
    Idle,
    /// Guest requires the next vsync frame.
    NextFrame,
    /// Guest requires a tick after `ms` milliseconds (`AfterMs(0)` normalizes to `NextFrame`).
    AfterMs(u32),
}

impl GuestTickDemand {
    /// Normalizes `AfterMs(0)` into [`Self::NextFrame`].
    #[must_use]
    #[inline]
    pub const fn normalize(self) -> Self {
        match self {
            Self::AfterMs(0) => Self::NextFrame,
            other => other,
        }
    }

    /// Combines two demands: `NextFrame` dominates; `AfterMs` keeps the earlier deadline.
    #[must_use]
    #[inline]
    pub const fn merge(self, other: Self) -> Self {
        match (self.normalize(), other.normalize()) {
            (Self::NextFrame, _) | (_, Self::NextFrame) => Self::NextFrame,
            (Self::AfterMs(a), Self::AfterMs(b)) => Self::AfterMs(if a < b { a } else { b }),
            (Self::AfterMs(ms), Self::Idle) | (Self::Idle, Self::AfterMs(ms)) => Self::AfterMs(ms),
            (Self::Idle, Self::Idle) => Self::Idle,
        }
    }

    /// Returns `true` when this demand is [`Self::Idle`].
    #[must_use]
    #[inline]
    pub const fn is_idle(self) -> bool {
        matches!(self, Self::Idle)
    }

    /// Encodes into the core `(NV_TICK_DEMAND_*, next_tick_ms)` pair.
    #[must_use]
    #[inline]
    pub const fn to_abi(self) -> (u32, u32) {
        match self.normalize() {
            Self::Idle => (NV_TICK_DEMAND_IDLE, 0),
            Self::NextFrame => (NV_TICK_DEMAND_NEXT_FRAME, 0),
            Self::AfterMs(ms) => (NV_TICK_DEMAND_AFTER_MS, ms),
        }
    }

    /// Decodes a C ABI [`crate::NvTickOutcome`] into a typed demand.
    #[must_use]
    #[inline]
    pub const fn from_outcome(outcome: crate::NvTickOutcome) -> Option<Self> {
        Self::from_abi(outcome.demand, outcome.next_tick_ms)
    }

    /// Decodes from the core `(NV_TICK_DEMAND_*, next_tick_ms)` pair.
    #[must_use]
    #[inline]
    pub const fn from_abi(kind: u32, next_tick_ms: u32) -> Option<Self> {
        match kind {
            NV_TICK_DEMAND_IDLE => Some(Self::Idle),
            NV_TICK_DEMAND_NEXT_FRAME => Some(Self::NextFrame),
            NV_TICK_DEMAND_AFTER_MS => Some(Self::AfterMs(next_tick_ms).normalize()),
            _ => None,
        }
    }
}

/// Lossless bit-packed return value of `nv_guest_tick(handle, now_ms, phase_flags) -> u64`.
///
/// Layout:
/// - `bits 0..2`: demand kind (`0 = Idle`, `1 = NextFrame`, `2 = AfterMs`)
/// - `bit 2`: `dirty` (re-render needed via `nv_guest_render`)
/// - `bit 3`: `has_overrides` (host should invoke `nv_guest_collect_overrides`)
/// - `bits 4..8`: reserved (`0`)
/// - `bits 8..40`: `after_ms: u32` (non-zero delay when kind == `2`, `0` otherwise)
/// - `bits 40..64`: reserved (`0`)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GuestTickResult {
    /// Aggregated scheduling demand after running requested phases.
    pub demand: GuestTickDemand,
    /// `true` when guest tree/state dirtied and `nv_guest_render` must run.
    pub dirty: bool,
    /// `true` when guest tick hooks hold active publish overrides or settled masks.
    pub has_overrides: bool,
}

impl GuestTickResult {
    /// Losslessly packs this tick result into the `u64` returned by `nv_guest_tick`.
    #[must_use]
    #[inline]
    pub const fn pack(self) -> u64 {
        let (kind, after_ms) = self.demand.to_abi();
        let mut word = (kind as u64) & TICK_KIND_MASK;
        if self.dirty {
            word |= TICK_DIRTY_BIT;
        }
        if self.has_overrides {
            word |= TICK_HAS_OVERRIDES_BIT;
        }
        word |= (after_ms as u64) << TICK_AFTER_MS_SHIFT;
        word
    }

    /// Unpacks and strictly validates a `u64` returned by `nv_guest_tick`.
    ///
    /// Rejects unknown demand kind `3`, non-zero reserved bits, and non-zero `after_ms` paired
    /// with `Idle` or `NextFrame`.
    #[inline]
    pub const fn unpack(raw: u64) -> Result<Self, CodecError> {
        let reserved = raw & TICK_RESERVED_MASK;
        if reserved != 0 {
            return Err(CodecError::NonZeroReserved(reserved));
        }
        let kind = (raw & TICK_KIND_MASK) as u32;
        let dirty = (raw & TICK_DIRTY_BIT) != 0;
        let has_overrides = (raw & TICK_HAS_OVERRIDES_BIT) != 0;
        let after_ms = (raw >> TICK_AFTER_MS_SHIFT) as u32;
        let demand = match kind {
            NV_TICK_DEMAND_IDLE => {
                if after_ms != 0 {
                    return Err(CodecError::NonZeroReserved(after_ms as u64));
                }
                GuestTickDemand::Idle
            }
            NV_TICK_DEMAND_NEXT_FRAME => {
                if after_ms != 0 {
                    return Err(CodecError::NonZeroReserved(after_ms as u64));
                }
                GuestTickDemand::NextFrame
            }
            NV_TICK_DEMAND_AFTER_MS => GuestTickDemand::AfterMs(after_ms).normalize(),
            other => {
                return Err(CodecError::BadEnum {
                    ty: "GuestTickDemand",
                    raw: other as i64,
                });
            }
        };
        Ok(Self {
            demand,
            dirty,
            has_overrides,
        })
    }
}

/// Packs a guest linear-memory `(ptr, len)` byte slice into `u64 = ((len as u64) << 32) | ptr`.
///
/// Canonicalizes empty slices (`len == 0`) to `0` so hosts distinguish `Clean` / empty in one test.
#[must_use]
#[inline]
pub const fn pack_wasm_slice(ptr: u32, len: u32) -> u64 {
    if len == 0 {
        0
    } else {
        ((len as u64) << 32) | (ptr as u64)
    }
}

/// Unpacks a `u64` returned by `nv_guest_*` slice exports into `(ptr, len)`.
#[must_use]
#[inline]
pub const fn unpack_wasm_slice(packed: u64) -> (u32, u32) {
    (packed as u32, (packed >> 32) as u32)
}

/// Maximum byte length of a valid WASM split `chunk_id`.
pub const MAX_CHUNK_ID_LEN: usize = 128;

/// Returns `true` iff `id` is a valid non-empty WASM split chunk identifier: ASCII lowercase
/// alphanumeric (`a-z`, `0-9`), `_`, or `-`, and at most [`MAX_CHUNK_ID_LEN`] bytes. Shared by the
/// guest's `lazy_split!` loader and the `nv build` splitter so both accept exactly the same ids.
#[inline]
#[must_use]
pub const fn is_valid_chunk_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_CHUNK_ID_LEN {
        return false;
    }
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if !(b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-') {
            return false;
        }
        i += 1;
    }
    true
}
