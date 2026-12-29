//! Build and pairing-server runner helpers factored out of `dev/mod.rs` to keep the CLI
//! entrypoint concise and under the 650-line production cap.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use crossbeam_channel::{Sender, unbounded};
use nativeview_cli::manifest::NvManifest;

use crate::cargo_env::{AppContext, NvSdkRoot};
use crate::dev::companion::{self, CompanionTarget, mdns::MdnsAdvertisementGuard};
use crate::dev::control::DevCoordinator;
use crate::dev::diag as cargo_diag;
use crate::dev::session::{DevSessionFiles, DevSessionInfo};
use crate::dev::shutdown::DevShutdownCoordinator;
use crate::dev::tty::DevLogSink;
use crate::dev::watch::make_dylib_reload_msg;
use crate::dev::watch_loop::{BuildOutcome, BuildRemap};
use crate::dev::web::{self, DevWebTopology};
use crate::dev::ws::{DevWsHub, WebDylibReload};
use crate::pair::{self, PairControlMsg, PairDaemonEvent};
use crate::web_shell::WebShellToolchain;

pub(crate) type HeadlessTuiSnapshotFn = Arc<dyn Fn(&std::path::Path) + Send + Sync>;

/// Shared state captured by the `nv dev` Tier-2 `build_once` callback.
pub(crate) struct DevBuildRunner {
    pub app: AppContext,
    pub sdk_root: Option<NvSdkRoot>,
    pub manifest: NvManifest,
    pub web_topology: DevWebTopology,
    pub desktop_enabled: bool,
    pub pair_enabled: bool,
    pub dylib_path: Arc<Mutex<PathBuf>>,
    pub web_toolchain_slot: Arc<Mutex<Option<WebShellToolchain>>>,
    pub ws_hub: Arc<DevWsHub>,
    pub pair_tx_slot: Arc<Mutex<Option<Sender<PairControlMsg>>>>,
    pub web_lock: Arc<RwLock<()>>,
    pub coord: Arc<DevCoordinator>,
    pub dev_log: Arc<DevLogSink>,
    pub headless_tui_snapshot: Option<HeadlessTuiSnapshotFn>,
}

impl DevBuildRunner {
    /// Executes one full Tier-2 native `cdylib` (+ optional web WASM) rebuild cycle and
    /// broadcasts `DylibReload` to connected WS hosts and paired devices.
    pub(crate) fn build_once(
        &self,
        generation: u64,
        files: &[PathBuf],
        tier: &str,
        reason: Option<&str>,
        remap: &BuildRemap,
    ) -> BuildOutcome {
        let seq = self.coord.begin_cycle(generation, tier, files, reason);
        let t0 = Instant::now();
        let build_res = cargo_diag::build_package_cdylib_detailed(&self.app, &self.dev_log);
        let built_dylib = match build_res {
            Ok(path) => {
                *self.dylib_path.lock().unwrap_or_else(|e| e.into_inner()) = path.clone();
                path
            }
            Err((err_msg, diags)) => {
                let elapsed_ms = t0.elapsed().as_millis() as u64;
                self.dev_log.error(&format!(
                    "[gen {generation}] build failed after {elapsed_ms}ms: {err_msg}"
                ));
                self.coord.record_error(
                    seq,
                    generation,
                    tier,
                    files,
                    elapsed_ms,
                    err_msg.clone(),
                    diags,
                );
                return BuildOutcome::failed(err_msg);
            }
        };

        // Decouple optional web WASM rebuild from native `DylibReload` so a web build
        // failure never blocks Skia/TUI/iOS Simulator hot reload.
        let mut web_hash: Option<String> = None;
        let mut web_err: Option<String> = None;
        if self.web_topology.is_enabled() {
            match web::rebuild_dev_web(
                &self.web_topology,
                &self.app,
                self.sdk_root.as_ref(),
                &self.manifest,
                &self.web_toolchain_slot,
                &self.web_lock,
                &self.dev_log,
            ) {
                Ok(hash) => web_hash = hash,
                Err(err) => {
                    self.dev_log
                        .error(&format!("[dev] web WASM dev build failed: {err}"));
                    web_err = Some(err);
                }
            }
        }

        let elapsed_ms = t0.elapsed().as_millis() as u64;
        let web_failed = web_err.is_some();
        if let Some(ref err) = web_err
            && self.web_topology.is_enabled()
            && !self.desktop_enabled
            && !self.pair_enabled
        {
            self.coord.record_error(
                seq,
                generation,
                tier,
                files,
                elapsed_ms,
                err.clone(),
                Vec::new(),
            );
            return BuildOutcome::failed(err.clone());
        }
        let native_msg = make_dylib_reload_msg(
            generation,
            remap.native_base_gen,
            &built_dylib,
            elapsed_ms,
            &remap.native_remap,
        );
        let web_reload = (!web_failed).then(|| WebDylibReload {
            generation,
            dylib_path: built_dylib.to_string_lossy().into_owned(),
            build_ms: elapsed_ms,
            remaps_by_hash: remap.web_remaps.clone(),
        });
        if let Some(ref refresh_snapshot) = self.headless_tui_snapshot {
            refresh_snapshot(&built_dylib);
        }
        let pair_tx = self
            .pair_tx_slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        // Publish cycle state to coordinator BEFORE broadcasting/sending to pair so fast
        // host acks, browser reload disconnects, or `ReloadApplied` events are never dropped.
        self.coord.record_built(
            seq,
            generation,
            tier,
            files,
            elapsed_ms,
            Some(&built_dylib),
            web_hash.clone(),
            0,
            pair_tx.is_some(),
        );
        self.dev_log.info(&format!(
            "[gen {generation}] rebuilt {}{} in {elapsed_ms}ms -> {}",
            self.app.package_name,
            if web_hash.is_some() {
                " + web-wasm"
            } else {
                ""
            },
            built_dylib.display()
        ));
        let _ = self.ws_hub.broadcast_dylib_reload(&native_msg, web_reload);
        if let Some(tx) = pair_tx
            && tx
                .send(PairControlMsg::DylibReload {
                    generation,
                    base_generation: remap.native_base_gen,
                    path: built_dylib.clone(),
                    place_remap: remap.native_remap.clone(),
                })
                .is_err()
        {
            self.coord
                .mark_pair_send_failed(generation, "pairing session thread exited".to_owned());
        }
        BuildOutcome::with_web_error(true, if web_failed { None } else { web_hash }, web_err)
    }
}

/// Shared state captured by the lazy `start_pair_server` callback.
pub(crate) struct DevPairStarter {
    pub pair_enabled: bool,
    pub pair_host: String,
    pub pair_udp_req: u16,
    pub pair_ws_req: u16,
    pub pair_token: Option<String>,
    pub pkg_for_mdns: String,
    pub no_mdns: bool,
    pub parsed_companion: Option<CompanionTarget>,
    pub companion_device: Option<String>,
    pub dylib_path: Arc<Mutex<PathBuf>>,
    pub pair_tx_slot: Arc<Mutex<Option<Sender<PairControlMsg>>>>,
    pub mdns_slot: Arc<Mutex<Option<MdnsAdvertisementGuard>>>,
    pub companion_auto_launched: Arc<AtomicBool>,
    pub coord: Arc<DevCoordinator>,
    pub session_info: Arc<Mutex<DevSessionInfo>>,
    pub session_files: Arc<DevSessionFiles>,
    pub dev_log: Arc<DevLogSink>,
    pub shutdown: Arc<DevShutdownCoordinator>,
}

impl DevPairStarter {
    /// Starts the live dylib pairing server + mDNS advertisement once after the first build.
    pub(crate) fn start(&self) {
        if !self.pair_enabled
            || self
                .pair_tx_slot
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some()
        {
            return;
        }
        let token = pair::resolve_or_generate_token(self.pair_token.clone());
        let live_dylib = self
            .dylib_path
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let (pair_ev_tx, pair_ev_rx) = unbounded::<PairDaemonEvent>();
        let coord_pair = Arc::clone(&self.coord);
        let _ = std::thread::Builder::new()
            .name("nv-dev-pair-events".to_owned())
            .spawn(move || {
                while let Ok(ev) = pair_ev_rx.recv() {
                    coord_pair.on_pair_event(ev);
                }
            });
        match pair::spawn_dylib_pair_thread(
            live_dylib,
            self.pair_host.clone(),
            self.pair_udp_req,
            self.pair_ws_req,
            token,
            393.0,
            852.0,
            60,
            Some(pair_ev_tx),
            Some(self.dev_log.error_sink()),
        ) {
            Ok(started) => {
                self.dev_log.info(&started.banner);
                *self.pair_tx_slot.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some(started.control_tx);
                let launch_uri = started.uri.clone();
                let mdns_guard = companion::maybe_start_dev_mdns(
                    &self.pkg_for_mdns,
                    started.lan_host.as_deref(),
                    started.udp_addr.port(),
                    started.ws_addr.port(),
                    self.no_mdns,
                    &self.dev_log,
                    Some(&self.shutdown),
                );
                *self.mdns_slot.lock().unwrap_or_else(|e| e.into_inner()) = mdns_guard;
                let mut info = self.session_info.lock().unwrap_or_else(|e| e.into_inner());
                info.pair_ws_url = Some(started.ws_url);
                info.pair_udp_addr = Some(started.udp_addr.to_string());
                info.pair_token = Some(started.token);
                info.pair_uri = Some(started.uri);
                info.pair_lan_uri = started.lan_uri;
                info.pair_cert_hash = Some(started.cert_hash_hex);
                let _ = self.session_files.write_session_info(&info);
                drop(info);
                companion::auto_launch_companion_once(
                    self.parsed_companion,
                    &self.companion_auto_launched,
                    &launch_uri,
                    self.companion_device.as_deref(),
                    &self.dev_log,
                );
            }
            Err(err) => self.dev_log.error(&format!(
                "[pair] failed to start live pairing server: {err}"
            )),
        }
    }
}
