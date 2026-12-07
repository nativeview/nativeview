//! `nv pair` — Unified dual-ALPN QUIC (`nv-wire-2`) + HTTP/3 WebTransport (`h3`) + TLS
//! WebSocket (`wss://`) device pairing server with 13-day ECDSA P-256 cert pinning, targeted
//! `KeyframeRequest` snapshot recovery, and binary bidirectional `EventBatch` ingestion.

mod app;
pub(crate) mod format;
pub(crate) mod lan_qr;

use std::io::Write as _;
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::{bounded, unbounded, Receiver, Sender};
use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs, ROOT_NODE_ID};
use nativeview_cli::pair_host::{PairByteTransport, PairHostRegistration};
use nativeview_store::wire::{WireDecoder, WireEncoder};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{core_realization_order, register_core_tables};
use nativeview_wire::{
    decode_frame_ack_payload, NvWireKind, NvWireServer, NvWireServerConfig, NvWireServerEvent,
};

#[cfg(test)]
use std::borrow::Cow;
#[cfg(test)]
use std::path::Path;
#[cfg(test)]
use nativeview_abi::{DispatchResult, NvMapEntry};

pub(crate) use app::{PairedApp, PairedHotApp};
pub(crate) use format::*;

pub(crate) struct PairOptions {
    pub dylib: Option<PathBuf>,
    pub package: Option<String>,
    pub host: String,
    pub udp_port: u16,
    pub ws_port: u16,
    pub token: Option<String>,
    pub width: f32,
    pub height: f32,
    pub fps: u32,
}

#[derive(Debug, Clone)]
pub(crate) enum PairControlMsg {
    Tier1Batch { generation: u64, patches: Vec<Vec<u8>> },
    DylibReload { generation: u64, path: PathBuf },
    Shutdown,
}

/// Events emitted by a live [`PairSession`] back to `nv dev` for race-free `nv dev wait`.
#[derive(Debug, Clone)]
pub(crate) enum PairDaemonEvent {
    PeerConnected { session_id: u32 },
    PeerDisconnected { session_id: u32 },
    ReloadApplied { generation: u64, wire_seq: Option<u32> },
    ReloadFailed { generation: u64, error: String },
    PeerFrameAck { session_id: u32, acked_seq: u32, status: u8 },
}

/// Startup metadata returned by [`spawn_dylib_pair_thread`].
pub(crate) struct StartedPairServer {
    pub control_tx: Sender<PairControlMsg>,
    pub banner: String,
    pub udp_addr: SocketAddr,
    pub ws_url: String,
    pub uri: String,
    pub lan_uri: Option<String>,
    pub cert_hash_hex: String,
    pub token: String,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PairStepOutcome {
    pub events_dispatched: usize,
    pub frames_broadcast: usize,
    pub shutdown_requested: bool,
}

/// Live unified dual-ALPN QUIC/WebTransport + WSS pairing session owning a [`PairedApp`] and a
/// mirror [`NodeStore`] so `KeyframeRequest` replies synthesize fresh full snapshots on demand.
pub(crate) struct PairSession<A: PairedApp> {
    // Field drop order: `app` drops before `_host_reg` so any app unbind sees live host ops.
    app: A,
    _host_reg: Option<PairHostRegistration>,
    server: NvWireServer,
    server_events: Option<tokio::sync::mpsc::Receiver<NvWireServerEvent>>,
    daemon_tx: Option<Sender<PairDaemonEvent>>,
    frame_id: FrameId,
    last_frame: Vec<u8>,
    mirror_store: NodeStore,
    mirror_decoder: WireDecoder,
    mirror_changes: nativeview_store::ChangeSet,
    mirror_has_state: bool,
    token: String,
    started_at: Instant,
    last_telemetry: Option<SyncTelemetrySnapshot>,
    last_telemetry_push: Instant,
}

impl<A: PairedApp> PairSession<A> {
    pub(crate) fn start(
        mut app: A,
        host: &str,
        quic_port: u16,
        wss_port: u16,
        token: String,
        width: f32,
        height: f32,
    ) -> Result<Self, String> {
        register_core_tables();
        let quic_bind: SocketAddr = format_bind_addr(host, quic_port)
            .to_socket_addrs()
            .map_err(|e| format!("resolve QUIC bind address: {e}"))?
            .next()
            .ok_or_else(|| "no QUIC bind address resolved".to_owned())?;
        let wss_bind: SocketAddr = format_bind_addr(host, wss_port)
            .to_socket_addrs()
            .map_err(|e| format!("resolve WSS bind address: {e}"))?
            .next()
            .ok_or_else(|| "no WSS bind address resolved".to_owned())?;

        let mut cfg = NvWireServerConfig::new(quic_bind, wss_bind, token.clone());
        cfg.cert_sans.push(host.to_owned());
        if let Some(lan_ip) = lan_qr::resolve_lan_host(host)
            && !cfg.cert_sans.contains(&lan_ip)
        {
            cfg.cert_sans.push(lan_ip);
        }
        let server = NvWireServer::bind_sync(cfg)
            .map_err(|e| format!("bind NvWireServer on quic={quic_bind} wss={wss_bind}: {e}"))?;
        let server_events = server.take_server_events();
        let host_reg = PairByteTransport::attach(&server).map(|transport| {
            let reg = PairHostRegistration::new(transport);
            if let Err(errs) = reg.register_global() {
                eprintln!("[nv pair] warning: failed to register pair host ops: {errs:?}");
            }
            reg
        });

        if width > 0.0 && height > 0.0 {
            let mut layout_ev = EventBatchBuf::with_capacity(1, 0);
            layout_ev.push_layout(
                SurfaceId::ROOT,
                ROOT_NODE_ID,
                TimestampUs::ZERO,
                0.0,
                0.0,
                width,
                height,
            );
            let _ = app.dispatch_events(layout_ev.as_validated());
        }

        let mut mirror_store = NodeStore::replica();
        mirror_store.set_realization_order(core_realization_order());

        let now = Instant::now();
        let mut session = Self {
            app,
            _host_reg: host_reg,
            server,
            server_events,
            daemon_tx: None,
            frame_id: FrameId::ZERO,
            last_frame: Vec::new(),
            mirror_store,
            mirror_decoder: WireDecoder::default(),
            mirror_changes: nativeview_store::ChangeSet::default(),
            mirror_has_state: false,
            token,
            started_at: now,
            last_telemetry: None,
            last_telemetry_push: now,
        };
        let _ = session.push_telemetry_if_needed(true);
        let _ = session.render_and_broadcast(true)?;
        Ok(session)
    }

    pub(crate) fn udp_addr(&self) -> SocketAddr {
        self.server.quic_addr()
    }
    pub(crate) fn ws_addr(&self) -> SocketAddr {
        self.server.wss_addr()
    }
    pub(crate) fn cert_sha256(&self) -> [u8; 32] {
        self.server.cert_sha256()
    }
    pub(crate) fn cert_sha256_hex(&self) -> String {
        self.server.cert_sha256_hex()
    }
    #[cfg(test)]
    pub(crate) fn token(&self) -> &str {
        &self.token
    }

    pub(crate) fn push_telemetry_if_needed(&mut self, force: bool) -> bool {
        let m = self.server.metrics();
        let snapshot = SyncTelemetrySnapshot::from_server(
            self.server.has_quic_peers(),
            &m,
            self.started_at.elapsed(),
        );
        let peer_or_transport_changed = self.last_telemetry.is_none_or(|prev| {
            prev.peers != snapshot.peers || prev.transport != snapshot.transport
        });
        let metric_changed = self.last_telemetry != Some(snapshot);

        if !force
            && !peer_or_transport_changed
            && (!metric_changed || self.last_telemetry_push.elapsed() < TELEMETRY_PUSH_INTERVAL)
        {
            return false;
        }

        self.last_telemetry = Some(snapshot);
        self.last_telemetry_push = Instant::now();
        let entries = snapshot.as_prop_entries();
        self.app.set_props(&entries)
    }

    fn apply_to_mirror(&mut self, bytes: &[u8], is_keyframe: bool) {
        if WireDecoder::validate_header(bytes).is_err() {
            return;
        }
        if is_keyframe && self.mirror_has_state {
            self.mirror_store = NodeStore::replica();
            self.mirror_store
                .set_realization_order(core_realization_order());
            self.mirror_decoder = WireDecoder::default();
            self.mirror_has_state = false;
        }
        let applied = {
            let mut tx = self.mirror_store.tx();
            if self.mirror_decoder.apply(&mut tx, bytes).is_ok() {
                tx.commit_into(&mut self.mirror_changes);
                true
            } else {
                false
            }
        };
        if applied {
            self.mirror_has_state = true;
        } else {
            self.mirror_store = NodeStore::replica();
            self.mirror_store
                .set_realization_order(core_realization_order());
            self.mirror_decoder = WireDecoder::default();
            self.mirror_has_state = false;
        }
    }

    fn send_fresh_keyframe_to_peer(&self, peer_session_id: u32) {
        if self.mirror_has_state {
            let mut full = Vec::new();
            WireEncoder::default().encode_full_with_labels(
                &self.mirror_store,
                self.mirror_decoder.declared_wire_tables(),
                &mut full,
            );
            let _ = self.server.send_scene_keyframe_to_peer(
                peer_session_id,
                self.frame_id.raw() as u32,
                &full,
            );
        }
    }

    pub(crate) fn render_and_broadcast(&mut self, force: bool) -> Result<bool, String> {
        self.render_and_broadcast_with_kind(force, false)
    }

    fn render_and_broadcast_with_kind(
        &mut self,
        force: bool,
        force_keyframe: bool,
    ) -> Result<bool, String> {
        self.frame_id = self.frame_id.next();
        let frame = self.app.render(self.frame_id);
        if frame.is_empty() || (!force && frame.as_ref() == self.last_frame.as_slice()) {
            return Ok(false);
        }
        let header_frame_is_1 =
            WireDecoder::validate_header(&frame).is_ok_and(|(num, _)| num == 1);
        let is_keyframe = force_keyframe || self.frame_id == FrameId(1) || header_frame_is_1;
        if is_keyframe {
            self.server
                .broadcast_scene_keyframe(self.frame_id.raw() as u32, &frame)
                .map_err(|e| format!("NvWireServer broadcast failed: {e}"))?;
        } else {
            self.server
                .broadcast_command_delta(self.frame_id.raw() as u32, &frame)
                .map_err(|e| format!("NvWireServer broadcast failed: {e}"))?;
        }
        // Apply to mirror BEFORE moving/storing into `self.last_frame` (avoids per-frame clone).
        let frame_owned = frame.into_owned();
        self.apply_to_mirror(&frame_owned, is_keyframe);
        self.last_frame = frame_owned;
        Ok(true)
    }

    pub(crate) fn set_daemon_event_tx(&mut self, tx: Option<Sender<PairDaemonEvent>>) {
        self.daemon_tx = tx;
    }

    pub(crate) fn poll_once(
        &mut self,
        control_rx: Option<&Receiver<PairControlMsg>>,
    ) -> PairStepOutcome {
        let mut outcome = PairStepOutcome::default();
        if let Some(rx) = control_rx {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    PairControlMsg::Tier1Batch { generation, patches } => {
                        let mut any_applied = false;
                        for bytes in &patches {
                            any_applied |= self.app.apply_hot_patch(bytes);
                        }
                        if !any_applied {
                            if let Some(ref tx) = self.daemon_tx {
                                let _ = tx.send(PairDaemonEvent::ReloadApplied {
                                    generation,
                                    wire_seq: None,
                                });
                            }
                        } else {
                            match self.render_and_broadcast(true) {
                                Ok(broadcasted) => {
                                    let wire_seq = if broadcasted {
                                        outcome.frames_broadcast += 1;
                                        Some(self.frame_id.raw() as u32)
                                    } else {
                                        None
                                    };
                                    if let Some(ref tx) = self.daemon_tx {
                                        let _ = tx.send(PairDaemonEvent::ReloadApplied {
                                            generation,
                                            wire_seq,
                                        });
                                    }
                                }
                                Err(err) => {
                                    eprintln!("[pair] tier-1 broadcast error: {err}");
                                    if let Some(ref tx) = self.daemon_tx {
                                        let _ = tx.send(PairDaemonEvent::ReloadFailed {
                                            generation,
                                            error: err,
                                        });
                                    }
                                }
                            }
                        }
                    }
                    PairControlMsg::DylibReload { generation, path } => match self.app.reload(&path) {
                        Ok(_) => match self.render_and_broadcast_with_kind(true, true) {
                            Ok(broadcasted) => {
                                let wire_seq = if broadcasted {
                                    outcome.frames_broadcast += 1;
                                    Some(self.frame_id.raw() as u32)
                                } else {
                                    None
                                };
                                if let Some(ref tx) = self.daemon_tx {
                                    let _ = tx.send(PairDaemonEvent::ReloadApplied {
                                        generation,
                                        wire_seq,
                                    });
                                }
                            }
                            Err(err) => {
                                eprintln!("[pair] reload broadcast error: {err}");
                                if let Some(ref tx) = self.daemon_tx {
                                    let _ = tx.send(PairDaemonEvent::ReloadFailed {
                                        generation,
                                        error: err,
                                    });
                                }
                            }
                        },
                        Err(err) => {
                            eprintln!("[pair] reload error: {err}");
                            if let Some(ref tx) = self.daemon_tx {
                                let _ = tx.send(PairDaemonEvent::ReloadFailed {
                                    generation,
                                    error: err,
                                });
                            }
                        }
                    },
                    PairControlMsg::Shutdown => {
                        outcome.shutdown_requested = true;
                        return outcome;
                    }
                }
            }
        }
        let mut pending_events = Vec::new();
        if let Some(ref mut ev_rx) = self.server_events {
            while let Ok(ev) = ev_rx.try_recv() {
                pending_events.push(ev);
            }
        }
        for ev in pending_events {
            match ev {
                NvWireServerEvent::PeerConnected { session_id, .. } => {
                    if let Some(ref tx) = self.daemon_tx {
                        let _ = tx.send(PairDaemonEvent::PeerConnected { session_id });
                    }
                }
                NvWireServerEvent::PeerDisconnected { session_id } => {
                    if let Some(ref tx) = self.daemon_tx {
                        let _ = tx.send(PairDaemonEvent::PeerDisconnected { session_id });
                    }
                }
                NvWireServerEvent::Frame { session_id, frame, .. } => match frame.kind {
                    NvWireKind::EventBatch => {
                        let handled = EventBatchBuf::decode_wire(&frame.payload)
                            .is_ok_and(|decoded| {
                                self.app.dispatch_events(decoded.as_validated()).is_dirty()
                            });
                        outcome.events_dispatched += 1;
                        if self.render_and_broadcast(handled).unwrap_or(false) {
                            outcome.frames_broadcast += 1;
                        }
                    }
                    NvWireKind::KeyframeRequest => {
                        self.send_fresh_keyframe_to_peer(session_id);
                    }
                    NvWireKind::FrameAck => {
                        if let Ok((acked_seq, status)) = decode_frame_ack_payload(&frame.payload)
                            && let Some(ref tx) = self.daemon_tx
                        {
                            let _ = tx.send(PairDaemonEvent::PeerFrameAck {
                                session_id,
                                acked_seq,
                                status,
                            });
                        }
                    }
                    _ => {}
                },
            }
        }
        if self.app.drain_direct_events() && self.render_and_broadcast(true).unwrap_or(false) {
            outcome.frames_broadcast += 1;
        }
        if self.push_telemetry_if_needed(false)
            && self.render_and_broadcast(true).unwrap_or(false)
        {
            outcome.frames_broadcast += 1;
        }
        outcome
    }

    pub(crate) fn run_until(
        &mut self,
        fps: u32,
        shutdown: &AtomicBool,
        control_rx: Option<&Receiver<PairControlMsg>>,
    ) {
        let idle_sleep = Duration::from_millis((1000 / fps.clamp(1, 240) as u64).clamp(1, 4));
        while !shutdown.load(Ordering::Relaxed) {
            let step = self.poll_once(control_rx);
            if step.shutdown_requested {
                break;
            }
            if step.events_dispatched == 0 && step.frames_broadcast == 0 {
                std::thread::sleep(idle_sleep);
            }
        }
        let _ = &self.token;
        self.server.shutdown();
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_dylib_pair_thread(
    dylib_path: PathBuf,
    host: String,
    udp_port: u16,
    ws_port: u16,
    token: String,
    width: f32,
    height: f32,
    fps: u32,
    daemon_tx: Option<Sender<PairDaemonEvent>>,
) -> Result<StartedPairServer, String> {
    let (ctrl_tx, ctrl_rx) = unbounded();
    let (ready_tx, ready_rx) = bounded::<Result<StartedPairServer, String>>(1);

    let ctrl_tx_ret = ctrl_tx.clone();
    std::thread::Builder::new()
        .name("nv-cli-pair-session".into())
        .spawn(move || {
            let app = match PairedHotApp::load(&dylib_path, SurfaceId::ROOT) {
                Ok(a) => a,
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            let mut session = match PairSession::start(
                app,
                &host,
                udp_port,
                ws_port,
                token.clone(),
                width,
                height,
            ) {
                Ok(s) => s,
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            session.set_daemon_event_tx(daemon_tx);
            let udp_addr = session.udp_addr();
            let ws_addr = session.ws_addr();
            let cert_sha256 = session.cert_sha256();
            let cert_hash_hex = session.cert_sha256_hex();
            let lan_host = lan_qr::resolve_lan_host(&host);
            let banner = format_pair_banner_with_lan(
                &dylib_path,
                &host,
                lan_host.as_deref(),
                udp_addr,
                ws_addr,
                &token,
                &cert_sha256,
                &cert_hash_hex,
                width,
                height,
            );
            let ws_url = format_ws_url(&host, ws_addr.port());
            let uri = format_pairing_uri(
                &host,
                udp_addr.port(),
                ws_addr.port(),
                &token,
                Some(&cert_sha256),
                width,
                height,
            );
            let lan_uri = lan_host.as_deref().map(|lan| {
                format_pairing_uri(
                    lan,
                    udp_addr.port(),
                    ws_addr.port(),
                    &token,
                    Some(&cert_sha256),
                    width,
                    height,
                )
            });
            let _ = ready_tx.send(Ok(StartedPairServer {
                control_tx: ctrl_tx_ret,
                banner,
                udp_addr,
                ws_url,
                uri,
                lan_uri,
                cert_hash_hex,
                token,
            }));
            session.run_until(fps, &AtomicBool::new(false), Some(&ctrl_rx));
        })
        .map_err(|e| format!("spawn pairing thread: {e}"))?;

    ready_rx
        .recv()
        .map_err(|_| "pairing thread exited before startup".to_owned())?
}

pub(crate) fn cmd_pair(opts: PairOptions) {
    let dylib_path = resolve_dylib_path(opts.dylib, opts.package.as_deref()).unwrap_or_else(|e| {
        eprintln!("pair failed: {e}");
        std::process::exit(1);
    });
    let token = resolve_or_generate_token(opts.token);
    let app = PairedHotApp::load(&dylib_path, SurfaceId::ROOT).unwrap_or_else(|e| {
        eprintln!("failed to load {}: {e}", dylib_path.display());
        std::process::exit(1);
    });
    let mut session = PairSession::start(
        app,
        &opts.host,
        opts.udp_port,
        opts.ws_port,
        token.clone(),
        opts.width,
        opts.height,
    )
    .unwrap_or_else(|e| {
        eprintln!("failed to start pairing server: {e}");
        std::process::exit(1);
    });

    let cert_hash = session.cert_sha256();
    let cert_hash_hex = session.cert_sha256_hex();
    let lan_host = lan_qr::resolve_lan_host(&opts.host);
    print!(
        "{}",
        format_pair_banner_with_lan(
            &dylib_path,
            &opts.host,
            lan_host.as_deref(),
            session.udp_addr(),
            session.ws_addr(),
            &token,
            &cert_hash,
            &cert_hash_hex,
            opts.width,
            opts.height,
        )
    );
    println!(
        "{}",
        format_pair_ready_line(
            &opts.host,
            session.udp_addr(),
            session.ws_addr(),
            &token,
            &cert_hash_hex
        )
    );
    println!("Streaming live NvWireFrame v2 frames & listening for remote EventBatch (Ctrl-C to stop)...");
    let _ = std::io::stdout().flush();
    session.run_until(opts.fps, &AtomicBool::new(false), None);
}

#[cfg(test)]
mod tests;
