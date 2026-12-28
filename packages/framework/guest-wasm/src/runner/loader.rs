//! Engine-agnostic guest instantiation, `nv_guest_abi_info` handshake validation, and
//! `nv_guest_create` setup ([`GuestVm::instantiate`]).

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use nativeview_abi::{
    DirectHostRegistry, EventBatchBuf, NvGuestAbiInfo, SurfaceId, SurfaceToken,
    MAX_HOST_RPC_PAYLOAD_BYTES, NV_GUEST_ABI_INFO_BYTES, NV_GUEST_ABI_VERSION,
};
use nativeview_tables::tables::core_tables_schema_hash;
use nv_runtime::direct::wire_dispatch::{DirectWireDispatchConfig, DirectWireDispatcher};

use crate::error::{GuestLoadError, GuestLogBuffer};
use crate::policy::OriginPolicyProxy;
use crate::sanitize::Nv02Sanitizer;

use super::backend::{BackendInstance, GuestBackend, GuestEngineKind};
use super::calls::GuestVm;
use super::hooks::OverrideSyncState;
use super::host_core::GuestHostCore;
use super::queues::{GuestAsyncQueues, GuestWireSink};
use super::telemetry::GuestTelemetryState;
use super::WasmGuestLimits;

impl GuestVm {
    /// Compiles `wasm_bytes` on the selected [`GuestEngineKind`], wires all 5 `nv_host` imports,
    /// enforces `nv_guest_abi_info` BEFORE `nv_guest_create`, and returns a ready [`GuestVm`].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn instantiate(
        engine_kind: GuestEngineKind,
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
        deferred_inspector_calls: Option<crate::runner::host_core::DeferredInspectorQueue>,
        cache_dir: Option<&Path>,
    ) -> Result<Self, GuestLoadError> {
        limits.validate()?;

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

        let host_core = GuestHostCore {
            proxy,
            dispatcher,
            queues,
            logs,
            start_instant: Instant::now(),
            stashed_reply: None,
            host_callbacks: None,
            deferred_inspector_calls,
            abi_validated: false,
        };

        let backend =
            BackendInstance::instantiate(engine_kind, wasm_bytes, limits, host_core, cache_dir)?;

        let mut vm = Self {
            backend,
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
            override_decoded_buf: Vec::new(),
            override_settled_buf: Vec::new(),
            override_resource_buf: super::hooks::GuestResources::default(),
            override_param_buf: Vec::new(),
            emitted_buf: Vec::new(),
            ev_wire_buf: Vec::new(),
            ev_batch_buf: EventBatchBuf::new(),
            scratch_ptr: 0,
            scratch_cap: 0,
        };
        init_guard.armed = false;

        if let Err(err) = vm.validate_abi_handshake() {
            vm.teardown_host_resources();
            return Err(err);
        }
        // Only unlock `nv_host_call` / `nv_host_take_reply` after `nv_guest_abi_info` succeeds.
        vm.backend.host_core_mut().abi_validated = true;

        vm.set_fuel(vm.limits.create_fuel);
        let handle = match vm.backend.call_create(
            surface_id.raw(),
            platform_os,
            platform_kind,
            color_scheme,
            dpr.to_bits(),
        ) {
            Ok(h) => h,
            Err(trap) => {
                let state = vm.record_backend_trap("nv_guest_create", trap);
                return Err(GuestLoadError::Trap(state));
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
            .backend
            .call_alloc(NV_GUEST_ABI_INFO_BYTES as u32)
            .map_err(|e| GuestLoadError::AbiHandshakeFailed(e.message))?;
        if ptr == 0 {
            return Err(GuestLoadError::AbiHandshakeFailed(
                "nv_hybrid_alloc(16) returned null".into(),
            ));
        }
        let written = self
            .backend
            .call_abi_info(ptr)
            .map_err(|e| GuestLoadError::AbiHandshakeFailed(e.message))?;

        let raw_header = self
            .backend
            .read_linear_mem(ptr, NV_GUEST_ABI_INFO_BYTES as u32)
            .map(<[u8; NV_GUEST_ABI_INFO_BYTES]>::try_from)
            .and_then(Result::ok);

        self.backend
            .call_free(ptr, NV_GUEST_ABI_INFO_BYTES as u32)
            .map_err(|e| GuestLoadError::AbiHandshakeFailed(e.message))?;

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
