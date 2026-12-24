//! Thin Wasmtime Cranelift JIT/AOT [`StoreWasmEngine`] adapter isolated behind
//! `feature = "engine-wasmtime"`.
//!
//! Security & performance properties:
//! - Two-tier Cranelift native codegen (ARM64 / x86_64) with default Spectre v1 bounds-check
//!   mitigations and 64-bit virtual guard pages:
//!   - Tier-1 (`fast_cold_engine`, `OptLevel::None`) for immediate cold-start compilation without
//!     blocking on `OptLevel::Speed` or `.cwasm` disk I/O.
//!   - Tier-2 (`optimized_engine`, `OptLevel::Speed`) for warm `.cwasm` disk deserialization and
//!     deduplicated background AOT compilation + `.cwasm` persistence.
//! - Deterministic DoS protection via epoch interruption (`epoch_interruption(true)`) backed by
//!   one zero-idle-CPU [`epoch::EpochCallGuard`] watchdog ticking both engines together.
//! - Hard `StoreLimits` (`memory_size`, `table_elements`, `memories(1)`, `tables(4)`,
//!   `instances(1)`) + pre-compilation import allowlist (`nv_host::*` only, zero WASI).
//! - Process-wide 8-entry compiled-module LRUs + optional private-directory `.cwasm` AOT disk
//!   cache keyed by `(wasm_sha256, engine_compat_hash)`.

mod cache;
mod epoch;

use std::path::Path;
use std::sync::OnceLock;

use wasmtime::{
    Caller, Config, Engine, Instance, Linker, Memory, OptLevel, Store, StoreLimits,
    StoreLimitsBuilder, Trap, TypedFunc,
};

use crate::error::{GuestLoadError, GuestTrapKind};

use super::backend::BackendTrap;
use super::host_core::GuestHostCore;
use super::sandbox::{
    validate_guest_artifact_with_limits, DEFAULT_CALL_FUEL, DEFAULT_CREATE_FUEL,
    DEFAULT_EPOCH_CALL_MS, DEFAULT_EPOCH_CREATE_MS,
};
use super::store_backend::{
    classify_trap_message, impl_wasm_typed_call, register_store_host_imports, StoreBackend,
    StoreHostState, StoreWasmEngine,
};
use super::WasmGuestLimits;

use cache::compile_or_cached_module;
use epoch::{EpochCallGuard, EpochWatchdog, EPOCH_TICK_MS};

type WasmtimeHostState = StoreHostState<StoreLimits, Memory>;

fn build_engine(opt_level: OptLevel) -> Engine {
    let mut cfg = Config::new();
    cfg.cranelift_opt_level(opt_level);
    cfg.epoch_interruption(true);
    cfg.parallel_compilation(true);
    // Explicitly keep Spectre v1 heap/table bounds-check mitigations enabled (Wasmtime default).
    // SAFETY: Both are standard documented Cranelift boolean settings.
    unsafe {
        cfg.cranelift_flag_set("enable_heap_access_spectre_mitigation", "true");
        cfg.cranelift_flag_set("enable_table_access_spectre_mitigation", "true");
    }
    Engine::new(&cfg).expect("Wasmtime Engine initialization with standard Cranelift config")
}

/// Tier-1 Wasmtime engine (`OptLevel::None`) for low-latency cold starts. Never persists `.cwasm`.
pub(crate) fn fast_cold_engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| build_engine(OptLevel::None))
}

/// Tier-2 Wasmtime engine (`OptLevel::Speed`) for warm `.cwasm` disk loads and background AOT.
pub(crate) fn optimized_engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| build_engine(OptLevel::Speed))
}

fn all_engines() -> &'static [&'static Engine] {
    static ENGINES: OnceLock<[&'static Engine; 2]> = OnceLock::new();
    ENGINES.get_or_init(|| [fast_cold_engine(), optimized_engine()])
}

fn compute_deadline_ticks(limits: WasmGuestLimits, fuel: u64) -> u64 {
    let is_create_budget = fuel >= limits.create_fuel && limits.create_fuel > limits.call_fuel;
    let (base_ms, default_ms, default_fuel) = if is_create_budget {
        (
            limits.epoch_create_ms,
            DEFAULT_EPOCH_CREATE_MS,
            DEFAULT_CREATE_FUEL,
        )
    } else {
        (
            limits.epoch_call_ms,
            DEFAULT_EPOCH_CALL_MS,
            DEFAULT_CALL_FUEL,
        )
    };
    let effective_ms = if base_ms == default_ms && fuel < default_fuel {
        let scaled = (u128::from(fuel) * u128::from(base_ms)) / u128::from(default_fuel);
        (scaled as u64).max(EPOCH_TICK_MS * 2)
    } else {
        base_ms
    };
    effective_ms.div_ceil(EPOCH_TICK_MS).max(2)
}

fn classify_wasmtime_trap(err: &wasmtime::Error) -> BackendTrap {
    let message = err.to_string();
    let kind = match err.downcast_ref::<Trap>() {
        Some(Trap::Interrupt | Trap::OutOfFuel) => GuestTrapKind::FuelExhausted,
        Some(_) => GuestTrapKind::WasmTrap,
        None => classify_trap_message(&message, true),
    };
    BackendTrap { kind, message }
}

/// Thin Wasmtime Cranelift engine adapter with epoch preemption for [`StoreBackend`].
pub(crate) struct WasmtimeEngine {
    watchdog: &'static EpochWatchdog,
    limits: WasmGuestLimits,
    current_fuel_budget: u64,
    last_fuel_remaining: u64,
    deadline_ticks: u64,
}

impl StoreWasmEngine for WasmtimeEngine {
    type Store = Store<WasmtimeHostState>;
    type Memory = Memory;
    type Instance = Instance;
    type Error = wasmtime::Error;
    type TypedFunc<P, R> = TypedFunc<P, R>;

    #[inline]
    fn set_fuel(&mut self, _store: &mut Self::Store, fuel: u64) {
        self.current_fuel_budget = fuel;
        self.last_fuel_remaining = fuel;
        self.deadline_ticks = compute_deadline_ticks(self.limits, fuel);
    }

    #[inline]
    fn fuel_remaining(&self, _store: &Self::Store) -> u64 {
        self.last_fuel_remaining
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
        let guard = EpochCallGuard::enter(self.watchdog, store, self.deadline_ticks);
        let res = f(store);
        let elapsed = guard.elapsed_ticks();
        drop(guard);
        let scaled = if self.deadline_ticks == 0 {
            0
        } else {
            ((u128::from(self.current_fuel_budget) * u128::from(elapsed))
                / u128::from(self.deadline_ticks))
            .min(u128::from(self.current_fuel_budget)) as u64
        };
        let consumed = if self.current_fuel_budget > 0 {
            scaled.max(1)
        } else {
            0
        };
        match res {
            Ok(val) => {
                self.last_fuel_remaining = self.last_fuel_remaining.saturating_sub(consumed);
                Ok(val)
            }
            Err(err) => {
                let trap = classify_wasmtime_trap(&err);
                if trap.kind == GuestTrapKind::FuelExhausted {
                    self.last_fuel_remaining = 0;
                } else {
                    self.last_fuel_remaining = self.last_fuel_remaining.saturating_sub(consumed);
                }
                Err(trap)
            }
        }
    }
}

impl_wasm_typed_call!(WasmtimeEngine, store => store);

/// Owned Wasmtime Cranelift sandbox backend driving one `nv_guest` instance.
pub(crate) type WasmtimeBackend = StoreBackend<WasmtimeEngine>;

impl WasmtimeBackend {
    /// Validates `wasm_bytes` against `limits` + the `nv_host` import allowlist, compiles (or
    /// loads from LRU / private `.cwasm` cache), configures `StoreLimits` + epoch interruption,
    /// instantiates the module, and resolves all `nv_guest` v1 exports.
    pub(crate) fn instantiate(
        wasm_bytes: &[u8],
        limits: WasmGuestLimits,
        host_core: GuestHostCore,
        cache_dir: Option<&Path>,
    ) -> Result<Self, GuestLoadError> {
        validate_guest_artifact_with_limits(wasm_bytes, limits)?;

        let watchdog = EpochWatchdog::ensure_started(all_engines())?;
        let module = compile_or_cached_module(wasm_bytes, cache_dir)?;
        let engine = module.engine();

        let store_limits = StoreLimitsBuilder::new()
            .memory_size(limits.max_memory_bytes)
            .table_elements(limits.max_table_elements)
            .memories(1)
            .tables(4)
            .instances(1)
            .build();

        let host_state = WasmtimeHostState {
            core: host_core,
            limits: store_limits,
            memory: None,
        };
        let mut store = Store::new(engine, host_state);
        store.limiter(|state| &mut state.limits);

        let mut linker = Linker::new(engine);
        register_store_host_imports!(&mut linker, Caller<'_, WasmtimeHostState>)?;

        let init_deadline = compute_deadline_ticks(limits, limits.create_fuel);
        let instance = {
            let _guard = EpochCallGuard::enter(watchdog, &mut store, init_deadline);
            linker
                .instantiate(&mut store, &module)
                .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?
        };

        let memory = instance
            .get_memory(&mut store, "memory")
            .ok_or(GuestLoadError::MissingExport("memory"))?;
        store.data_mut().memory = Some(memory);

        let adapter = WasmtimeEngine {
            watchdog,
            limits,
            current_fuel_budget: limits.create_fuel,
            last_fuel_remaining: limits.create_fuel,
            deadline_ticks: init_deadline,
        };
        Self::from_instance(adapter, store, memory, &instance)
    }
}

#[cfg(test)]
mod tests;
