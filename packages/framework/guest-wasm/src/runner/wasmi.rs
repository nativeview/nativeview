//! Thin `wasmi` 2.0.x [`StoreWasmEngine`] adapter isolated behind `feature = "engine-wasmi"`.

use std::sync::OnceLock;

use sha2::{Digest, Sha256};
use wasmi::{
    Caller, Config, Engine, Instance, Linker, Memory, Module, Store, StoreLimits,
    StoreLimitsBuilder, TrapCode, TypedFunc,
};

use crate::error::{GuestLoadError, GuestTrapKind};

use super::backend::BackendTrap;
use super::host_core::GuestHostCore;
use super::module_cache::LockedModuleLru;
use super::store_backend::{
    classify_trap_message, impl_wasm_typed_call, register_store_host_imports, StoreBackend,
    StoreHostState, StoreWasmEngine,
};
use super::WasmGuestLimits;

const MAX_CACHED_WASMI_MODULES: usize = 8;

type WasmiHostState = StoreHostState<StoreLimits, Memory>;

static MODULE_CACHE: LockedModuleLru<[u8; 32], Module> =
    LockedModuleLru::new(MAX_CACHED_WASMI_MODULES);

fn shared_engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut engine_cfg = Config::default();
        engine_cfg.consume_fuel(true);
        Engine::new(&engine_cfg)
    })
}

fn compile_or_cached_module(engine: &Engine, wasm_bytes: &[u8]) -> Result<Module, GuestLoadError> {
    let key: [u8; 32] = Sha256::digest(wasm_bytes).into();
    MODULE_CACHE.get_or_try_insert(key, || {
        Module::new(engine, wasm_bytes).map_err(|e| GuestLoadError::Compile(e.to_string()))
    })
}

fn classify_wasmi_trap(err: &wasmi::Error) -> BackendTrap {
    let message = err.to_string();
    let kind = match err.as_trap_code() {
        Some(TrapCode::OutOfFuel) => GuestTrapKind::FuelExhausted,
        _ => classify_trap_message(&message, false),
    };
    BackendTrap { kind, message }
}

/// Thin `wasmi` 2.0.x engine adapter for [`StoreBackend`].
pub(crate) struct WasmiEngine;

impl StoreWasmEngine for WasmiEngine {
    type Store = Store<WasmiHostState>;
    type Memory = Memory;
    type Instance = Instance;
    type Error = wasmi::Error;
    type TypedFunc<P, R> = TypedFunc<P, R>;

    #[inline]
    fn set_fuel(&mut self, store: &mut Self::Store, fuel: u64) {
        let _ = store.set_fuel(fuel);
    }

    #[inline]
    fn fuel_remaining(&self, store: &Self::Store) -> u64 {
        store.get_fuel().unwrap_or(0)
    }

    #[inline]
    fn memory_data<'a>(memory: &Self::Memory, store: &'a Self::Store) -> &'a [u8] {
        memory.data(store)
    }

    #[inline]
    fn memory_data_mut<'a>(memory: &Self::Memory, store: &'a mut Self::Store) -> &'a mut [u8] {
        memory.data_mut(store)
    }

    #[inline]
    fn host_core(store: &Self::Store) -> &GuestHostCore {
        &store.data().core
    }

    #[inline]
    fn host_core_mut(store: &mut Self::Store) -> &mut GuestHostCore {
        &mut store.data_mut().core
    }

    #[inline]
    fn invoke<R>(
        &mut self,
        store: &mut Self::Store,
        f: impl FnOnce(&mut Self::Store) -> Result<R, Self::Error>,
    ) -> Result<R, BackendTrap> {
        f(store).map_err(|e| classify_wasmi_trap(&e))
    }
}

impl_wasm_typed_call!(WasmiEngine, store => &*store);

/// Owned `wasmi` 2.0.x sandbox backend driving one `nv_guest` instance.
pub(crate) type WasmiBackend = StoreBackend<WasmiEngine>;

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
        register_store_host_imports!(&mut linker, Caller<'_, WasmiHostState>)?;

        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

        let memory = instance
            .get_memory(&store, "memory")
            .ok_or(GuestLoadError::MissingExport("memory"))?;
        store.data_mut().memory = Some(memory);

        Self::from_instance(WasmiEngine, store, memory, &instance)
    }
}
