//! Companion shell state machine ([`CompanionController`]) driving atomic `SurfaceRuntime`
//! switching (`Launcher` <-> `WasmGuest` <-> `PairSession` <-> `ErrorRecovery`), binary
//! persistence via `nativeview-storage`, per-origin permission/storage inspection, and
//! lock-free Dev Sheet telemetry snapshots.

mod inspector;
mod session;
mod types;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_guest_wasm::{
    LoadedGuestBundle, ManifestLoader, ManifestLoaderConfig, OriginId, PermissionStore, TrustTier,
    WasmGuestTelemetry,
};
use nativeview_reactive::SharedSignal;
use nv_runtime::{RuntimeError, SurfaceRuntimeRef};

use crate::storage::CompanionStore;
use crate::ui::{create_dev_sheet_app, create_launcher_app};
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
    pub(super) loader: ManifestLoader,
    pub(super) store: CompanionStore,
    pub(super) permissions: Arc<PermissionStore>,
    pub(super) inner: Mutex<ControllerInner>,
    pub(super) guest_active: AtomicBool,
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
        let same_as_dev_sheet = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner
                .dev_sheet
                .as_ref()
                .is_some_and(|d| d.is_alive() && d.surface_id() == runtime.surface_id())
        };
        if same_as_dev_sheet {
            return Err(CompanionError::Runtime(RuntimeError::InvalidArg(
                "primary surface must be distinct from dev sheet surface",
            )));
        }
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
            let same_as_primary = {
                let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                inner
                    .primary
                    .as_ref()
                    .is_some_and(|p| p.is_alive() && p.surface_id() == rt.surface_id())
            };
            if same_as_primary {
                return Err(CompanionError::Runtime(RuntimeError::InvalidArg(
                    "dev sheet surface must be distinct from primary surface",
                )));
            }
            let sheet = create_dev_sheet_app(rt.surface_id(), Arc::clone(self));
            rt.attach_app(Box::new(sheet))?;
        }
        let old_sheet = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let replaced_same = match (&inner.dev_sheet, &runtime) {
                (Some(old), Some(new_rt)) => old.surface_id() == new_rt.surface_id(),
                _ => false,
            };
            let prev = std::mem::replace(&mut inner.dev_sheet, runtime);
            if replaced_same {
                None
            } else {
                prev
            }
        };
        if let Some(old) = old_sheet {
            let _ = old.detach_app();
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
                let _ = self.primary_ref()?;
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
            let CompanionMode::WasmGuest(ref g) = inner.mode else {
                return false;
            };
            let Some(ref tel) = inner.active_telemetry else {
                return false;
            };
            let Some(trap) = tel.trap_state() else {
                return false;
            };
            (trap, g.clone(), inner.reload_source.clone())
        };

        let title = match trap.kind {
            nativeview_guest_wasm::GuestTrapKind::FuelExhausted => "App Unresponsive",
            nativeview_guest_wasm::GuestTrapKind::MemoryLimit => "Memory Limit Exceeded",
            nativeview_guest_wasm::GuestTrapKind::SanitizeViolation => "Blocked Unsafe Resource",
            _ => "Guest Execution Trap",
        };
        let detail = trap.to_string();
        self.enter_error_recovery(
            title,
            detail,
            Some(info.url),
            Some(info.origin_id),
            reload_source,
            Some(trap),
        );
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

    /// Drains and executes pending [`CompanionCommand`]s queued prior to this call on the owner
    /// thread (bounded to the pre-existing queue length per poll). Returns the number of commands
    /// processed.
    pub fn poll_commands(self: &Arc<Self>) -> Result<usize, CompanionError> {
        let budget = self
            .commands
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len();
        if budget == 0 {
            return Ok(0);
        }
        let mut count = 0usize;
        let mut first_err: Option<CompanionError> = None;
        for _ in 0..budget {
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

    pub(super) fn primary_ref(&self) -> Result<SurfaceRuntimeRef, CompanionError> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner
            .primary
            .clone()
            .filter(SurfaceRuntimeRef::is_alive)
            .ok_or(CompanionError::PrimaryNotAttached)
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
}
