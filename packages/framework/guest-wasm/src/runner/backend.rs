//! Engine-agnostic [`GuestBackend`] trait, [`BackendInstance`] dispatcher, [`BackendTrap`], and
//! public [`GuestEngineKind`] selector.

use std::path::Path;

use crate::error::{GuestLoadError, GuestTrapKind};

use super::host_core::GuestHostCore;
use super::WasmGuestLimits;

/// [`GuestBackend::read_linear_mem`] over a linear-memory slice: `len` bytes at `ptr`, rejecting a null
/// `ptr`, reads over `MAX_HOST_RPC_PAYLOAD_BYTES`, and out-of-bounds ranges.
#[inline]
pub(crate) fn read_guest_mem(mem: &[u8], ptr: u32, len: u32) -> Option<&[u8]> {
    if len == 0 {
        return Some(&[]);
    }
    if ptr == 0 || (len as usize) > nativeview_abi::MAX_HOST_RPC_PAYLOAD_BYTES {
        return None;
    }
    mem.get(super::host_core::guest_range(ptr, len as usize).ok()?)
}

/// [`GuestBackend::write_linear_mem`] over a linear-memory slice (`false` when out of bounds).
#[inline]
pub(crate) fn write_guest_mem(mem: &mut [u8], ptr: u32, bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return true;
    }
    let Some(dst) = super::host_core::guest_range(ptr, bytes.len()).ok().and_then(|r| mem.get_mut(r)) else {
        return false;
    };
    dst.copy_from_slice(bytes);
    true
}

/// WebAssembly execution engine selected for a [`super::WasmGuestApp`] instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GuestEngineKind {
    /// Automatically select the platform-preferred compiled-in engine.
    #[default]
    Auto,
    /// `wasmi` 2.0.x interpreter backend (`feature = "engine-wasmi"`).
    Wasmi,
    /// Apple JavaScriptCore WebAssembly JIT backend (`feature = "engine-jsc"`).
    Jsc,
    /// Wasmtime Cranelift JIT/AOT backend with epoch preemption (`feature = "engine-wasmtime"`).
    Wasmtime,
}

/// Engine-agnostic trap information returned by a [`GuestBackend`] export call.
#[derive(Debug, Clone)]
pub(crate) struct BackendTrap {
    pub(crate) kind: GuestTrapKind,
    pub(crate) message: String,
}

/// Engine-agnostic sandboxed WebAssembly execution backend driving one `nv_guest` v1 module.
pub(crate) trait GuestBackend: Send {
    fn set_fuel(&mut self, fuel: u64);
    fn fuel_remaining(&self) -> u64;
    fn memory_bytes(&self) -> usize;

    fn host_core(&self) -> &GuestHostCore;
    fn host_core_mut(&mut self) -> &mut GuestHostCore;

    /// Bounds-checked linear-memory read capped at `MAX_HOST_RPC_PAYLOAD_BYTES`.
    fn read_linear_mem(&self, ptr: u32, len: u32) -> Option<&[u8]>;
    /// Bounds-checked linear-memory write returning `false` on overflow or out-of-bounds.
    fn write_linear_mem(&mut self, ptr: u32, bytes: &[u8]) -> bool;

    fn call_abi_info(&mut self, out_ptr: u32) -> Result<u32, BackendTrap>;
    fn call_alloc(&mut self, len: u32) -> Result<u32, BackendTrap>;
    fn call_free(&mut self, ptr: u32, len: u32) -> Result<(), BackendTrap>;
    fn call_create(
        &mut self,
        surface_id: u32,
        platform_os: u32,
        platform_kind: u32,
        color_scheme: u32,
        dpr_bits: u32,
    ) -> Result<u32, BackendTrap>;
    fn call_destroy(&mut self, handle: u32) -> Result<(), BackendTrap>;
    fn call_render(&mut self, handle: u32, frame_id: u64) -> Result<u64, BackendTrap>;
    fn call_dispatch(&mut self, handle: u32, ptr: u32, len: u32) -> Result<u32, BackendTrap>;
    fn call_drain_captures(&mut self, handle: u32) -> Result<u64, BackendTrap>;
    fn call_tick(
        &mut self,
        handle: u32,
        now_ms: u64,
        phase_flags: u32,
    ) -> Result<u64, BackendTrap>;
    fn call_collect_overrides(&mut self, handle: u32, now_ms: u64) -> Result<u64, BackendTrap>;
    fn call_set_props(
        &mut self,
        handle: u32,
        kind: u32,
        ptr: u32,
        len: u32,
    ) -> Result<u32, BackendTrap>;
    fn call_snapshot(&mut self, handle: u32) -> Result<u64, BackendTrap>;
    #[allow(clippy::too_many_arguments)]
    fn call_direct_msg(
        &mut self,
        handle: u32,
        msg_kind: u32,
        id_or_service: u64,
        status_or_event: i32,
        flags: u32,
        ptr: u32,
        len: u32,
    ) -> Result<u32, BackendTrap>;

    fn has_drain_emitted(&self) -> bool;
    fn call_drain_emitted(&mut self, handle: u32) -> Result<u64, BackendTrap>;
}

/// Static-dispatch wrapper over compiled-in [`GuestBackend`] implementations.
pub(crate) enum BackendInstance {
    #[cfg(feature = "engine-wasmi")]
    Wasmi(super::wasmi::WasmiBackend),
    #[cfg(all(
        feature = "engine-jsc",
        target_vendor = "apple",
        not(target_os = "watchos")
    ))]
    Jsc(super::jsc::JscBackend),
    #[cfg(feature = "engine-wasmtime")]
    Wasmtime(Box<super::wasmtime::WasmtimeBackend>),
    #[cfg(not(any(
        feature = "engine-wasmi",
        feature = "engine-wasmtime",
        all(
            feature = "engine-jsc",
            target_vendor = "apple",
            not(target_os = "watchos")
        )
    )))]
    Uninhabited(core::convert::Infallible),
}

impl BackendInstance {
    /// Instantiates the requested (or auto-selected) WebAssembly engine backend.
    pub(crate) fn instantiate(
        engine_kind: GuestEngineKind,
        wasm_bytes: &[u8],
        limits: WasmGuestLimits,
        host_core: GuestHostCore,
        cache_dir: Option<&Path>,
    ) -> Result<Self, GuestLoadError> {
        match engine_kind {
            GuestEngineKind::Auto => {
                #[cfg(all(
                    feature = "engine-jsc",
                    any(target_os = "ios", target_os = "tvos", target_os = "visionos")
                ))]
                {
                    let _ = cache_dir;
                    super::jsc::JscBackend::instantiate(wasm_bytes, limits, host_core)
                        .map(Self::Jsc)
                }
                #[cfg(all(
                    feature = "engine-wasmtime",
                    not(all(
                        feature = "engine-jsc",
                        any(target_os = "ios", target_os = "tvos", target_os = "visionos")
                    ))
                ))]
                {
                    super::wasmtime::WasmtimeBackend::instantiate(
                        wasm_bytes, limits, host_core, cache_dir,
                    )
                    .map(Box::new)
                    .map(Self::Wasmtime)
                }
                #[cfg(all(
                    feature = "engine-jsc",
                    target_vendor = "apple",
                    not(target_os = "watchos"),
                    not(any(target_os = "ios", target_os = "tvos", target_os = "visionos")),
                    not(feature = "engine-wasmtime")
                ))]
                {
                    let _ = cache_dir;
                    super::jsc::JscBackend::instantiate(wasm_bytes, limits, host_core)
                        .map(Self::Jsc)
                }
                #[cfg(all(
                    feature = "engine-wasmi",
                    not(feature = "engine-wasmtime"),
                    not(all(
                        feature = "engine-jsc",
                        target_vendor = "apple",
                        not(target_os = "watchos")
                    ))
                ))]
                {
                    let _ = cache_dir;
                    super::wasmi::WasmiBackend::instantiate(wasm_bytes, limits, host_core)
                        .map(Self::Wasmi)
                }
                #[cfg(not(any(
                    feature = "engine-wasmi",
                    feature = "engine-wasmtime",
                    all(
                        feature = "engine-jsc",
                        target_vendor = "apple",
                        not(target_os = "watchos")
                    )
                )))]
                {
                    let _ = (wasm_bytes, limits, host_core, cache_dir);
                    Err(GuestLoadError::InvalidConfig(
                        "no guest WASM engine enabled; enable `engine-wasmtime`, `engine-wasmi`, or `engine-jsc`"
                            .into(),
                    ))
                }
            }
            GuestEngineKind::Wasmi => {
                let _ = cache_dir;
                #[cfg(feature = "engine-wasmi")]
                {
                    super::wasmi::WasmiBackend::instantiate(wasm_bytes, limits, host_core)
                        .map(Self::Wasmi)
                }
                #[cfg(not(feature = "engine-wasmi"))]
                {
                    let _ = (wasm_bytes, limits, host_core);
                    Err(GuestLoadError::InvalidConfig(
                        "guest WASM engine `wasmi` is not enabled; enable feature `engine-wasmi`"
                            .into(),
                    ))
                }
            }
            GuestEngineKind::Jsc => {
                let _ = cache_dir;
                #[cfg(all(
                    feature = "engine-jsc",
                    target_vendor = "apple",
                    not(target_os = "watchos")
                ))]
                {
                    super::jsc::JscBackend::instantiate(wasm_bytes, limits, host_core)
                        .map(Self::Jsc)
                }
                #[cfg(not(all(
                    feature = "engine-jsc",
                    target_vendor = "apple",
                    not(target_os = "watchos")
                )))]
                {
                    let _ = (wasm_bytes, limits, host_core);
                    Err(GuestLoadError::InvalidConfig(
                        "guest WASM engine `jsc` is not enabled on this target; enable feature `engine-jsc` on Apple platforms"
                            .into(),
                    ))
                }
            }
            GuestEngineKind::Wasmtime => {
                #[cfg(feature = "engine-wasmtime")]
                {
                    super::wasmtime::WasmtimeBackend::instantiate(
                        wasm_bytes, limits, host_core, cache_dir,
                    )
                    .map(Box::new)
                    .map(Self::Wasmtime)
                }
                #[cfg(not(feature = "engine-wasmtime"))]
                {
                    let _ = (wasm_bytes, limits, host_core, cache_dir);
                    Err(GuestLoadError::InvalidConfig(
                        "guest WASM engine `wasmtime` is not enabled; enable feature `engine-wasmtime`"
                            .into(),
                    ))
                }
            }
        }
    }
}

macro_rules! dispatch_backend {
    ($self:expr, $inner:ident => $body:expr) => {
        match $self {
            #[cfg(feature = "engine-wasmi")]
            Self::Wasmi($inner) => $body,
            #[cfg(all(
                feature = "engine-jsc",
                target_vendor = "apple",
                not(target_os = "watchos")
            ))]
            Self::Jsc($inner) => $body,
            #[cfg(feature = "engine-wasmtime")]
            Self::Wasmtime($inner) => $body,
            #[cfg(not(any(
                feature = "engine-wasmi",
                feature = "engine-wasmtime",
                all(
                    feature = "engine-jsc",
                    target_vendor = "apple",
                    not(target_os = "watchos")
                )
            )))]
            Self::Uninhabited(never) => match *never {},
        }
    };
}

impl GuestBackend for BackendInstance {
    #[inline]
    fn set_fuel(&mut self, fuel: u64) {
        dispatch_backend!(self, b => b.set_fuel(fuel))
    }

    #[inline]
    fn fuel_remaining(&self) -> u64 {
        dispatch_backend!(self, b => b.fuel_remaining())
    }

    #[inline]
    fn memory_bytes(&self) -> usize {
        dispatch_backend!(self, b => b.memory_bytes())
    }

    #[inline]
    fn host_core(&self) -> &GuestHostCore {
        dispatch_backend!(self, b => b.host_core())
    }

    #[inline]
    fn host_core_mut(&mut self) -> &mut GuestHostCore {
        dispatch_backend!(self, b => b.host_core_mut())
    }

    #[inline]
    fn read_linear_mem(&self, ptr: u32, len: u32) -> Option<&[u8]> {
        dispatch_backend!(self, b => b.read_linear_mem(ptr, len))
    }

    #[inline]
    fn write_linear_mem(&mut self, ptr: u32, bytes: &[u8]) -> bool {
        dispatch_backend!(self, b => b.write_linear_mem(ptr, bytes))
    }

    fn call_abi_info(&mut self, out_ptr: u32) -> Result<u32, BackendTrap> {
        dispatch_backend!(self, b => b.call_abi_info(out_ptr))
    }

    fn call_alloc(&mut self, len: u32) -> Result<u32, BackendTrap> {
        dispatch_backend!(self, b => b.call_alloc(len))
    }

    fn call_free(&mut self, ptr: u32, len: u32) -> Result<(), BackendTrap> {
        dispatch_backend!(self, b => b.call_free(ptr, len))
    }

    fn call_create(
        &mut self,
        surface_id: u32,
        platform_os: u32,
        platform_kind: u32,
        color_scheme: u32,
        dpr_bits: u32,
    ) -> Result<u32, BackendTrap> {
        dispatch_backend!(self, b => b.call_create(surface_id, platform_os, platform_kind, color_scheme, dpr_bits))
    }

    fn call_destroy(&mut self, handle: u32) -> Result<(), BackendTrap> {
        dispatch_backend!(self, b => b.call_destroy(handle))
    }

    fn call_render(&mut self, handle: u32, frame_id: u64) -> Result<u64, BackendTrap> {
        dispatch_backend!(self, b => b.call_render(handle, frame_id))
    }

    fn call_dispatch(&mut self, handle: u32, ptr: u32, len: u32) -> Result<u32, BackendTrap> {
        dispatch_backend!(self, b => b.call_dispatch(handle, ptr, len))
    }

    fn call_drain_captures(&mut self, handle: u32) -> Result<u64, BackendTrap> {
        dispatch_backend!(self, b => b.call_drain_captures(handle))
    }

    fn call_tick(
        &mut self,
        handle: u32,
        now_ms: u64,
        phase_flags: u32,
    ) -> Result<u64, BackendTrap> {
        dispatch_backend!(self, b => b.call_tick(handle, now_ms, phase_flags))
    }

    fn call_collect_overrides(&mut self, handle: u32, now_ms: u64) -> Result<u64, BackendTrap> {
        dispatch_backend!(self, b => b.call_collect_overrides(handle, now_ms))
    }

    fn call_set_props(
        &mut self,
        handle: u32,
        kind: u32,
        ptr: u32,
        len: u32,
    ) -> Result<u32, BackendTrap> {
        dispatch_backend!(self, b => b.call_set_props(handle, kind, ptr, len))
    }

    fn call_snapshot(&mut self, handle: u32) -> Result<u64, BackendTrap> {
        dispatch_backend!(self, b => b.call_snapshot(handle))
    }

    fn call_direct_msg(
        &mut self,
        handle: u32,
        msg_kind: u32,
        id_or_service: u64,
        status_or_event: i32,
        flags: u32,
        ptr: u32,
        len: u32,
    ) -> Result<u32, BackendTrap> {
        dispatch_backend!(self, b => b.call_direct_msg(handle, msg_kind, id_or_service, status_or_event, flags, ptr, len))
    }

    #[inline]
    fn has_drain_emitted(&self) -> bool {
        dispatch_backend!(self, b => b.has_drain_emitted())
    }

    fn call_drain_emitted(&mut self, handle: u32) -> Result<u64, BackendTrap> {
        dispatch_backend!(self, b => b.call_drain_emitted(handle))
    }
}
