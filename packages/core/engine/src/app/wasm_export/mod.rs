//! `export_nv_wasm_app!` macro, `nv_guest` v1 ABI handshake helper, and generation-tagged handle
//! table ([`WasmGuestHandleTable`]).
//!
//! Distinct from [`crate::export_nv_app!`] so `[INV:app-export-leaf-only]` stays unambiguous and
//! leaf WASM guest `cdylib` crates export the non-re-entrant `nv_guest` v1 surface with zero
//! `wasm-bindgen`, `web-sys`, `js-sys`, or `serde_json` dependencies.

mod hooks;
mod memory;
mod runtime;

use nativeview_abi::{
    decode_pointer_captures, NvGuestAbiInfo, NvPointerCaptureRequest, NV_GUEST_ABI_INFO_BYTES,
};
#[cfg(target_arch = "wasm32")]
use nativeview_abi::{pack_wasm_slice, MAX_HOST_RPC_PAYLOAD_BYTES};
use nativeview_tables::tables::core_tables_schema_hash;

use crate::NvApp;

pub use runtime::WasmGuestApp;

/// Returns the canonical 16-byte [`NvGuestAbiInfo`] header for the compiled core table schema.
#[must_use]
#[inline]
pub fn guest_abi_info() -> NvGuestAbiInfo {
    NvGuestAbiInfo::new(core_tables_schema_hash())
}

/// Writes the 16-byte [`NvGuestAbiInfo`] header into `out_ptr`, returning `16` on success or `0`
/// when `out_ptr` is null or out of WASM linear-memory bounds.
///
/// # Safety
/// When non-null, `out_ptr` must be writable for [`NV_GUEST_ABI_INFO_BYTES`] (16) bytes.
#[doc(hidden)]
pub unsafe fn write_guest_abi_info(out_ptr: *mut u8) -> u32 {
    if out_ptr.is_null() {
        return 0;
    }
    #[cfg(target_arch = "wasm32")]
    {
        let addr = out_ptr as usize as u32;
        let Some(end) = addr.checked_add(NV_GUEST_ABI_INFO_BYTES as u32) else {
            return 0;
        };
        let mem_bytes = (core::arch::wasm32::memory_size(0) as u64) * 65_536;
        if u64::from(end) > mem_bytes {
            return 0;
        }
    }
    let bytes = guest_abi_info().to_le_bytes();
    // SAFETY: Caller guarantees non-null `out_ptr` is writable for 16 bytes; `copy_nonoverlapping`
    // avoids any alignment assumption on `out_ptr`.
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), out_ptr, NV_GUEST_ABI_INFO_BYTES) };
    NV_GUEST_ABI_INFO_BYTES as u32
}

/// Generation-tagged non-zero `u32` handle table owning live [`WasmGuestApp`] instances without
/// casting pointers to `u32`.
///
/// Handle layout: `(generation_u16 << 16) | (slot_index_u16 + 1)`.
/// Rejects handle `0`, out-of-range slots, and stale generations after `destroy`.
#[doc(hidden)]
pub struct WasmGuestHandleTable<A: NvApp> {
    slots: Vec<HandleSlot<A>>,
    next_gen: u16,
}

struct HandleSlot<A: NvApp> {
    generation: u16,
    app: Option<Box<WasmGuestApp<A>>>,
}

impl<A: NvApp> Default for WasmGuestHandleTable<A> {
    fn default() -> Self {
        Self::new()
    }
}

impl<A: NvApp> WasmGuestHandleTable<A> {
    /// Creates an empty handle table.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            slots: Vec::new(),
            next_gen: 1,
        }
    }

    fn alloc_generation(&mut self) -> u16 {
        let g = self.next_gen;
        self.next_gen = g.wrapping_add(1);
        if self.next_gen == 0 {
            self.next_gen = 1;
        }
        g
    }

    /// Inserts `app` and returns a non-zero generation-tagged `u32` handle (`0` if full).
    pub fn insert(&mut self, app: WasmGuestApp<A>) -> u32 {
        if let Some(idx) = self.slots.iter().position(|s| s.app.is_none()) {
            let generation = self.alloc_generation();
            let slot = &mut self.slots[idx];
            slot.generation = generation;
            slot.app = Some(Box::new(app));
            return ((u32::from(generation)) << 16) | ((idx as u32) + 1);
        }
        if self.slots.len() >= (u16::MAX as usize) - 1 {
            return 0;
        }
        let generation = self.alloc_generation();
        let idx = self.slots.len();
        self.slots.push(HandleSlot {
            generation,
            app: Some(Box::new(app)),
        });
        ((u32::from(generation)) << 16) | ((idx as u32) + 1)
    }

    fn decode_slot(handle: u32) -> Option<(usize, u16)> {
        if handle == 0 {
            return None;
        }
        let low = (handle & 0xFFFF) as u16;
        let generation = (handle >> 16) as u16;
        if low == 0 || generation == 0 {
            return None;
        }
        Some(((low - 1) as usize, generation))
    }

    /// Removes the app bound to `handle` and advances its slot generation before returning it so
    /// callers can drop the instance strictly outside any `RefCell` borrow.
    pub fn destroy(&mut self, handle: u32) -> Option<Box<WasmGuestApp<A>>> {
        let (idx, generation) = Self::decode_slot(handle)?;
        let slot = self.slots.get_mut(idx)?;
        if slot.generation != generation {
            return None;
        }
        let app = slot.app.take()?;
        slot.generation = slot.generation.wrapping_add(1).max(1);
        Some(app)
    }

    /// Invokes `f` with an exclusive borrow of the live app for `handle`, or returns `fallback`.
    #[inline]
    pub fn with_mut<R>(
        &mut self,
        handle: u32,
        fallback: R,
        f: impl FnOnce(&mut WasmGuestApp<A>) -> R,
    ) -> R {
        let Some((idx, generation)) = Self::decode_slot(handle) else {
            return fallback;
        };
        let Some(slot) = self.slots.get_mut(idx) else {
            return fallback;
        };
        if slot.generation != generation {
            return fallback;
        }
        match slot.app.as_deref_mut() {
            Some(app) => f(app),
            None => fallback,
        }
    }

    /// Returns the number of currently live guest instances.
    #[must_use]
    pub fn live_count(&self) -> usize {
        self.slots.iter().filter(|s| s.app.is_some()).count()
    }
}

/// Converts a WASM linear-memory `(ptr, len)` pair into a borrowed slice (`None` on invalid
/// `(0, len > 0)`, `len > MAX_HOST_RPC_PAYLOAD_BYTES`, or out-of-bounds linear-memory range).
///
/// # Safety
/// On `wasm32`, when `len > 0` and `ptr != 0`, `ptr` must point to `len` readable initialized bytes
/// in WASM linear memory for `'a`.
#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
#[inline]
pub unsafe fn wasm_linear_slice<'a>(ptr: u32, len: u32) -> Option<&'a [u8]> {
    if len == 0 {
        return Some(&[]);
    }
    let mem_bytes = (core::arch::wasm32::memory_size(0) as u64) * 65_536;
    if ptr == 0
        || (len as usize) > MAX_HOST_RPC_PAYLOAD_BYTES
        || ptr.checked_add(len).is_none()
        || (u64::from(ptr) + u64::from(len)) > mem_bytes
    {
        return None;
    }
    // SAFETY: Caller guarantees `(ptr, len)` is readable in WASM linear memory for `'a`.
    Some(unsafe { core::slice::from_raw_parts(ptr as usize as *const u8, len as usize) })
}

/// Packs a borrowed WASM linear-memory slice into `u64 = ((len as u64) << 32) | ptr` (`0` if empty).
#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
#[inline]
pub fn pack_linear_slice(bytes: &[u8]) -> u64 {
    if bytes.is_empty() {
        0
    } else {
        pack_wasm_slice(bytes.as_ptr() as usize as u32, bytes.len() as u32)
    }
}

/// Decodes a `nv_guest_drain_captures` buffer into `NvPointerCaptureRequest` records.
#[inline]
pub fn decode_guest_captures(
    bytes: &[u8],
) -> Result<Vec<NvPointerCaptureRequest>, nativeview_abi::codec::CodecError> {
    decode_pointer_captures(bytes)
}

/// Exports the complete `nv_guest` v1 raw WASM linear-memory ABI for any [`NvApp`] implementation
/// (with zero `wasm-bindgen`, `web-sys`, or `js-sys` dependencies).
///
/// Emits on `target_arch = "wasm32"`:
/// - `nv_hybrid_alloc` / `nv_hybrid_free` (via `nativeview_abi::export_wasm_direct_alloc!()`)
/// - `nv_guest_abi_info`, `nv_guest_create`, `nv_guest_destroy`
/// - `nv_guest_render`, `nv_guest_dispatch`, `nv_guest_drain_captures`
/// - `nv_guest_tick`, `nv_guest_collect_overrides`
/// - `nv_guest_set_props`, `nv_guest_snapshot`
/// - `nv_guest_direct_msg`, `nv_guest_drain_emitted`
#[macro_export]
macro_rules! export_nv_wasm_app {
    ($app_ty:ty) => {
        $crate::abi::export_wasm_direct_alloc!();

        #[cfg(target_arch = "wasm32")]
        #[allow(unsafe_code)]
        const _: () = {
            use ::core::cell::RefCell;
            use $crate::app::wasm_export::{
                pack_linear_slice, wasm_linear_slice, write_guest_abi_info, WasmGuestApp,
                WasmGuestHandleTable,
            };

            thread_local! {
                static __NV_WASM_GUESTS: RefCell<WasmGuestHandleTable<$app_ty>> =
                    const { RefCell::new(WasmGuestHandleTable::new()) };
            }

            #[inline]
            fn with_guest<R>(
                handle: u32,
                fallback: R,
                f: impl FnOnce(&mut WasmGuestApp<$app_ty>) -> R,
            ) -> R {
                __NV_WASM_GUESTS.with(|cell| {
                    let Ok(mut table) = cell.try_borrow_mut() else {
                        return fallback;
                    };
                    table.with_mut(handle, fallback, f)
                })
            }

            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn nv_guest_abi_info(out_ptr: u32) -> u32 {
                $crate::app::ffi_catch_unwind("nv_guest_abi_info", 0, || {
                    // SAFETY: Host provides >= 16 writable bytes at `out_ptr` (`0` returns `0`).
                    unsafe { write_guest_abi_info(out_ptr as usize as *mut u8) }
                })
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn nv_guest_create(
                surface_id: u32,
                platform_os: u32,
                platform_kind: u32,
                color_scheme: u32,
                dpr_bits: u32,
            ) -> u32 {
                $crate::app::ffi_catch_unwind("nv_guest_create", 0, || {
                    let app = WasmGuestApp::<$app_ty>::create(
                        $crate::abi::SurfaceId::from_raw_or_null(surface_id),
                        platform_os,
                        platform_kind,
                        color_scheme,
                        dpr_bits,
                    );
                    __NV_WASM_GUESTS.with(|cell| {
                        cell.try_borrow_mut().map_or(0, |mut table| table.insert(app))
                    })
                })
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn nv_guest_destroy(handle: u32) {
                $crate::app::ffi_catch_unwind("nv_guest_destroy", (), || {
                    let removed = __NV_WASM_GUESTS.with(|cell| {
                        cell.try_borrow_mut().ok().and_then(|mut table| table.destroy(handle))
                    });
                    if let Some(app) = removed {
                        drop(app);
                        let is_empty = __NV_WASM_GUESTS
                            .with(|cell| cell.try_borrow().is_ok_and(|table| table.live_count() == 0));
                        if is_empty {
                            $crate::abi::WasmHostTransport::global().cancel_all_pending();
                        }
                    }
                });
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn nv_guest_render(handle: u32, frame_id: u64) -> u64 {
                $crate::app::ffi_catch_unwind("nv_guest_render", 0, || {
                    with_guest(handle, 0, |g| {
                        pack_linear_slice(g.render($crate::abi::FrameId(frame_id)))
                    })
                })
            }

            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn nv_guest_dispatch(
                handle: u32,
                ev_ptr: u32,
                ev_len: u32,
            ) -> u32 {
                $crate::app::ffi_catch_unwind("nv_guest_dispatch", 0, || {
                    // SAFETY: Host guarantees `(ev_ptr, ev_len)` is readable for this call.
                    let Some(bytes) = (unsafe { wasm_linear_slice(ev_ptr, ev_len) }) else {
                        return 0;
                    };
                    with_guest(handle, 0, |g| g.dispatch(bytes))
                })
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn nv_guest_drain_captures(handle: u32) -> u64 {
                $crate::app::ffi_catch_unwind("nv_guest_drain_captures", 0, || {
                    with_guest(handle, 0, |g| pack_linear_slice(g.drain_captures()))
                })
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn nv_guest_tick(handle: u32, now_ms: u64, phase_flags: u32) -> u64 {
                $crate::app::ffi_catch_unwind("nv_guest_tick", 0, || {
                    with_guest(handle, 0, |g| g.tick(now_ms, phase_flags))
                })
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn nv_guest_collect_overrides(handle: u32, now_ms: u64) -> u64 {
                $crate::app::ffi_catch_unwind("nv_guest_collect_overrides", 0, || {
                    with_guest(handle, 0, |g| pack_linear_slice(g.collect_overrides(now_ms)))
                })
            }

            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn nv_guest_set_props(
                handle: u32,
                kind: u32,
                ptr: u32,
                len: u32,
            ) -> u32 {
                $crate::app::ffi_catch_unwind("nv_guest_set_props", 0, || {
                    let payload = match kind {
                        $crate::abi::NV_GUEST_PROPS_COLOR_SCHEME => {
                            if len != 0 {
                                return 0;
                            }
                            &[][..]
                        }
                        $crate::abi::NV_GUEST_PROPS_BIN_MAP
                        | $crate::abi::NV_GUEST_PROPS_RESTORE_STATE => {
                            // SAFETY: Host guarantees `(ptr, len)` is readable for `BIN_MAP` / `RESTORE_STATE`.
                            match unsafe { wasm_linear_slice(ptr, len) } {
                                Some(b) => b,
                                None => return 0,
                            }
                        }
                        _ => return 0,
                    };
                    with_guest(handle, 0, |g| g.set_props(kind, ptr, payload))
                })
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn nv_guest_snapshot(handle: u32) -> u64 {
                $crate::app::ffi_catch_unwind("nv_guest_snapshot", 0, || {
                    with_guest(handle, 0, |g| pack_linear_slice(g.snapshot()))
                })
            }

            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn nv_guest_direct_msg(
                handle: u32,
                msg_kind: u32,
                id_or_service: u64,
                status_or_event: i32,
                flags: u32,
                ptr: u32,
                len: u32,
            ) -> u32 {
                $crate::app::ffi_catch_unwind("nv_guest_direct_msg", 0, || {
                    // SAFETY: Host guarantees `(ptr, len)` is readable for this call.
                    let Some(payload) = (unsafe { wasm_linear_slice(ptr, len) }) else {
                        return 0;
                    };
                    with_guest(handle, 0, |g| {
                        g.direct_msg(msg_kind, id_or_service, status_or_event, flags, payload)
                    })
                })
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn nv_guest_drain_emitted(handle: u32) -> u64 {
                $crate::app::ffi_catch_unwind("nv_guest_drain_emitted", 0, || {
                    with_guest(handle, 0, |g| pack_linear_slice(g.drain_emitted()))
                })
            }
        };
    };
}
