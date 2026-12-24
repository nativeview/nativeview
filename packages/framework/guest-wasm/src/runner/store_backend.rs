//! Shared generic [`StoreBackend`] driver, [`StoreHostState`], [`StoreExports`], trap-message
//! classification, and `nv_host` import registration macro shared by `wasmi` and `wasmtime`.

use crate::error::{GuestLoadError, GuestTrapKind};

use super::backend::{BackendTrap, GuestBackend};
use super::host_core::{guest_range, GuestHostCore};

/// [`GuestBackend::read_linear_mem`] over a linear-memory slice: `len` bytes at `ptr`, rejecting a
/// null `ptr`, reads over `MAX_HOST_RPC_PAYLOAD_BYTES`, and out-of-bounds ranges.
#[inline]
fn read_guest_mem(mem: &[u8], ptr: u32, len: u32) -> Option<&[u8]> {
    if len == 0 {
        return Some(&[]);
    }
    if ptr == 0 || (len as usize) > nativeview_abi::MAX_HOST_RPC_PAYLOAD_BYTES {
        return None;
    }
    mem.get(guest_range(ptr, len as usize).ok()?)
}

/// [`GuestBackend::write_linear_mem`] over a linear-memory slice (`false` when out of bounds).
#[inline]
fn write_guest_mem(mem: &mut [u8], ptr: u32, bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return true;
    }
    let Some(dst) = guest_range(ptr, bytes.len()).ok().and_then(|r| mem.get_mut(r)) else {
        return false;
    };
    dst.copy_from_slice(bytes);
    true
}

/// Mutable host state owned by `wasmi::Store` or `wasmtime::Store`.
pub(super) struct StoreHostState<L, M> {
    pub(super) core: GuestHostCore,
    pub(super) limits: L,
    pub(super) memory: Option<M>,
}

/// Engine-specific adapter driving a typed-store WASM runtime (`wasmi` or `wasmtime`).
pub(super) trait StoreWasmEngine: Send + Sized {
    type Store: Send;
    type Memory: Copy + Send;
    type Instance;
    type Error;
    type TypedFunc<P, R>: Send;

    fn set_fuel(&mut self, store: &mut Self::Store, fuel: u64);
    fn fuel_remaining(&self, store: &Self::Store) -> u64;
    fn memory_data<'a>(memory: &Self::Memory, store: &'a Self::Store) -> &'a [u8];
    fn memory_data_mut<'a>(memory: &Self::Memory, store: &'a mut Self::Store) -> &'a mut [u8];
    fn host_core(store: &Self::Store) -> &GuestHostCore;
    fn host_core_mut(store: &mut Self::Store) -> &mut GuestHostCore;

    /// Executes one typed export call under engine-specific metering/epoch guards and maps any
    /// engine error into [`BackendTrap`].
    fn invoke<R>(
        &mut self,
        store: &mut Self::Store,
        f: impl FnOnce(&mut Self::Store) -> Result<R, Self::Error>,
    ) -> Result<R, BackendTrap>;
}

/// Typed export lookup and invocation bridge for a single `(Params, Results)` ABI signature.
pub(super) trait WasmTypedCall<P, R>: StoreWasmEngine {
    fn get_typed_func(
        instance: &Self::Instance,
        store: &mut Self::Store,
        name: &'static str,
    ) -> Result<Self::TypedFunc<P, R>, GuestLoadError>;

    fn call_typed_func(
        store: &mut Self::Store,
        func: &Self::TypedFunc<P, R>,
        params: P,
    ) -> Result<R, Self::Error>;
}

type DirectMsgParams = (u32, u32, u64, i32, u32, u32, u32);

/// Convenience supertrait bundling all `nv_guest` v1 export signatures on a [`StoreWasmEngine`].
pub(super) trait StoreNvGuestEngine:
    StoreWasmEngine
    + WasmTypedCall<u32, u32>
    + WasmTypedCall<(u32, u32), ()>
    + WasmTypedCall<(u32, u32, u32, u32, u32), u32>
    + WasmTypedCall<u32, ()>
    + WasmTypedCall<(u32, u64), u64>
    + WasmTypedCall<(u32, u32, u32), u32>
    + WasmTypedCall<u32, u64>
    + WasmTypedCall<(u32, u64, u32), u64>
    + WasmTypedCall<(u32, u32, u32, u32), u32>
    + WasmTypedCall<DirectMsgParams, u32>
{
}

impl<E> StoreNvGuestEngine for E where
    E: StoreWasmEngine
        + WasmTypedCall<u32, u32>
        + WasmTypedCall<(u32, u32), ()>
        + WasmTypedCall<(u32, u32, u32, u32, u32), u32>
        + WasmTypedCall<u32, ()>
        + WasmTypedCall<(u32, u64), u64>
        + WasmTypedCall<(u32, u32, u32), u32>
        + WasmTypedCall<u32, u64>
        + WasmTypedCall<(u32, u64, u32), u64>
        + WasmTypedCall<(u32, u32, u32, u32), u32>
        + WasmTypedCall<DirectMsgParams, u32>
{
}

/// Resolved `nv_guest` v1 exports from an instantiated typed-store WASM module.
pub(super) struct StoreExports<E: StoreWasmEngine> {
    abi_info: E::TypedFunc<u32, u32>,
    alloc: E::TypedFunc<u32, u32>,
    free: E::TypedFunc<(u32, u32), ()>,
    create: E::TypedFunc<(u32, u32, u32, u32, u32), u32>,
    destroy: E::TypedFunc<u32, ()>,
    render: E::TypedFunc<(u32, u64), u64>,
    dispatch: E::TypedFunc<(u32, u32, u32), u32>,
    drain_captures: E::TypedFunc<u32, u64>,
    tick: E::TypedFunc<(u32, u64, u32), u64>,
    collect_overrides: E::TypedFunc<(u32, u64), u64>,
    set_props: E::TypedFunc<(u32, u32, u32, u32), u32>,
    snapshot: E::TypedFunc<u32, u64>,
    direct_msg: E::TypedFunc<DirectMsgParams, u32>,
    drain_emitted: Option<E::TypedFunc<u32, u64>>,
}

impl<E: StoreNvGuestEngine> StoreExports<E> {
    fn resolve(instance: &E::Instance, store: &mut E::Store) -> Result<Self, GuestLoadError> {
        Ok(Self {
            abi_info: E::get_typed_func(instance, store, "nv_guest_abi_info")?,
            alloc: E::get_typed_func(instance, store, "nv_hybrid_alloc")?,
            free: E::get_typed_func(instance, store, "nv_hybrid_free")?,
            create: E::get_typed_func(instance, store, "nv_guest_create")?,
            destroy: E::get_typed_func(instance, store, "nv_guest_destroy")?,
            render: E::get_typed_func(instance, store, "nv_guest_render")?,
            dispatch: E::get_typed_func(instance, store, "nv_guest_dispatch")?,
            drain_captures: E::get_typed_func(instance, store, "nv_guest_drain_captures")?,
            tick: E::get_typed_func(instance, store, "nv_guest_tick")?,
            collect_overrides: E::get_typed_func(instance, store, "nv_guest_collect_overrides")?,
            set_props: E::get_typed_func(instance, store, "nv_guest_set_props")?,
            snapshot: E::get_typed_func(instance, store, "nv_guest_snapshot")?,
            direct_msg: E::get_typed_func(instance, store, "nv_guest_direct_msg")?,
            drain_emitted: E::get_typed_func(instance, store, "nv_guest_drain_emitted").ok(),
        })
    }
}

/// Owned typed-store sandbox backend driving one `nv_guest` v1 instance via engine adapter `E`.
pub(crate) struct StoreBackend<E: StoreWasmEngine> {
    engine: E,
    store: E::Store,
    memory: E::Memory,
    exports: StoreExports<E>,
}

impl<E: StoreNvGuestEngine> StoreBackend<E> {
    /// Resolves all `nv_guest` v1 exports from `instance` and wraps the live store + memory.
    pub(super) fn from_instance(
        engine: E,
        mut store: E::Store,
        memory: E::Memory,
        instance: &E::Instance,
    ) -> Result<Self, GuestLoadError> {
        let exports = StoreExports::resolve(instance, &mut store)?;
        Ok(Self {
            engine,
            store,
            memory,
            exports,
        })
    }

    #[inline]
    fn call<P, R>(
        &mut self,
        select: impl FnOnce(&StoreExports<E>) -> &E::TypedFunc<P, R>,
        params: P,
    ) -> Result<R, BackendTrap>
    where
        E: WasmTypedCall<P, R>,
    {
        let func = select(&self.exports);
        self.engine
            .invoke(&mut self.store, |store| E::call_typed_func(store, func, params))
    }
}

impl<E: StoreNvGuestEngine> GuestBackend for StoreBackend<E> {
    #[inline]
    fn set_fuel(&mut self, fuel: u64) {
        self.engine.set_fuel(&mut self.store, fuel);
    }

    #[inline]
    fn fuel_remaining(&self) -> u64 {
        self.engine.fuel_remaining(&self.store)
    }

    #[inline]
    fn memory_bytes(&self) -> usize {
        E::memory_data(&self.memory, &self.store).len()
    }

    #[inline]
    fn host_core(&self) -> &GuestHostCore {
        E::host_core(&self.store)
    }

    #[inline]
    fn host_core_mut(&mut self) -> &mut GuestHostCore {
        E::host_core_mut(&mut self.store)
    }

    #[inline]
    fn read_linear_mem(&self, ptr: u32, len: u32) -> Option<&[u8]> {
        read_guest_mem(E::memory_data(&self.memory, &self.store), ptr, len)
    }

    #[inline]
    fn write_linear_mem(&mut self, ptr: u32, bytes: &[u8]) -> bool {
        write_guest_mem(E::memory_data_mut(&self.memory, &mut self.store), ptr, bytes)
    }

    fn call_abi_info(&mut self, out_ptr: u32) -> Result<u32, BackendTrap> {
        self.call(|e| &e.abi_info, out_ptr)
    }

    fn call_alloc(&mut self, len: u32) -> Result<u32, BackendTrap> {
        self.call(|e| &e.alloc, len)
    }

    fn call_free(&mut self, ptr: u32, len: u32) -> Result<(), BackendTrap> {
        self.call(|e| &e.free, (ptr, len))
    }

    fn call_create(
        &mut self,
        surface_id: u32,
        platform_os: u32,
        platform_kind: u32,
        color_scheme: u32,
        dpr_bits: u32,
    ) -> Result<u32, BackendTrap> {
        self.call(
            |e| &e.create,
            (surface_id, platform_os, platform_kind, color_scheme, dpr_bits),
        )
    }

    fn call_destroy(&mut self, handle: u32) -> Result<(), BackendTrap> {
        self.call(|e| &e.destroy, handle)
    }

    fn call_render(&mut self, handle: u32, frame_id: u64) -> Result<u64, BackendTrap> {
        self.call(|e| &e.render, (handle, frame_id))
    }

    fn call_dispatch(&mut self, handle: u32, ptr: u32, len: u32) -> Result<u32, BackendTrap> {
        self.call(|e| &e.dispatch, (handle, ptr, len))
    }

    fn call_drain_captures(&mut self, handle: u32) -> Result<u64, BackendTrap> {
        self.call(|e| &e.drain_captures, handle)
    }

    fn call_tick(
        &mut self,
        handle: u32,
        now_ms: u64,
        phase_flags: u32,
    ) -> Result<u64, BackendTrap> {
        self.call(|e| &e.tick, (handle, now_ms, phase_flags))
    }

    fn call_collect_overrides(&mut self, handle: u32, now_ms: u64) -> Result<u64, BackendTrap> {
        self.call(|e| &e.collect_overrides, (handle, now_ms))
    }

    fn call_set_props(
        &mut self,
        handle: u32,
        kind: u32,
        ptr: u32,
        len: u32,
    ) -> Result<u32, BackendTrap> {
        self.call(|e| &e.set_props, (handle, kind, ptr, len))
    }

    fn call_snapshot(&mut self, handle: u32) -> Result<u64, BackendTrap> {
        self.call(|e| &e.snapshot, handle)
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
        self.call(
            |e| &e.direct_msg,
            (
                handle,
                msg_kind,
                id_or_service,
                status_or_event,
                flags,
                ptr,
                len,
            ),
        )
    }

    #[inline]
    fn has_drain_emitted(&self) -> bool {
        self.exports.drain_emitted.is_some()
    }

    fn call_drain_emitted(&mut self, handle: u32) -> Result<u64, BackendTrap> {
        let Some(func) = self.exports.drain_emitted.as_ref() else {
            return Err(BackendTrap {
                kind: GuestTrapKind::WasmTrap,
                message: "nv_guest_drain_emitted export not present".into(),
            });
        };
        self.engine
            .invoke(&mut self.store, |store| E::call_typed_func(store, func, handle))
    }
}

/// Shared fallback trap classifier inspecting engine error text when no structured trap code
/// matched directly.
pub(super) fn classify_trap_message(message: &str, check_epoch: bool) -> GuestTrapKind {
    if message.contains("fuel")
        || (check_epoch && (message.contains("interrupt") || message.contains("epoch")))
    {
        GuestTrapKind::FuelExhausted
    } else if message.contains("memory") || message.contains("grow") {
        GuestTrapKind::MemoryLimit
    } else {
        GuestTrapKind::WasmTrap
    }
}

/// Generates [`WasmTypedCall`] implementations for all 10 `nv_guest` v1 export signatures.
macro_rules! impl_wasm_typed_call {
    ($engine:ty, $store_arg:ident => $get_store:expr) => {
        impl_wasm_typed_call!(@pairs $engine, $store_arg => $get_store;
            (u32, u32),
            ((u32, u32), ()),
            ((u32, u32, u32, u32, u32), u32),
            (u32, ()),
            ((u32, u64), u64),
            ((u32, u32, u32), u32),
            (u32, u64),
            ((u32, u64, u32), u64),
            ((u32, u32, u32, u32), u32),
            ((u32, u32, u64, i32, u32, u32, u32), u32),
        );
    };
    (@pairs $engine:ty, $store_arg:ident => $get_store:expr; $(($p:ty, $r:ty),)+) => {
        $(
            impl crate::runner::store_backend::WasmTypedCall<$p, $r> for $engine {
                #[inline]
                fn get_typed_func(
                    instance: &Self::Instance,
                    $store_arg: &mut Self::Store,
                    name: &'static str,
                ) -> Result<Self::TypedFunc<$p, $r>, crate::error::GuestLoadError> {
                    instance
                        .get_typed_func($get_store, name)
                        .map_err(|_| crate::error::GuestLoadError::MissingExport(name))
                }

                #[inline]
                fn call_typed_func(
                    store: &mut Self::Store,
                    func: &Self::TypedFunc<$p, $r>,
                    params: $p,
                ) -> Result<$r, Self::Error> {
                    func.call(store, params)
                }
            }
        )+
    };
}

/// Registers all 5 strictly non-re-entrant `nv_host` imports on a `wasmi::Linker` or
/// `wasmtime::Linker` whose store data is [`StoreHostState`]. Zero WASI imports are registered.
macro_rules! register_store_host_imports {
    ($linker:expr, $caller:ty) => {{
        use crate::error::GuestLoadError;
        use crate::runner::host_core::{
            handle_nv_host_call, handle_nv_host_clock_ms, handle_nv_host_log,
            handle_nv_host_take_reply, handle_nv_host_wake, ReadOnlyMemory, SliceMemory,
        };

        let linker = $linker;
        linker
            .func_wrap(
                "nv_host",
                "nv_host_call",
                |mut caller: $caller,
                 service_id: u32,
                 schema_hash: u64,
                 method_id: u32,
                 req_ptr: u32,
                 req_len: u32,
                 resp_ptr: u32,
                 resp_cap: u32,
                 resp_len_out: u32,
                 async_req_id: u64|
                 -> i32 {
                    if let Some(memory) = caller.data().memory {
                        let (bytes, state) = memory.data_and_store_mut(&mut caller);
                        let mut mem = SliceMemory(Some(bytes));
                        handle_nv_host_call(
                            &mut state.core,
                            &mut mem,
                            service_id,
                            schema_hash,
                            method_id,
                            req_ptr,
                            req_len,
                            resp_ptr,
                            resp_cap,
                            resp_len_out,
                            async_req_id,
                        )
                    } else {
                        let mut mem = SliceMemory(None);
                        handle_nv_host_call(
                            &mut caller.data_mut().core,
                            &mut mem,
                            service_id,
                            schema_hash,
                            method_id,
                            req_ptr,
                            req_len,
                            resp_ptr,
                            resp_cap,
                            resp_len_out,
                            async_req_id,
                        )
                    }
                },
            )
            .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

        linker
            .func_wrap(
                "nv_host",
                "nv_host_take_reply",
                |mut caller: $caller, resp_ptr: u32, resp_len: u32| -> i32 {
                    if let Some(memory) = caller.data().memory {
                        let (bytes, state) = memory.data_and_store_mut(&mut caller);
                        let mut mem = SliceMemory(Some(bytes));
                        handle_nv_host_take_reply(&mut state.core, &mut mem, resp_ptr, resp_len)
                    } else {
                        let mut mem = SliceMemory(None);
                        handle_nv_host_take_reply(
                            &mut caller.data_mut().core,
                            &mut mem,
                            resp_ptr,
                            resp_len,
                        )
                    }
                },
            )
            .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

        linker
            .func_wrap("nv_host", "nv_host_wake", |caller: $caller| {
                handle_nv_host_wake(&caller.data().core);
            })
            .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

        linker
            .func_wrap(
                "nv_host",
                "nv_host_clock_ms",
                |caller: $caller, kind: u32| -> u64 {
                    handle_nv_host_clock_ms(&caller.data().core, kind)
                },
            )
            .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

        linker
            .func_wrap(
                "nv_host",
                "nv_host_log",
                |caller: $caller, level: u32, ptr: u32, len: u32| {
                    let Some(memory) = caller.data().memory else {
                        return;
                    };
                    let mem = ReadOnlyMemory(memory.data(&caller));
                    handle_nv_host_log(&caller.data().core, &mem, level, ptr, len);
                },
            )
            .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

        Ok::<(), GuestLoadError>(())
    }};
}

pub(super) use {impl_wasm_typed_call, register_store_host_imports};
