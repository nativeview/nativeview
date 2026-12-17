//! Wasmtime Cranelift JIT/AOT [`GuestBackend`] implementation isolated behind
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
mod imports;

use std::path::Path;
use std::sync::OnceLock;

use nativeview_abi::MAX_HOST_RPC_PAYLOAD_BYTES;
use wasmtime::{
    Config, Engine, Linker, Memory, OptLevel, Store, StoreLimitsBuilder, Trap, TypedFunc,
};

use crate::error::{GuestLoadError, GuestTrapKind};

use super::backend::{BackendTrap, GuestBackend};
use super::host_core::GuestHostCore;
use super::sandbox::{
    validate_guest_artifact_with_limits, DEFAULT_CALL_FUEL, DEFAULT_CREATE_FUEL,
    DEFAULT_EPOCH_CALL_MS, DEFAULT_EPOCH_CREATE_MS,
};
use super::WasmGuestLimits;

use cache::compile_or_cached_module;
use epoch::{EpochCallGuard, EpochWatchdog, EPOCH_TICK_MS};
use imports::{register_nv_host_imports, WasmtimeHostState};

type DirectMsgFn = TypedFunc<(u32, u32, u64, i32, u32, u32, u32), u32>;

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

/// Resolved `nv_guest` v1 exports from an instantiated Wasmtime module.
struct WasmtimeExports {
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

/// Owned Wasmtime Cranelift sandbox backend driving one `nv_guest` instance.
pub(crate) struct WasmtimeBackend {
    watchdog: &'static EpochWatchdog,
    store: Store<WasmtimeHostState>,
    memory: Memory,
    exports: WasmtimeExports,
    limits: WasmGuestLimits,
    current_fuel_budget: u64,
    last_fuel_remaining: u64,
    deadline_ticks: u64,
}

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
        register_nv_host_imports(&mut linker)?;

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

        let exports = WasmtimeExports {
            abi_info: instance
                .get_typed_func(&mut store, "nv_guest_abi_info")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_abi_info"))?,
            alloc: instance
                .get_typed_func(&mut store, "nv_hybrid_alloc")
                .map_err(|_| GuestLoadError::MissingExport("nv_hybrid_alloc"))?,
            free: instance
                .get_typed_func(&mut store, "nv_hybrid_free")
                .map_err(|_| GuestLoadError::MissingExport("nv_hybrid_free"))?,
            create: instance
                .get_typed_func(&mut store, "nv_guest_create")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_create"))?,
            destroy: instance
                .get_typed_func(&mut store, "nv_guest_destroy")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_destroy"))?,
            render: instance
                .get_typed_func(&mut store, "nv_guest_render")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_render"))?,
            dispatch: instance
                .get_typed_func(&mut store, "nv_guest_dispatch")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_dispatch"))?,
            drain_captures: instance
                .get_typed_func(&mut store, "nv_guest_drain_captures")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_drain_captures"))?,
            tick: instance
                .get_typed_func(&mut store, "nv_guest_tick")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_tick"))?,
            collect_overrides: instance
                .get_typed_func(&mut store, "nv_guest_collect_overrides")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_collect_overrides"))?,
            set_props: instance
                .get_typed_func(&mut store, "nv_guest_set_props")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_set_props"))?,
            snapshot: instance
                .get_typed_func(&mut store, "nv_guest_snapshot")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_snapshot"))?,
            direct_msg: instance
                .get_typed_func(&mut store, "nv_guest_direct_msg")
                .map_err(|_| GuestLoadError::MissingExport("nv_guest_direct_msg"))?,
            drain_emitted: instance
                .get_typed_func(&mut store, "nv_guest_drain_emitted")
                .ok(),
        };

        Ok(Self {
            watchdog,
            store,
            memory,
            exports,
            limits,
            current_fuel_budget: limits.create_fuel,
            last_fuel_remaining: limits.create_fuel,
            deadline_ticks: init_deadline,
        })
    }

    #[inline]
    fn invoke<R>(
        &mut self,
        f: impl FnOnce(&mut Store<WasmtimeHostState>, &WasmtimeExports) -> wasmtime::Result<R>,
    ) -> Result<R, BackendTrap> {
        let guard = EpochCallGuard::enter(self.watchdog, &mut self.store, self.deadline_ticks);
        let res = f(&mut self.store, &self.exports);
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
        None => {
            if message.contains("interrupt") || message.contains("epoch") || message.contains("fuel")
            {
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

impl GuestBackend for WasmtimeBackend {
    #[inline]
    fn set_fuel(&mut self, fuel: u64) {
        self.current_fuel_budget = fuel;
        self.last_fuel_remaining = fuel;
        self.deadline_ticks = compute_deadline_ticks(self.limits, fuel);
    }

    #[inline]
    fn fuel_remaining(&self) -> u64 {
        self.last_fuel_remaining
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
        self.invoke(|store, exports| exports.abi_info.call(store, out_ptr))
    }

    fn call_alloc(&mut self, len: u32) -> Result<u32, BackendTrap> {
        self.invoke(|store, exports| exports.alloc.call(store, len))
    }

    fn call_free(&mut self, ptr: u32, len: u32) -> Result<(), BackendTrap> {
        self.invoke(|store, exports| exports.free.call(store, (ptr, len)))
    }

    fn call_create(
        &mut self,
        surface_id: u32,
        platform_os: u32,
        platform_kind: u32,
        color_scheme: u32,
        dpr_bits: u32,
    ) -> Result<u32, BackendTrap> {
        self.invoke(|store, exports| {
            exports.create.call(
                store,
                (surface_id, platform_os, platform_kind, color_scheme, dpr_bits),
            )
        })
    }

    fn call_destroy(&mut self, handle: u32) -> Result<(), BackendTrap> {
        self.invoke(|store, exports| exports.destroy.call(store, handle))
    }

    fn call_render(&mut self, handle: u32, frame_id: u64) -> Result<u64, BackendTrap> {
        self.invoke(|store, exports| exports.render.call(store, (handle, frame_id)))
    }

    fn call_dispatch(&mut self, handle: u32, ptr: u32, len: u32) -> Result<u32, BackendTrap> {
        self.invoke(|store, exports| exports.dispatch.call(store, (handle, ptr, len)))
    }

    fn call_drain_captures(&mut self, handle: u32) -> Result<u64, BackendTrap> {
        self.invoke(|store, exports| exports.drain_captures.call(store, handle))
    }

    fn call_tick(
        &mut self,
        handle: u32,
        now_ms: u64,
        phase_flags: u32,
    ) -> Result<u64, BackendTrap> {
        self.invoke(|store, exports| exports.tick.call(store, (handle, now_ms, phase_flags)))
    }

    fn call_collect_overrides(&mut self, handle: u32, now_ms: u64) -> Result<u64, BackendTrap> {
        self.invoke(|store, exports| exports.collect_overrides.call(store, (handle, now_ms)))
    }

    fn call_set_props(
        &mut self,
        handle: u32,
        kind: u32,
        ptr: u32,
        len: u32,
    ) -> Result<u32, BackendTrap> {
        self.invoke(|store, exports| exports.set_props.call(store, (handle, kind, ptr, len)))
    }

    fn call_snapshot(&mut self, handle: u32) -> Result<u64, BackendTrap> {
        self.invoke(|store, exports| exports.snapshot.call(store, handle))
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
        self.invoke(|store, exports| {
            exports.direct_msg.call(
                store,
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
        })
    }

    #[inline]
    fn has_drain_emitted(&self) -> bool {
        self.exports.drain_emitted.is_some()
    }

    fn call_drain_emitted(&mut self, handle: u32) -> Result<u64, BackendTrap> {
        if self.exports.drain_emitted.is_none() {
            return Err(BackendTrap {
                kind: GuestTrapKind::WasmTrap,
                message: "nv_guest_drain_emitted export not present".into(),
            });
        }
        self.invoke(|store, exports| {
            exports
                .drain_emitted
                .as_ref()
                .expect("checked above")
                .call(store, handle)
        })
    }
}

#[cfg(test)]
mod tests;
