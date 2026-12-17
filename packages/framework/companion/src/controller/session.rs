//! Session attachment helpers (`connect_pair`, `attach_guest_bundle`, `enter_error_recovery`)
//! extracted from `controller/mod.rs` to keep every source module compact.

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use nativeview_abi::{NvMapEntry, NvPropsRef, NvStrSlice, NvValue};
use nativeview_guest_wasm::{
    GuestExecutionMode, GuestTrapState, LoadedGuestBundle, OriginId, OriginPolicyConfig,
    PermissionStore, TrustTier, WasmGuestApp, WasmGuestConfig, WasmGuestLimits,
};

use nv_runtime::{RuntimeApp, SurfaceRuntimeRef};

use crate::storage::{trust_tier_to_u8, OriginRecord, RecentAppEntry, RecentPairEntry};
use crate::ui::create_error_recovery_app;

use super::{
    ActiveGuestInfo, ActivePairInfo, CompanionController, CompanionError, CompanionMode,
    RecoveryErrorInfo, ReloadSource,
};

impl CompanionController {
    pub(super) fn connect_pair(
        self: &Arc<Self>,
        raw_uri: &str,
        token: &str,
        info: ActivePairInfo,
    ) -> Result<(), CompanionError> {
        let primary = self.primary_ref()?;
        let was_pair_session = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            matches!(inner.mode, CompanionMode::PairSession(_))
        };
        if let Err(err) = primary.pair_connect(raw_uri, token) {
            if was_pair_session {
                let reload_src = ReloadSource::Pair {
                    raw_uri: raw_uri.to_owned(),
                    token: token.to_owned(),
                    info,
                };
                self.enter_error_recovery(
                    "Pair Reconnection Failed",
                    err.to_string(),
                    Some(raw_uri.to_owned()),
                    None,
                    Some(reload_src),
                    None,
                );
            }
            return Err(err.into());
        }
        let now_ms = Self::current_timestamp_ms();
        let port = if info.quic_port != 0 {
            info.quic_port
        } else {
            info.wss_port
        };
        self.store.record_recent_pair(RecentPairEntry {
            uri: info.uri.clone(),
            host: info.host.clone(),
            quic_port: info.quic_port,
            wss_port: info.wss_port,
            label: format!("{}:{port}", info.host),
            last_connected_ms: now_ms,
        });
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.mode = CompanionMode::PairSession(info.clone());
            inner.active_telemetry = None;
            inner.reload_source = Some(ReloadSource::Pair {
                raw_uri: raw_uri.to_owned(),
                token: token.to_owned(),
                info,
            });
        }
        self.guest_active.store(true, Ordering::Release);
        self.bump_revision();
        Ok(())
    }

    pub(super) fn attach_guest_bundle(
        self: &Arc<Self>,
        url: &str,
        bundle: LoadedGuestBundle,
        reload_source: ReloadSource,
    ) -> Result<(), CompanionError> {
        let primary = self.primary_ref()?;
        let cache_dir = self.config.data_root.as_ref().map(|r| r.join("cache"));
        let guest = prepare_guest(
            &bundle,
            &primary,
            self.config.guest_limits,
            self.config.allow_local_dev,
            Arc::clone(&self.permissions),
            cache_dir.as_deref(),
        )?;
        self.attach_prepared_guest(url, bundle, reload_source, guest)
    }

    pub(super) fn attach_prepared_guest(
        self: &Arc<Self>,
        url: &str,
        bundle: LoadedGuestBundle,
        reload_source: ReloadSource,
        guest: WasmGuestApp,
    ) -> Result<(), CompanionError> {
        let primary = self.primary_ref()?;
        let origin_id = OriginId::from_canonical_origin(&bundle.canonical_origin);
        let telemetry = guest.telemetry();
        primary.attach_app(Box::new(guest))?;

        let now_ms = Self::current_timestamp_ms();
        let wasm_size = bundle.wasm_bytes.len() as u64;
        self.store.record_recent_app(RecentAppEntry {
            url: url.to_owned(),
            canonical_origin: bundle.canonical_origin.clone(),
            origin_id: origin_id.as_hex().to_owned(),
            name: bundle.manifest.name.clone(),
            route: bundle.route_path.clone(),
            last_opened_ms: now_ms,
            wasm_size_bytes: wasm_size,
            trust_tier: trust_tier_to_u8(bundle.trust_tier),
        });
        self.store.record_known_origin(OriginRecord {
            origin_id: origin_id.as_hex().to_owned(),
            canonical_origin: bundle.canonical_origin.clone(),
            name: bundle.manifest.name.clone(),
            cached_wasm_bytes: wasm_size,
            last_visited_ms: now_ms,
        });

        let info = ActiveGuestInfo {
            origin_id,
            canonical_origin: bundle.canonical_origin,
            app_name: bundle.manifest.name,
            url: url.to_owned(),
            route: bundle.route_path,
            trust_tier: bundle.trust_tier,
            wasm_size_bytes: wasm_size,
            cache_hit: bundle.cache_hit,
            wasm_sha256: bundle.sha256,
            max_memory_bytes: self.config.guest_limits.max_memory_bytes,
        };
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.mode = CompanionMode::WasmGuest(info);
            inner.active_telemetry = Some(telemetry);
            inner.reload_source = Some(reload_source);
        }
        self.guest_active.store(true, Ordering::Release);
        self.bump_revision();
        Ok(())
    }

    pub(super) fn enter_error_recovery(
        self: &Arc<Self>,
        title: &str,
        detail: String,
        target_url: Option<String>,
        origin_id: Option<OriginId>,
        reload_source: Option<ReloadSource>,
        trap: Option<GuestTrapState>,
    ) {
        let is_trap = trap.is_some();
        let info = RecoveryErrorInfo {
            title: title.to_owned(),
            detail,
            target_url,
            origin_id,
            can_reload: reload_source.is_some(),
            trap,
        };
        let primary = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.mode = CompanionMode::ErrorRecovery(info.clone());
            if !is_trap {
                inner.active_telemetry = None;
            }
            inner.reload_source = reload_source;
            inner.primary.clone()
        };
        self.guest_active.store(false, Ordering::Release);
        if let Some(rt) = primary
            && rt.is_alive()
        {
            let recovery = create_error_recovery_app(rt.surface_id(), Arc::clone(self), info);
            let _ = rt.attach_app(Box::new(recovery));
        }
        self.bump_revision();
    }

    fn current_timestamp_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| u64::try_from(d.as_millis()).ok())
            .unwrap_or(0)
    }
}

/// Prepares a host-independent guest VM without attaching it to a UI surface.
pub(super) fn prepare_guest(
    bundle: &LoadedGuestBundle,
    primary: &SurfaceRuntimeRef,
    limits: WasmGuestLimits,
    allow_local_dev: bool,
    permissions: Arc<PermissionStore>,
    cache_dir: Option<&Path>,
) -> Result<WasmGuestApp, CompanionError> {
    let surface_id = primary.surface_id();
    let mut guest_cfg = WasmGuestConfig::new(
        surface_id,
        bundle.canonical_origin.clone(),
        permissions,
    );
    guest_cfg.execution_mode = GuestExecutionMode::DedicatedThread;
    // Skip persistent `.cwasm` AOT disk caching for `LocalDev` bundles: every dev save changes
    // the SHA-256, so Tier-1 `OptLevel::None` without background `.cwasm` compilation/writes
    // keeps hot-reload fast and avoids SSD write thrash.
    guest_cfg.cache_dir = if bundle.trust_tier == TrustTier::LocalDev {
        None
    } else {
        cache_dir.map(Path::to_path_buf)
    };
    guest_cfg.limits = limits;
    // Verified first-party signed bundles and explicit local-dev bundles opt out of JSC bytecode
    // fuel instrumentation to avoid linear disassembly and loop-header overhead while keeping
    // Memory/Table caps enforced. Untrusted third-party HTTPS bundles keep full fuel instrumentation.
    if matches!(
        bundle.trust_tier,
        TrustTier::VerifiedOfficial | TrustTier::LocalDev
    ) {
        guest_cfg.limits.jsc_fuel_instrumentation = false;
    }
    guest_cfg.sanitizer.asset_base = bundle
        .manifest
        .asset_base
        .clone()
        .or_else(|| Some(format!("{}/", bundle.canonical_origin)));
    guest_cfg.sanitizer.allow_local_dev = allow_local_dev;
    guest_cfg.policy = OriginPolicyConfig {
        canonical_origin: bundle.canonical_origin.clone(),
        surface_id: Some(surface_id),
        asset_base: guest_cfg.sanitizer.asset_base.clone(),
        allowed_http_origins: bundle.manifest.permissions.http_origins.clone(),
        allow_local_dev: allow_local_dev,
        ..OriginPolicyConfig::new(bundle.canonical_origin.clone())
    };

    let mut guest = WasmGuestApp::load(&bundle.wasm_bytes, guest_cfg).map_err(CompanionError::from)?;
    // The host's environment (toolkit, realized tables) and insets reach the guest before its
    // first frame: controls choose native or drawn rendering when they mount.
    let window_state = primary.window_state_events().map_err(CompanionError::from)?;
    if !window_state.is_empty() {
        let _ = guest.dispatch_host_events(&window_state);
    }
    // Deliver initial `route` prop (§5.1) and eagerly render + sanitize the first NV02 keyframe
    // off the UI thread so attaching on the UI thread is instant.
    let route_val = NvValue::str(NvStrSlice::from_str(&bundle.route_path));
    let route_entry = [NvMapEntry {
        key: NvStrSlice::from_str("route"),
        value: route_val,
    }];
    // SAFETY: `route_entry` and its `NvStrSlice` pointers stay valid for this synchronous call.
    let props = unsafe { NvPropsRef::from_slice(&route_entry) };
    guest.prime_initial_frame(Some(props));
    Ok(guest)
}
