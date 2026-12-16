//! `wasmi` 2.0.x [`GuestBackend`] implementation isolated behind `feature = "engine-wasmi"`.

mod imports;

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

use nativeview_abi::MAX_HOST_RPC_PAYLOAD_BYTES;
use sha2::{Digest, Sha256};
use wasmi::{Config, Engine, Linker, Memory, Module, Store, StoreLimitsBuilder, TrapCode, TypedFunc};

const MAX_CACHED_WASMI_MODULES: usize = 8;

fn shared_engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut engine_cfg = Config::default();
        engine_cfg.consume_fuel(true);
        Engine::new(&engine_cfg)
    })
}

fn compile_or_cached_module(engine: &Engine, wasm_bytes: &[u8]) -> Result<Module, GuestLoadError> {
    static CACHE: OnceLock<Mutex<VecDeque<([u8; 32], Module)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(VecDeque::with_capacity(MAX_CACHED_WASMI_MODULES)));
    let key: [u8; 32] = Sha256::digest(wasm_bytes).into();

    {
        let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = guard.iter().position(|(k, _)| *k == key) {
            let (k, module) = guard.remove(pos).expect("valid index");
            let cloned = module.clone();
            guard.push_front((k, module));
            return Ok(cloned);
        }
    }

    let module =
        Module::new(engine, wasm_bytes).map_err(|e| GuestLoadError::Compile(e.to_string()))?;

    {
        let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = guard.iter().position(|(k, _)| *k == key) {
            let (k, existing) = guard.remove(pos).expect("valid index");
            guard.push_front((k, existing));
        } else {
            if guard.len() >= MAX_CACHED_WASMI_MODULES {
                guard.pop_back();
            }
            guard.push_front((key, module.clone()));
        }
    }

    Ok(module)
}

use crate::error::{GuestLoadError, GuestTrapKind};

use super::backend::{BackendTrap, GuestBackend};
use super::host_core::GuestHostCore;
use super::WasmGuestLimits;

use imports::{register_nv_host_imports, WasmiHostState};

type DirectMsgFn = TypedFunc<(u32, u32, u64, i32, u32, u32, u32), u32>;

/// Resolved `nv_guest` v1 exports from an instantiated `wasmi` module.
struct WasmiExports {
    abi_info: TypedFunc<u32, u32>,
    alloc: TypedFunc<u32, u32>,
    free: TypedFunc<(u32, u32), ()>,
    create: TypedFunc<(u32, u32, u32, u32, u32), u32>,
    destroy: TypedFunc<u32, ()>,
    render: TypedFunc<(u32, u64), u64>,
    dispatch: TypedFunc<(u32, u32, u32), u32>,
    drain_captures: TypedFunc<u32, u64>,
    tick: TypedFunc<(u32, u64, u32), u64>,
    collect_overrides: TypedFunc<(u32, u64), u64>,
    set_props: TypedFunc<(u32, u32, u32, u32), u32>,
    snapshot: TypedFunc<u32, u64>,
    direct_msg: DirectMsgFn,
    drain_emitted: Option<TypedFunc<u32, u64>>,
}

/// Owned `wasmi` 2.0.x sandbox backend driving one `nv_guest` instance.
pub(crate) struct WasmiBackend {
    store: Store<WasmiHostState>,
    memory: Memory,
    exports: WasmiExports,
}

impl WasmiBackend {
    /// Compiles `wasm_bytes`, configures `StoreLimits` + fuel metering, wires `nv_host` imports,
    /// instantiates the module, and resolves all `nv_guest` v1 exports.
    pub(crate) fn instantiate(
        wasm_bytes: &[u8],
        limits: WasmGuestLimits,
        host_core: GuestHostCore,
    ) -> Result<Self, GuestLoadError> {
        let engine = shared_engine();
        let module = compile_or_cached_module(engine, wasm_bytes)?;

        let store_limits = StoreLimitsBuilder::new()
            .memory_size(limits.max_memory_bytes)
            .table_elements(limits.max_table_elements)
            .instances(1)
            .build();

        let host_state = WasmiHostState {
            core: host_core,
            limits: store_limits,
            memory: None,
        };
        let mut store = Store::new(engine, host_state);
        store.limiter(|state| &mut state.limits);
        store
            .set_fuel(limits.create_fuel)
            .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

        let mut linker = Linker::new(engine);
        register_nv_host_imports(&mut linker)?;

        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

        let memory = instance
            .get_memory(&store, "memory")
            .ok_or(GuestLoadError::MissingExport("memory"))?;
        store.data_mut().memory = Some(memory);

        let exports = WasmiExports {
            abi_info: instance
                .get_typed_func(&store, "nv_guest_abi_info")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_abi_info"))?,
            alloc: instance
                .get_typed_func(&store, "nv_hybrid_alloc")
                .map_err(|_| GuestLoadError::MissingExport("nv_hybrid_alloc"))?,
            free: instance
                .get_typed_func(&store, "nv_hybrid_free")
                .map_err(|_| GuestLoadError::MissingExport("nv_hybrid_free"))?,
            create: instance
                .get_typed_func(&store, "nv_guest_create")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_create"))?,
            destroy: instance
                .get_typed_func(&store, "nv_guest_destroy")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_destroy"))?,
            render: instance
                .get_typed_func(&store, "nv_guest_render")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_render"))?,
            dispatch: instance
                .get_typed_func(&store, "nv_guest_dispatch")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_dispatch"))?,
            drain_captures: instance
                .get_typed_func(&store, "nv_guest_drain_captures")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_drain_captures"))?,
            tick: instance
                .get_typed_func(&store, "nv_guest_tick")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_tick"))?,
            collect_overrides: instance
                .get_typed_func(&store, "nv_guest_collect_overrides")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_collect_overrides"))?,
            set_props: instance
                .get_typed_func(&store, "nv_guest_set_props")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_set_props"))?,
            snapshot: instance
                .get_typed_func(&store, "nv_guest_snapshot")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_snapshot"))?,
            direct_msg: instance
                .get_typed_func(&store, "nv_guest_direct_msg")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_direct_msg"))?,
            drain_emitted: instance.get_typed_func(&store, "nv_guest_drain_emitted").ok(),
        };

        Ok(Self {
            store,
            memory,
            exports,
        })
    }
}

fn classify_wasmi_trap(err: &wasmi::Error) -> BackendTrap {
    let message = err.to_string();
    let kind = match err.as_trap_code() {
        Some(TrapCode::OutOfFuel) => GuestTrapKind::FuelExhausted,
        _ => {
            if message.contains("fuel") {
                GuestTrapKind::FuelExhausted
            } else if message.contains("memory") || message.contains("grow") {
                GuestTrapKind::MemoryLimit
            } else {
                GuestTrapKind::WasmTrap
            }
        }
    };
    BackendTrap { kind, message }
}

impl GuestBackend for WasmiBackend {
    #[inline]
    fn set_fuel(&mut self, fuel: u64) {
        let _ = self.store.set_fuel(fuel);
    }

    #[inline]
    fn fuel_remaining(&self) -> u64 {
        self.store.get_fuel().unwrap_or(0)
    }

    #[inline]
    fn memory_bytes(&self) -> usize {
        self.memory.data(&self.store).len()
    }

    #[inline]
    fn host_core(&self) -> &GuestHostCore {
        &self.store.data().core
    }

    #[inline]
    fn host_core_mut(&mut self) -> &mut GuestHostCore {
        &mut self.store.data_mut().core
    }

    #[inline]
    fn read_linear_mem(&self, ptr: u32, len: u32) -> Option<&[u8]> {
        if len == 0 {
            return Some(&[]);
        }
        if ptr == 0 || (len as usize) > MAX_HOST_RPC_PAYLOAD_BYTES {
            return None;
        }
        let start = ptr as usize;
        let end = start.checked_add(len as usize)?;
        self.memory.data(&self.store).get(start..end)
    }

    #[inline]
    fn write_linear_mem(&mut self, ptr: u32, bytes: &[u8]) -> bool {
        if bytes.is_empty() {
            return true;
        }
        let start = ptr as usize;
        let Some(end) = start.checked_add(bytes.len()) else {
            return false;
        };
        let Some(dst) = self.memory.data_mut(&mut self.store).get_mut(start..end) else {
            return false;
        };
        dst.copy_from_slice(bytes);
        true
    }

    fn call_abi_info(&mut self, out_ptr: u32) -> Result<u32, BackendTrap> {
        self.exports
            .abi_info
            .call(&mut self.store, out_ptr)
            .map_err(|e| classify_wasmi_trap(&e))
    }

    fn call_alloc(&mut self, len: u32) -> Result<u32, BackendTrap> {
        self.exports
            .alloc
            .call(&mut self.store, len)
            .map_err(|e| classify_wasmi_trap(&e))
    }

    fn call_free(&mut self, ptr: u32, len: u32) -> Result<(), BackendTrap> {
        self.exports
            .free
            .call(&mut self.store, (ptr, len))
            .map_err(|e| classify_wasmi_trap(&e))
    }

    fn call_create(
        &mut self,
        surface_id: u32,
        platform_os: u32,
        platform_kind: u32,
        color_scheme: u32,
        dpr_bits: u32,
    ) -> Result<u32, BackendTrap> {
        self.exports
            .create
            .call(
                &mut self.store,
                (surface_id, platform_os, platform_kind, color_scheme, dpr_bits),
            )
            .map_err(|e| classify_wasmi_trap(&e))
    }

    fn call_destroy(&mut self, handle: u32) -> Result<(), BackendTrap> {
        self.exports
            .destroy
            .call(&mut self.store, handle)
            .map_err(|e| classify_wasmi_trap(&e))
    }

    fn call_render(&mut self, handle: u32, frame_id: u64) -> Result<u64, BackendTrap> {
        self.exports
            .render
            .call(&mut self.store, (handle, frame_id))
            .map_err(|e| classify_wasmi_trap(&e))
    }

    fn call_dispatch(&mut self, handle: u32, ptr: u32, len: u32) -> Result<u32, BackendTrap> {
        self.exports
            .dispatch
            .call(&mut self.store, (handle, ptr, len))
            .map_err(|e| classify_wasmi_trap(&e))
    }

    fn call_drain_captures(&mut self, handle: u32) -> Result<u64, BackendTrap> {
        self.exports
            .drain_captures
            .call(&mut self.store, handle)
            .map_err(|e| classify_wasmi_trap(&e))
    }

    fn call_tick(
        &mut self,
        handle: u32,
        now_ms: u64,
        phase_flags: u32,
    ) -> Result<u64, BackendTrap> {
        self.exports
            .tick
            .call(&mut self.store, (handle, now_ms, phase_flags))
            .map_err(|e| classify_wasmi_trap(&e))
    }

    fn call_collect_overrides(&mut self, handle: u32, now_ms: u64) -> Result<u64, BackendTrap> {
        self.exports
            .collect_overrides
            .call(&mut self.store, (handle, now_ms))
            .map_err(|e| classify_wasmi_trap(&e))
    }

    fn call_set_props(
        &mut self,
        handle: u32,
        kind: u32,
        ptr: u32,
        len: u32,
    ) -> Result<u32, BackendTrap> {
        self.exports
            .set_props
            .call(&mut self.store, (handle, kind, ptr, len))
            .map_err(|e| classify_wasmi_trap(&e))
    }

    fn call_snapshot(&mut self, handle: u32) -> Result<u64, BackendTrap> {
        self.exports
            .snapshot
            .call(&mut self.store, handle)
            .map_err(|e| classify_wasmi_trap(&e))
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
        self.exports
            .direct_msg
            .call(
                &mut self.store,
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
            .map_err(|e| classify_wasmi_trap(&e))
    }

    #[inline]
    fn has_drain_emitted(&self) -> bool {
        self.exports.drain_emitted.is_some()
    }

    fn call_drain_emitted(&mut self, handle: u32) -> Result<u64, BackendTrap> {
        let Some(func) = self.exports.drain_emitted else {
            return Err(BackendTrap {
                kind: GuestTrapKind::WasmTrap,
                message: "nv_guest_drain_emitted export not present".into(),
            });
        };
        func.call(&mut self.store, handle)
            .map_err(|e| classify_wasmi_trap(&e))
    }
}
