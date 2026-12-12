//! `wasmi` 2.0.x module compilation, `StoreLimits` setup, `nv_host` import linking,
//! `nv_guest_abi_info` handshake validation, and `nv_guest_create` instantiation.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use nativeview_abi::{
    DirectHostRegistry, NvGuestAbiInfo, SurfaceId, SurfaceToken, MAX_HOST_RPC_PAYLOAD_BYTES,
    NV_GUEST_ABI_INFO_BYTES, NV_GUEST_ABI_VERSION,
};
use nativeview_tables::tables::core_tables_schema_hash;
use nv_runtime::direct::wire_dispatch::{DirectWireDispatchConfig, DirectWireDispatcher};
use wasmi::{Config, Engine, Linker, Module, Store, StoreLimitsBuilder};

use crate::error::{GuestLoadError, GuestLogBuffer};
use crate::policy::OriginPolicyProxy;
use crate::sanitize::Nv02Sanitizer;

use super::calls::{read_linear_mem, GuestExports, GuestVm, OverrideSyncState};
use super::imports::{register_nv_host_imports, HostState};
use super::queues::{GuestAsyncQueues, GuestWireSink};
use super::telemetry::GuestTelemetryState;
use super::WasmGuestLimits;

impl GuestVm {
    /// Compiles `wasm_bytes`, wires all 5 `nv_host` imports, enforces `nv_guest_abi_info` BEFORE
    /// `nv_guest_create`, and returns a ready [`GuestVm`].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn instantiate(
        wasm_bytes: &[u8],
        surface_id: SurfaceId,
        platform_os: u32,
        platform_kind: u32,
        color_scheme: u32,
        dpr: f32,
        limits: WasmGuestLimits,
        sanitizer: Nv02Sanitizer,
        proxy: Arc<OriginPolicyProxy>,
        queues: Arc<GuestAsyncQueues>,
        logs: Arc<Mutex<GuestLogBuffer>>,
        override_sync: Arc<OverrideSyncState>,
        telemetry: Arc<GuestTelemetryState>,
    ) -> Result<Self, GuestLoadError> {
        limits.validate()?;

        let mut engine_cfg = Config::default();
        engine_cfg.consume_fuel(true);
        let engine = Engine::new(&engine_cfg);

        let module = Module::new(&engine, wasm_bytes)
            .map_err(|e| GuestLoadError::Compile(e.to_string()))?;

        let reload_gen = proxy.reload_gen();
        let surface_token = SurfaceToken::new(surface_id, reload_gen as u32);

        let sink = Arc::new(GuestWireSink::new(Arc::clone(&proxy), Arc::clone(&queues)));
        // Pass `None` for `DirectCallPolicy` because `handle_nv_host_call` already evaluates and
        // rewrites every Direct-FFI call through `OriginPolicyProxy::evaluate_call` once.
        let dispatcher = Arc::new(DirectWireDispatcher::new(
            surface_token,
            sink,
            None,
            DirectWireDispatchConfig::new(MAX_HOST_RPC_PAYLOAD_BYTES),
        ));
        dispatcher.observe_events(reload_gen);

        // Ensures any init failure (before `GuestVm` takes ownership) tears down host event
        // observers, advances `reload_gen`, clears queues, and notifies `DirectHostRegistry`.
        let mut init_guard = InitTeardownGuard {
            armed: true,
            surface_token,
            proxy: Arc::clone(&proxy),
            dispatcher: Arc::clone(&dispatcher),
            queues: Arc::clone(&queues),
        };

        let store_limits = StoreLimitsBuilder::new()
            .memory_size(limits.max_memory_bytes)
            .table_elements(limits.max_table_elements)
            .instances(1)
            .build();

        let host_state = HostState {
            limits: store_limits,
            proxy: Arc::clone(&proxy),
            dispatcher: Arc::clone(&dispatcher),
            queues,
            logs,
            start_instant: Instant::now(),
            stashed_reply: None,
            host_callbacks: None,
            memory: None,
            abi_validated: false,
        };
        let mut store = Store::new(&engine, host_state);
        store.limiter(|state| &mut state.limits);
        store
            .set_fuel(limits.create_fuel)
            .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

        let mut linker = Linker::new(&engine);
        register_nv_host_imports(&mut linker)?;

        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

        let memory = instance
            .get_memory(&store, "memory")
            .ok_or(GuestLoadError::MissingExport("memory"))?;
        store.data_mut().memory = Some(memory);

        let exports = GuestExports {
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

        let mut vm = Self {
            store,
            memory,
            exports,
            handle: 0,
            limits,
            surface_token,
            sanitizer,
            override_sync,
            telemetry,
            last_fuel_budget: limits.create_fuel,
            trapped: None,
            torn_down: false,
            needs_keyframe_fuel: true,
            render_buf: Vec::new(),
            snapshot_buf: Vec::new(),
            capture_buf: Vec::new(),
            override_buf: Vec::new(),
            emitted_buf: Vec::new(),
            ev_wire_buf: Vec::new(),
        };
        init_guard.armed = false;

        if let Err(err) = vm.validate_abi_handshake() {
            vm.teardown_host_resources();
            return Err(err);
        }
        // Only unlock `nv_host_call` / `nv_host_take_reply` after `nv_guest_abi_info` succeeds.
        vm.store.data_mut().abi_validated = true;

        vm.set_fuel(vm.limits.create_fuel);
        let handle = match vm.exports.create.call(
            &mut vm.store,
            (
                surface_id.raw(),
                platform_os,
                platform_kind,
                color_scheme,
                dpr.to_bits(),
            ),
        ) {
            Ok(h) => h,
            Err(e) => {
                let trap = vm.record_wasmi_trap("nv_guest_create", &e);
                return Err(GuestLoadError::Trap(trap));
            }
        };
        if handle == 0 {
            vm.teardown_host_resources();
            return Err(GuestLoadError::CreateFailed);
        }
        vm.handle = handle;
        let create_used = vm.limits.create_fuel.saturating_sub(vm.fuel_remaining());
        let remaining = vm.limits.call_fuel.saturating_sub(create_used);
        vm.telemetry
            .record_call(vm.memory_bytes(), vm.limits.call_fuel, remaining);
        Ok(vm)
    }

    fn validate_abi_handshake(&mut self) -> Result<(), GuestLoadError> {
        self.set_fuel(self.limits.call_fuel);
        let ptr = self
            .exports
            .alloc
            .call(&mut self.store, NV_GUEST_ABI_INFO_BYTES as u32)
            .map_err(|e| GuestLoadError::AbiHandshakeFailed(e.to_string()))?;
        if ptr == 0 {
            return Err(GuestLoadError::AbiHandshakeFailed(
                "nv_hybrid_alloc(16) returned null".into(),
            ));
        }
        let written = self
            .exports
            .abi_info
            .call(&mut self.store, ptr)
            .map_err(|e| GuestLoadError::AbiHandshakeFailed(e.to_string()))?;

        let raw_header = read_linear_mem(&self.store, self.memory, ptr, NV_GUEST_ABI_INFO_BYTES as u32)
            .map(<[u8; NV_GUEST_ABI_INFO_BYTES]>::try_from)
            .and_then(Result::ok);

        self.exports
            .free
            .call(&mut self.store, (ptr, NV_GUEST_ABI_INFO_BYTES as u32))
            .map_err(|e| GuestLoadError::AbiHandshakeFailed(e.to_string()))?;

        if written != NV_GUEST_ABI_INFO_BYTES as u32 {
            return Err(GuestLoadError::AbiHandshakeFailed(format!(
                "nv_guest_abi_info returned {written}, expected {NV_GUEST_ABI_INFO_BYTES}"
            )));
        }
        let header_bytes = raw_header.ok_or_else(|| {
            GuestLoadError::AbiHandshakeFailed(
                "nv_guest_abi_info out_ptr out of linear memory bounds".into(),
            )
        })?;
        let info = NvGuestAbiInfo::from_le_bytes(&header_bytes)
            .map_err(|e| GuestLoadError::AbiHandshakeFailed(e.to_string()))?;

        let expected_schema = core_tables_schema_hash();
        if info.abi_version != NV_GUEST_ABI_VERSION || info.table_schema_hash != expected_schema {
            return Err(GuestLoadError::IncompatibleAbi {
                expected_version: NV_GUEST_ABI_VERSION,
                actual_version: info.abi_version,
                expected_schema_hash: expected_schema,
                actual_schema_hash: info.table_schema_hash,
            });
        }
        Ok(())
    }
}

struct InitTeardownGuard {
    armed: bool,
    surface_token: SurfaceToken,
    proxy: Arc<OriginPolicyProxy>,
    dispatcher: Arc<DirectWireDispatcher>,
    queues: Arc<GuestAsyncQueues>,
}

impl Drop for InitTeardownGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = self.proxy.advance_reload_gen();
            self.dispatcher.shutdown();
            self.queues.clear_all();
            DirectHostRegistry::global().notify_surface_teardown(self.surface_token);
        }
    }
}
