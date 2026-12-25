//! `nv pair` — Unified dual-ALPN QUIC (`nv-wire-2`) + HTTP/3 WebTransport (`h3`) + TLS
//! WebSocket (`wss://`) device pairing server with 13-day ECDSA P-256 cert pinning, targeted
//! `KeyframeRequest` snapshot recovery, and binary bidirectional `EventBatch` ingestion.

mod app;
mod daemon;
pub(crate) mod format;
pub(crate) mod lan_qr;

use std::net::{SocketAddr, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) type PairErrorLog = Arc<dyn Fn(&str) + Send + Sync>;

use crossbeam_channel::{Receiver, Sender};
use nativeview_abi::{
    DispatchResult, EventBatchBuf, FrameId, NvHostEventBatchBuilder, SurfaceId, TimestampUs,
    WindowStateLatch,
};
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
use nativeview_abi::NvMapEntry;

pub(crate) use app::{PairedApp, PairedHotApp};
pub(crate) use daemon::{cmd_pair, spawn_dylib_pair_thread};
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
    /// Edits of the source, encoded. A `preview` is not saved.
    Tier1 { generation: u64, message: Vec<u8>, is_preview: bool },
    DylibReload { generation: u64, base_generation: u64, path: PathBuf, place_remap: Vec<u8> },
    Shutdown,
}

/// Events emitted by a live [`PairSession`] back to `nv dev` for race-free `nv dev wait`.
#[derive(Debug, Clone)]
pub(crate) enum PairDaemonEvent {
    PeerConnected { session_id: u32 },
    PeerDisconnected { session_id: u32 },
    ReloadApplied { generation: u64, wire_seq: Option<u32> },
    ReloadFailed { generation: u64, error: String },
    /// The app cannot show what is saved.
    NeedsBuild { refused: u64, why: String },
    PeerFrameAck { session_id: u32, acked_seq: u32, status: u8 },
}

/// Startup metadata returned by [`spawn_dylib_pair_thread`].
pub(crate) struct StartedPairServer {
    pub control_tx: Sender<PairControlMsg>,
    pub banner: String,
    pub udp_addr: SocketAddr,
    pub ws_addr: SocketAddr,
    pub ws_url: String,
    pub uri: String,
    pub lan_host: Option<String>,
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
    log_err: Option<PairErrorLog>,
    frame_id: FrameId,
    next_control_seq: u32,
    last_frame: Vec<u8>,
    mirror_store: NodeStore,
    mirror_decoder: WireDecoder,
    mirror_changes: nativeview_store::ChangeSet,
    mirror_has_state: bool,
    token: String,
    started_at: Instant,
    last_telemetry: Option<SyncTelemetrySnapshot>,
    last_telemetry_push: Instant,
    /// The window state (host environment, insets) the paired hosts reported over
    /// `NvWireKind::HostEvents`: latest wins across peers, replayed to a reloaded app.
    window_state: WindowStateLatch,
    window_batch: NvHostEventBatchBuilder,
}

impl<A: PairedApp> PairSession<A> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start(
        app: A,
        host: &str,
        quic_port: u16,
        wss_port: u16,
        token: String,
        width: f32,
        height: f32,
    ) -> Result<Self, String> {
        Self::start_with_logger(app, host, quic_port, wss_port, token, width, height, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_with_logger(
        mut app: A,
        host: &str,
        quic_port: u16,
        wss_port: u16,
        token: String,
        width: f32,
        height: f32,
        log_err: Option<PairErrorLog>,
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
                emit_pair_error(
                    log_err.as_ref(),
                    &format!("[nv pair] warning: failed to register pair host ops: {errs:?}"),
                );
            }
            reg
        });

        if width > 0.0 && height > 0.0 {
            let mut layout_ev = EventBatchBuf::with_capacity(1, 0);
            layout_ev.push_viewport(SurfaceId::ROOT, TimestampUs::ZERO, width, height);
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
            log_err,
            frame_id: FrameId::ZERO,
            next_control_seq: 1,
            last_frame: Vec::new(),
            mirror_store,
            mirror_decoder: WireDecoder::default(),
            mirror_changes: nativeview_store::ChangeSet::default(),
            mirror_has_state: false,
            token,
            started_at: now,
            last_telemetry: None,
            last_telemetry_push: now,
            window_state: WindowStateLatch::new(),
            window_batch: NvHostEventBatchBuilder::new(),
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

    /// Re-sends the paired host's environment to a freshly reloaded app (it starts without it),
    /// then renders and broadcasts a keyframe.
    fn render_reloaded_app(&mut self) -> Result<bool, String> {
        let _ = self.window_state.rearm();
        let _ = self.deliver_window_state();
        self.render_and_broadcast_with_kind(true, true)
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

    /// Hands the app the paired host's window state it has not seen yet. `true` when the app
    /// must re-render.
    fn deliver_window_state(&mut self) -> bool {
        self.window_batch.clear();
        if self.window_state.drain_into(&mut self.window_batch) == 0 {
            return false;
        }
        self.app.dispatch_host_events(self.window_batch.as_bytes())
    }

    fn alloc_control_seq(&mut self) -> u32 {
        let seq = self.next_control_seq;
        self.next_control_seq = self.next_control_seq.wrapping_add(1).max(1);
        seq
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
                    PairControlMsg::Tier1 { generation, message, is_preview } => {
                        if !self.app.apply_hot_patch(&message) {
                            if let Some(tx) = self.daemon_tx.as_ref().filter(|_| !is_preview) {
                                let why = "the paired app cannot show an edit of its source without a build".to_owned();
                                let _ = tx.send(PairDaemonEvent::NeedsBuild { refused: generation, why });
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
                                    emit_pair_error(
                                        self.log_err.as_ref(),
                                        &format!("[pair] tier-1 broadcast error: {err}"),
                                    );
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
                    PairControlMsg::DylibReload { generation, base_generation, path, place_remap } => match self.app.reload(&path, generation, base_generation, &place_remap) {
                        Ok(_) => match self.render_reloaded_app() {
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
                                emit_pair_error(
                                    self.log_err.as_ref(),
                                    &format!("[pair] reload broadcast error: {err}"),
                                );
                                if let Some(ref tx) = self.daemon_tx {
                                    let _ = tx.send(PairDaemonEvent::ReloadFailed {
                                        generation,
                                        error: err,
                                    });
                                }
                            }
                        },
                        Err(err) => {
                            emit_pair_error(
                                self.log_err.as_ref(),
                                &format!("[pair] reload error: {err}"),
                            );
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
                        let dispatch_res = EventBatchBuf::decode_wire(&frame.payload)
                            .ok()
                            .map(|decoded| self.app.dispatch_events(decoded.as_validated()));
                        outcome.events_dispatched += 1;
                        let dirty = dispatch_res.is_some_and(DispatchResult::is_dirty);
                        if self.render_and_broadcast(dirty).unwrap_or(false) {
                            outcome.frames_broadcast += 1;
                        }
                        if let Some(result) = dispatch_res
                            && result.is_close_request()
                        {
                            let ctrl_seq = self.alloc_control_seq();
                            let _ = self.server.send_dispatch_outcome_to_peer(
                                session_id,
                                ctrl_seq,
                                frame.sequence,
                                result,
                            );
                        }
                    }
                    NvWireKind::HostEvents => {
                        outcome.events_dispatched += 1;
                        let dirty = self.window_state.ingest_batch(&frame.payload)
                            && self.deliver_window_state();
                        if self.render_and_broadcast(dirty).unwrap_or(false) {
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

fn emit_pair_error(log_err: Option<&PairErrorLog>, msg: &str) {
    if let Some(cb) = log_err {
        cb(msg);
    } else {
        eprintln!("{msg}");
    }
}

#[cfg(test)]
mod close_request_tests;
#[cfg(test)]
mod events_tests;
#[cfg(test)]
mod tests;
