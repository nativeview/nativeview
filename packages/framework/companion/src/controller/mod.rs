//! Companion shell state machine ([`CompanionController`]) driving atomic `SurfaceRuntime`
//! switching (`Launcher` <-> `WasmGuest` <-> `PairSession` <-> `ErrorRecovery`), binary
//! persistence via `nativeview-storage`, per-origin permission/storage inspection, and
//! lock-free Dev Sheet telemetry snapshots.

mod inspector;
mod types;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use nativeview_abi::{NvMapEntry, NvPropsRef, NvStrSlice, NvValue};
use nativeview_guest_wasm::{
    GuestTrapState, LoadedGuestBundle, ManifestLoader, ManifestLoaderConfig, OriginId,
    OriginPolicyConfig, PermissionStore, TrustTier, WasmGuestApp, WasmGuestConfig,
    WasmGuestTelemetry,
};
use nativeview_reactive::SharedSignal;
use nv_runtime::SurfaceRuntimeRef;

use crate::storage::{
    trust_tier_to_u8, CompanionStore, OriginRecord, RecentAppEntry, RecentPairEntry,
};
use crate::ui::{create_dev_sheet_app, create_error_recovery_app, create_launcher_app};
use crate::uri::CompanionUri;

pub use types::{
    ActiveGuestInfo, ActivePairInfo, CompanionCommand, CompanionConfig, CompanionError,
    CompanionMode, DevSheetSnapshot, OriginInspectorItem, RecoveryErrorInfo,
};

#[derive(Clone)]
pub(super) enum ReloadSource {
    NetworkUrl(String),
    InMemoryBundle {
        url: String,
        bundle: Box<LoadedGuestBundle>,
    },
    Pair {
        raw_uri: String,
        token: String,
        info: ActivePairInfo,
    },
}

pub(super) struct ControllerInner {
    pub(super) primary: Option<SurfaceRuntimeRef>,
    pub(super) dev_sheet: Option<SurfaceRuntimeRef>,
    pub(super) mode: CompanionMode,
    pub(super) active_telemetry: Option<WasmGuestTelemetry>,
    pub(super) reload_source: Option<ReloadSource>,
    pub(super) last_copied_link: Option<String>,
}

/// Central Companion Shell coordinator driving primary/dev-sheet surfaces, guest sandboxes,
/// pairing sessions, persistent recents, and origin permissions.
pub struct CompanionController {
    pub(super) config: CompanionConfig,
    loader: ManifestLoader,
    pub(super) store: CompanionStore,
    pub(super) permissions: Arc<PermissionStore>,
    pub(super) inner: Mutex<ControllerInner>,
    guest_active: AtomicBool,
    commands: Mutex<VecDeque<CompanionCommand>>,
    state_revision: SharedSignal<u64>,
    permissions_focus_nonce: SharedSignal<u64>,
}

impl CompanionController {
    /// Constructs a new [`CompanionController`] with `config`.
    #[must_use]
    pub fn new(config: CompanionConfig) -> Arc<Self> {
        let permissions = match &config.data_root {
            Some(root) => Arc::new(PermissionStore::with_data_root(root.clone())),
            None => Arc::new(PermissionStore::in_memory()),
        };
        let store = match &config.data_root {
            Some(root) => CompanionStore::with_data_root(root.clone()),
            None => CompanionStore::in_memory(),
        };
        let loader_cfg = ManifestLoaderConfig {
            allow_local_dev: config.allow_local_dev,
            pinned_keys: config.pinned_keys.clone(),
            cache_dir: config.data_root.as_ref().map(|r| r.join("cache")),
            http_config: config.http_config.clone(),
        };
        Arc::new(Self {
            config,
            loader: ManifestLoader::new(loader_cfg),
            store,
            permissions,
            inner: Mutex::new(ControllerInner {
                primary: None,
                dev_sheet: None,
                mode: CompanionMode::Launcher,
                active_telemetry: None,
                reload_source: None,
                last_copied_link: None,
            }),
            guest_active: AtomicBool::new(false),
            commands: Mutex::new(VecDeque::new()),
            state_revision: SharedSignal::new(0),
            permissions_focus_nonce: SharedSignal::new(0),
        })
    }

    /// Creates an in-memory [`CompanionController`] with default configuration.
    #[must_use]
    pub fn in_memory() -> Arc<Self> {
        Self::new(CompanionConfig::default())
    }

    /// Whether explicit local development mode (loopback `http://`) is enabled.
    #[inline]
    #[must_use]
    pub const fn allow_local_dev(&self) -> bool {
        self.config.allow_local_dev
    }

    /// Reactive revision counter bumped on every mode, recent-list, or permission mutation.
    #[inline]
    #[must_use]
    pub fn state_revision(&self) -> &SharedSignal<u64> {
        &self.state_revision
    }

    /// Reactive counter bumped when the Dev Sheet requests focusing the Permissions Inspector.
    #[inline]
    #[must_use]
    pub fn permissions_focus_nonce(&self) -> &SharedSignal<u64> {
        &self.permissions_focus_nonce
    }

    /// Borrows the underlying per-origin [`PermissionStore`].
    #[inline]
    #[must_use]
    pub fn permission_store(&self) -> &Arc<PermissionStore> {
        &self.permissions
    }

    /// Fast lock-free, zero-allocation check indicating whether a guest or pair session is active.
    #[inline]
    #[must_use]
    pub fn is_guest_active(&self) -> bool {
        self.guest_active.load(Ordering::Acquire)
    }

    /// Returns a cloned snapshot of the current [`CompanionMode`].
    #[must_use]
    pub fn mode(&self) -> CompanionMode {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .mode
            .clone()
    }

    /// Binds the primary host-owned `SurfaceRuntime` and mounts `CompanionLauncherApp`.
    pub fn attach_primary(
        self: &Arc<Self>,
        runtime: SurfaceRuntimeRef,
    ) -> Result<(), CompanionError> {
        let surface_id = runtime.surface_id();
        let launcher = create_launcher_app(surface_id, Arc::clone(self));
        runtime.attach_app(Box::new(launcher))?;
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.primary = Some(runtime);
            inner.mode = CompanionMode::Launcher;
            inner.active_telemetry = None;
            inner.reload_source = None;
        }
        self.guest_active.store(false, Ordering::Release);
        self.bump_revision();
        Ok(())
    }

    /// Binds (or detaches when `None`) the secondary host-owned Dev Sheet `SurfaceRuntime`.
    pub fn attach_dev_sheet(
        self: &Arc<Self>,
        runtime: Option<SurfaceRuntimeRef>,
    ) -> Result<(), CompanionError> {
        if let Some(ref rt) = runtime {
            let sheet = create_dev_sheet_app(rt.surface_id(), Arc::clone(self));
            rt.attach_app(Box::new(sheet))?;
        }
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.dev_sheet = runtime;
        }
        self.bump_revision();
        Ok(())
    }

    /// Parses and executes any canonical Companion URI (`nv://home`, `nv://open?url=...`,
    /// `nv://pair?...`, `https://...`, or loopback `http://...` in local dev mode).
    pub fn open_url(self: &Arc<Self>, raw: &str) -> Result<(), CompanionError> {
        let uri = CompanionUri::parse(raw, self.config.allow_local_dev)?;
        match uri {
            CompanionUri::Home => self.go_home(),
            CompanionUri::Pair { raw_uri, parsed } => {
                let info = ActivePairInfo {
                    uri: raw_uri.clone(),
                    host: parsed.host.clone(),
                    quic_port: parsed.quic_port.unwrap_or(0),
                    wss_port: parsed.wss_port.unwrap_or(0),
                };
                self.connect_pair(&raw_uri, &parsed.token, info)
            }
            CompanionUri::OpenUrl { target } => {
                let url = target.full_url.clone();
                match self.loader.load_for_url(&url) {
                    Ok(bundle) => {
                        let res = self.attach_guest_bundle(
                            &url,
                            bundle,
                            ReloadSource::NetworkUrl(url.clone()),
                        );
                        if let Err(ref err) = res {
                            self.enter_error_recovery(
                                "Failed to Start App",
                                err.to_string(),
                                Some(url.clone()),
                                Some(OriginId::from_canonical_origin(&target.canonical_origin)),
                                Some(ReloadSource::NetworkUrl(url)),
                                None,
                            );
                        }
                        res
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        self.enter_error_recovery(
                            "Unable to Load Origin",
                            msg.clone(),
                            Some(url.clone()),
                            Some(OriginId::from_canonical_origin(&target.canonical_origin)),
                            Some(ReloadSource::NetworkUrl(url)),
                            None,
                        );
                        Err(CompanionError::Manifest(msg))
                    }
                }
            }
        }
    }

    /// Attaches a pre-resolved [`LoadedGuestBundle`] directly to the primary surface.
    pub fn open_loaded_bundle(
        self: &Arc<Self>,
        url: &str,
        bundle: LoadedGuestBundle,
    ) -> Result<(), CompanionError> {
        let reload_source = ReloadSource::InMemoryBundle {
            url: url.to_owned(),
            bundle: Box::new(bundle.clone()),
        };
        let origin = OriginId::from_canonical_origin(&bundle.canonical_origin);
        let res = self.attach_guest_bundle(url, bundle, reload_source.clone());
        if let Err(ref err) = res {
            self.enter_error_recovery(
                "Failed to Start App",
                err.to_string(),
                Some(url.to_owned()),
                Some(origin),
                Some(reload_source),
                None,
            );
        }
        res
    }

    /// Convenience helper for loading raw `.wasm` bytes associated with `url` (validates
    /// `NormalizedTargetUrl`, ABI handshake, and sandbox limits identically to remote loads).
    pub fn open_wasm_bytes(
        self: &Arc<Self>,
        url: &str,
        app_name: &str,
        trust_tier: TrustTier,
        wasm_bytes: &[u8],
    ) -> Result<(), CompanionError> {
        let target = nativeview_guest_wasm::NormalizedTargetUrl::parse(
            url,
            self.config.allow_local_dev,
        )?;
        let sha256 = nativeview_guest_wasm::manifest::sha256_hex(wasm_bytes);
        let bundle = LoadedGuestBundle {
            canonical_origin: target.canonical_origin.clone(),
            route_prefix: "/".to_owned(),
            route_path: target.route_path.clone(),
            manifest: nativeview_guest_wasm::Manifest {
                schema_version: 1,
                app_id: format!("org.nativeview.{}", target.host),
                name: app_name.to_owned(),
                guest_abi_version: nativeview_abi::NV_GUEST_ABI_VERSION,
                table_schema_hash: None,
                asset_base: Some(format!("{}/", target.canonical_origin)),
                routes: Vec::new(),
                required_modules: Vec::new(),
                optional_modules: Vec::new(),
                permissions: nativeview_guest_wasm::ManifestPermissions::default(),
            },
            wasm_bytes: wasm_bytes.to_vec(),
            sha256,
            trust_tier,
            cache_hit: false,
        };
        self.open_loaded_bundle(&target.full_url, bundle)
    }

    /// Detaches any active WASM guest or pair session and mounts `CompanionLauncherApp`.
    pub fn go_home(self: &Arc<Self>) -> Result<(), CompanionError> {
        let primary = self.primary_ref()?;
        let _ = primary.pair_disconnect();
        let launcher = create_launcher_app(primary.surface_id(), Arc::clone(self));
        primary.attach_app(Box::new(launcher))?;
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.mode = CompanionMode::Launcher;
            inner.active_telemetry = None;
            inner.reload_source = None;
        }
        self.guest_active.store(false, Ordering::Release);
        self.bump_revision();
        Ok(())
    }

    /// Reloads the active WASM guest (or failed recovery target) or reconnects the active pair
    /// session.
    pub fn reload(self: &Arc<Self>) -> Result<(), CompanionError> {
        let source = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.reload_source.clone()
        };
        let Some(source) = source else {
            return Err(CompanionError::NothingToReload);
        };
        match source {
            ReloadSource::NetworkUrl(url) => self.open_url(&url),
            ReloadSource::InMemoryBundle { url, bundle } => self.open_loaded_bundle(&url, *bundle),
            ReloadSource::Pair {
                raw_uri,
                token,
                info,
            } => self.connect_pair(&raw_uri, &token, info),
        }
    }

    /// Checks whether the active guest trapped since the last tick and, if so, switches the
    /// primary surface to the host-owned error recovery screen.
    pub fn sync_trap_state(self: &Arc<Self>) -> bool {
        let (trap, info, reload_source) = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(ref tel) = inner.active_telemetry else {
                return false;
            };
            let Some(trap) = tel.trap_state() else {
                return false;
            };
            let info = match &inner.mode {
                CompanionMode::WasmGuest(g) => Some(g.clone()),
                _ => None,
            };
            (trap, info, inner.reload_source.clone())
        };

        let title = match trap.kind {
            nativeview_guest_wasm::GuestTrapKind::FuelExhausted => "App Unresponsive",
            nativeview_guest_wasm::GuestTrapKind::MemoryLimit => "Memory Limit Exceeded",
            nativeview_guest_wasm::GuestTrapKind::SanitizeViolation => "Blocked Unsafe Resource",
            _ => "Guest Execution Trap",
        };
        let detail = trap.to_string();
        let target_url = info.as_ref().map(|i| i.url.clone());
        let origin_id = info.as_ref().map(|i| i.origin_id.clone());
        self.enter_error_recovery(title, detail, target_url, origin_id, reload_source, Some(trap));
        true
    }

    /// Enqueues a UI-initiated navigation command to be executed safely outside
    /// `SurfaceRuntime::dispatch_events`.
    pub fn enqueue_command(&self, cmd: CompanionCommand) {
        self.commands
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(cmd);
        self.wake_surfaces();
    }

    /// Drains and executes all pending [`CompanionCommand`]s on the owner thread.
    /// Returns the number of commands processed.
    pub fn poll_commands(self: &Arc<Self>) -> Result<usize, CompanionError> {
        let mut count = 0usize;
        let mut first_err: Option<CompanionError> = None;
        loop {
            let next = self
                .commands
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .pop_front();
            let Some(cmd) = next else {
                break;
            };
            count += 1;
            let res = match cmd {
                CompanionCommand::OpenUri(uri) => self.open_url(&uri),
                CompanionCommand::GoHome => self.go_home(),
                CompanionCommand::Reload => self.reload(),
                CompanionCommand::OpenPermissions => {
                    let res = self.go_home();
                    self.permissions_focus_nonce.update_if(|n| {
                        *n = n.saturating_add(1);
                        true
                    });
                    res
                }
            };
            if let Err(err) = res
                && first_err.is_none()
            {
                first_err = Some(err);
            }
        }
        if let Some(err) = first_err {
            return Err(err);
        }
        Ok(count)
    }

    /// Records the most recently copied deep link (for Dev Sheet visual confirmation & tests).
    pub fn set_last_copied_link(&self, link: String) {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_copied_link = Some(link);
        self.bump_revision();
    }

    /// Returns the most recently copied deep link, if any.
    #[must_use]
    pub fn last_copied_link(&self) -> Option<String> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_copied_link
            .clone()
    }

    fn primary_ref(&self) -> Result<SurfaceRuntimeRef, CompanionError> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner
            .primary
            .clone()
            .filter(SurfaceRuntimeRef::is_alive)
            .ok_or(CompanionError::PrimaryNotAttached)
    }

    fn connect_pair(
        self: &Arc<Self>,
        raw_uri: &str,
        token: &str,
        info: ActivePairInfo,
    ) -> Result<(), CompanionError> {
        let primary = self.primary_ref()?;
        primary.pair_connect(raw_uri, token)?;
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

    fn attach_guest_bundle(
        self: &Arc<Self>,
        url: &str,
        bundle: LoadedGuestBundle,
        reload_source: ReloadSource,
    ) -> Result<(), CompanionError> {
        let primary = self.primary_ref()?;
        let origin_id = OriginId::from_canonical_origin(&bundle.canonical_origin);
        let mut guest_cfg = WasmGuestConfig::new(
            primary.surface_id(),
            bundle.canonical_origin.clone(),
            Arc::clone(&self.permissions),
        );
        guest_cfg.limits = self.config.guest_limits;
        guest_cfg.sanitizer.asset_base = bundle
            .manifest
            .asset_base
            .clone()
            .or_else(|| Some(format!("{}/", bundle.canonical_origin)));
        guest_cfg.sanitizer.allow_local_dev = self.config.allow_local_dev;
        guest_cfg.policy = OriginPolicyConfig {
            canonical_origin: bundle.canonical_origin.clone(),
            allowed_http_origins: bundle.manifest.permissions.http_origins.clone(),
            allow_local_dev: self.config.allow_local_dev,
            ..OriginPolicyConfig::new(bundle.canonical_origin.clone())
        };

        let guest = WasmGuestApp::load(&bundle.wasm_bytes, guest_cfg)?;
        let telemetry = guest.telemetry();
        primary.attach_app(Box::new(guest))?;

        // Deliver initial `route` prop per §5.1.
        let route_val = NvValue::str(NvStrSlice::from_str(&bundle.route_path));
        let route_entry = [NvMapEntry {
            key: NvStrSlice::from_str("route"),
            value: route_val,
        }];
        // SAFETY: `route_entry` and its `NvStrSlice` pointers stay valid for this synchronous call.
        let props = unsafe { NvPropsRef::from_slice(&route_entry) };
        let _ = primary.set_props(props);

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

    fn enter_error_recovery(
        self: &Arc<Self>,
        title: &str,
        detail: String,
        target_url: Option<String>,
        origin_id: Option<OriginId>,
        reload_source: Option<ReloadSource>,
        trap: Option<GuestTrapState>,
    ) {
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

    pub(super) fn bump_revision(&self) {
        self.state_revision.update_if(|v| {
            *v = v.saturating_add(1);
            true
        });
        self.wake_surfaces();
    }

    fn wake_surfaces(&self) {
        let (primary, dev_sheet) = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            (inner.primary.clone(), inner.dev_sheet.clone())
        };
        if let Some(rt) = primary {
            rt.wake();
        }
        if let Some(rt) = dev_sheet {
            rt.wake();
        }
    }
    fn current_timestamp_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| u64::try_from(d.as_millis()).ok())
            .unwrap_or(0)
    }
}
