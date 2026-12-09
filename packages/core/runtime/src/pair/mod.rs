//! Embedded `nativeview-wire` thin-client pairing session behind default `feature = "wire"`.
//!
//! Runs on ONE dedicated `current_thread` Tokio runtime thread inside [`nativeview_wire::ReconnectingWireClient`]
//! and forwards inbound frames/state transitions directly into the surface's [`WakeBridge`].

#[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
pub(crate) mod replica;
#[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
pub(crate) mod rpc;

/// Inbound pairing event delivered in order from the embedded `nativeview-wire` client.
#[cfg_attr(
    not(all(feature = "wire", not(target_arch = "wasm32"))),
    expect(dead_code, reason = "matched unconditionally in state.rs; constructed only with native wire feature")
)]
pub(crate) enum PairInboundEvent {
    SessionStarted { session_id: u64, reconnected: bool },
    Keyframe { session_id: u64, sequence: u32, payload: Vec<u8> },
    Delta { session_id: u64, sequence: u32, payload: Vec<u8> },
    Overflowed { session_id: u64 },
}

#[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
pub(crate) const WIRE_PAIRING_SUPPORTED: bool = true;

#[cfg(not(all(feature = "wire", not(target_arch = "wasm32"))))]
pub(crate) const WIRE_PAIRING_SUPPORTED: bool = false;

#[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
mod enabled {
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
    use std::sync::Arc;

    use nativeview_abi::{EventBatchBuf, NvRuntimeMetrics, SurfaceId, SurfaceToken, ValidatedEvents};
    use nativeview_wire::{
        resolve_pair_uri, NvWireClientConfig, NvWireKind, NvWireTransportError, NvWireUri,
        ReconnectConfig, ReconnectingWireClient, WireInboundItem, WireResyncState,
        FRAME_ACK_STATUS_APPLIED, FRAME_ACK_STATUS_DECODE_ERROR,
    };

    use super::PairInboundEvent;
    use crate::builder::RuntimeError;
    use super::rpc::PairHostRpcBridge;
    use crate::wake::WakeBridge;

    pub(crate) struct ValidatedPairUri {
        uri: NvWireUri,
    }

    pub(crate) struct PairSession {
        host_rpc: Option<PairHostRpcBridge>,
        client: ReconnectingWireClient,
        surface_id: SurfaceId,
        wake_alive: Arc<AtomicBool>,
        last_rx: u64,
        last_tx: u64,
        resync: WireResyncState,
        pending_ack_session: AtomicU64,
        pending_ack_seq: AtomicU32,
    }

    impl PairSession {
        /// Synchronously validates the URI syntax, host/port presence, TLS certificate pinning,
        /// and Bearer token BEFORE touching live surface state or spawning any worker thread.
        pub(crate) fn validate_and_parse(
            uri: &str,
            token: &str,
        ) -> Result<ValidatedPairUri, RuntimeError> {
            let parsed = resolve_pair_uri(uri, token, None, None, None, true).map_err(|err| {
                match err {
                    NvWireTransportError::Auth(_) => {
                        RuntimeError::InvalidArg("missing pairing token")
                    }
                    NvWireTransportError::Tls(_) => RuntimeError::InvalidArg(
                        "TLS-pinned pairing transport requires cert_sha256",
                    ),
                    _ => RuntimeError::InvalidArg("invalid pairing URI"),
                }
            })?;
            Ok(ValidatedPairUri { uri: parsed })
        }

        pub(crate) fn spawn_parsed(
            validated: ValidatedPairUri,
            surface_id: SurfaceId,
            wake: Arc<WakeBridge>,
            connected_flag: Arc<AtomicBool>,
        ) -> Result<Self, RuntimeError> {
            let mut wire_cfg = NvWireClientConfig::new(validated.uri.token.clone(), "nativeview-runtime");
            wire_cfg.cert_sha256 = validated.uri.cert_sha256;

            let wake_alive = Arc::new(AtomicBool::new(true));
            let wake_gate = Arc::clone(&wake_alive);
            let client = ReconnectingWireClient::spawn_with_connected_flag(
                validated.uri,
                wire_cfg,
                ReconnectConfig::default(),
                Some(Arc::new(move || {
                    if wake_gate.load(Ordering::Acquire) {
                        wake.trigger();
                    }
                })),
                connected_flag,
            )
            .map_err(|e| RuntimeError::Io(e.to_string()))?;

            let token = SurfaceToken::new(surface_id, crate::direct::next_global_reload_gen());
            let host_rpc = PairHostRpcBridge::attach(&client, token);
            Ok(Self {
                host_rpc,
                client,
                surface_id,
                wake_alive,
                last_rx: 0,
                last_tx: 0,
                resync: WireResyncState::new(),
                pending_ack_session: AtomicU64::new(0),
                pending_ack_seq: AtomicU32::new(0),
            })
        }

        /// Immediately suppresses future wakes from this pairing worker before shutdown joins it.
        #[inline]
        pub(crate) fn disable_wake(&self) {
            self.wake_alive.store(false, Ordering::Release);
        }

        /// Inbound items queued for the next `tick()` (frames and resync sentinels).
        #[inline]
        pub(crate) fn pending_inbound(&self) -> usize {
            self.client.pending_items()
        }

        #[inline]
        pub(crate) fn on_session_started(
            &mut self,
            session_id: u64,
            reconnected: bool,
            has_prior_state: bool,
        ) {
            if reconnected {
                self.pending_ack_session.store(0, Ordering::Release);
            }
            self.resync
                .on_session_started(session_id, reconnected, has_prior_state);
        }

        #[inline]
        pub(crate) fn on_overflowed(&mut self, session_id: u64) {
            self.pending_ack_session.store(0, Ordering::Release);
            let client = &self.client;
            self.resync
                .on_overflowed(session_id, || client.request_keyframe().is_ok());
        }

        #[inline]
        pub(crate) fn on_decode_error(&mut self, session_id: u64, sequence: u32) {
            self.pending_ack_session.store(0, Ordering::Release);
            self.client
                .send_frame_ack(session_id, sequence, FRAME_ACK_STATUS_DECODE_ERROR);
            let client = &self.client;
            self.resync
                .on_decode_error(session_id, || client.request_keyframe().is_ok());
        }

        #[inline]
        pub(crate) fn should_apply(&self, is_keyframe: bool, is_frame1: bool) -> bool {
            self.resync.should_apply(is_keyframe, is_frame1)
        }

        #[inline]
        pub(crate) fn mark_keyframe_applied(&mut self) {
            self.resync.mark_keyframe_applied();
        }

        /// Arms a pending `FrameAck` to be sent once the host finishes reading/reconciling the
        /// published scene (or immediately on headless / unchanged ticks).
        #[inline]
        pub(crate) fn arm_frame_ack(&self, session_id: u64, sequence: u32) {
            if session_id == 0 {
                return;
            }
            self.pending_ack_seq.store(sequence, Ordering::Release);
            self.pending_ack_session.store(session_id, Ordering::Release);
        }

        /// Flushes any armed `FrameAck` upstream via the lock-free coalescing wire slot.
        #[inline]
        pub(crate) fn flush_pending_ack(&self) {
            if self.pending_ack_session.load(Ordering::Acquire) == 0 {
                return;
            }
            let sid = self.pending_ack_session.swap(0, Ordering::AcqRel);
            if sid != 0 {
                let seq = self.pending_ack_seq.load(Ordering::Acquire);
                self.client
                    .send_frame_ack(sid, seq, FRAME_ACK_STATUS_APPLIED);
            }
        }

        /// Sends a single `Layout` event notifying the paired server of the surface viewport.
        pub(crate) fn send_viewport_layout(&self, viewport: nativeview_engine::Viewport) -> bool {
            let mut batch = EventBatchBuf::with_capacity(1, 0);
            batch.push_layout(nativeview_abi::LayoutEventInput { surface: self.surface_id, node: nativeview_abi::ROOT_NODE_ID, timestamp: nativeview_abi::TimestampUs::ZERO, x: 0.0, y: 0.0, width: viewport.width, height: viewport.height });
            self.send_events(batch.as_validated())
        }

        pub(crate) fn try_recv_event(&self) -> Option<PairInboundEvent> {
            while let Some(item) = self.client.try_recv_item() {
                match item {
                    WireInboundItem::SessionStarted {
                        session_id,
                        reconnected,
                    } => {
                        return Some(PairInboundEvent::SessionStarted {
                            session_id,
                            reconnected,
                        });
                    }
                    WireInboundItem::Overflowed { session_id } => {
                        return Some(PairInboundEvent::Overflowed { session_id });
                    }
                    WireInboundItem::Frame { session_id, frame } => match frame.kind {
                        NvWireKind::SceneKeyframe => {
                            return Some(PairInboundEvent::Keyframe {
                                session_id,
                                sequence: frame.sequence,
                                payload: frame.payload,
                            });
                        }
                        NvWireKind::CommandDelta => {
                            return Some(PairInboundEvent::Delta {
                                session_id,
                                sequence: frame.sequence,
                                payload: frame.payload,
                            });
                        }
                        _ => continue,
                    },
                }
            }
            None
        }

        pub(crate) fn send_events(&self, events: ValidatedEvents<'_>) -> bool {
            super::replica::send_validated_events(&self.client, events)
        }

        pub(crate) fn sync_metrics(&mut self, dst: &mut NvRuntimeMetrics) {
            let m = self.client.metrics();
            let drx = m.wire_bytes_rx.saturating_sub(self.last_rx);
            let dtx = m.wire_bytes_tx.saturating_sub(self.last_tx);
            self.last_rx = m.wire_bytes_rx;
            self.last_tx = m.wire_bytes_tx;
            dst.wire_bytes_rx = dst.wire_bytes_rx.saturating_add(drx);
            dst.wire_bytes_tx = dst.wire_bytes_tx.saturating_add(dtx);
            dst.pair_connected = u32::from(self.client.is_connected());
        }

        pub(crate) fn overlay_live_metrics(&self, dst: &mut NvRuntimeMetrics) {
            let m = self.client.metrics();
            let drx = m.wire_bytes_rx.saturating_sub(self.last_rx);
            let dtx = m.wire_bytes_tx.saturating_sub(self.last_tx);
            dst.wire_bytes_rx = dst.wire_bytes_rx.saturating_add(drx);
            dst.wire_bytes_tx = dst.wire_bytes_tx.saturating_add(dtx);
            dst.pair_connected = u32::from(self.client.is_connected());
        }

        pub(crate) fn dropped_inbound(&self) -> u64 {
            self.client.dropped_inbound()
        }

        pub(crate) fn shutdown(&mut self) {
            self.disable_wake();
            self.pending_ack_session.store(0, Ordering::Release);
            if let Some(mut rpc) = self.host_rpc.take() {
                rpc.shutdown();
            }
            self.client.shutdown();
        }
    }
}

#[cfg(not(all(feature = "wire", not(target_arch = "wasm32"))))]
mod disabled {
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    use nativeview_abi::{NvRuntimeMetrics, SurfaceId, ValidatedEvents};

    use super::PairInboundEvent;
    use crate::builder::RuntimeError;
    use crate::wake::WakeBridge;

    pub(crate) struct ValidatedPairUri;

    pub(crate) struct PairSession;

    impl PairSession {
        pub(crate) fn validate_and_parse(
            _uri: &str,
            _token: &str,
        ) -> Result<ValidatedPairUri, RuntimeError> {
            Err(RuntimeError::Unsupported(
                "nativeview-runtime built without wire pairing support",
            ))
        }

        pub(crate) fn spawn_parsed(
            _validated: ValidatedPairUri,
            _surface_id: SurfaceId,
            _wake: Arc<WakeBridge>,
            _connected_flag: Arc<AtomicBool>,
        ) -> Result<Self, RuntimeError> {
            Err(RuntimeError::Unsupported(
                "nativeview-runtime built without wire pairing support",
            ))
        }

        pub(crate) fn pending_inbound(&self) -> usize {
            0
        }

        pub(crate) fn on_session_started(
            &mut self,
            _session_id: u64,
            _reconnected: bool,
            _has_prior_state: bool,
        ) {
        }

        pub(crate) fn on_overflowed(&mut self, _session_id: u64) {}

        pub(crate) fn on_decode_error(&mut self, _session_id: u64, _sequence: u32) {}

        pub(crate) fn should_apply(&self, _is_keyframe: bool, _is_frame1: bool) -> bool {
            true
        }

        pub(crate) fn mark_keyframe_applied(&mut self) {}

        pub(crate) fn arm_frame_ack(&self, _session_id: u64, _sequence: u32) {}

        pub(crate) fn flush_pending_ack(&self) {}

        pub(crate) fn send_viewport_layout(&self, _viewport: nativeview_engine::Viewport) -> bool {
            false
        }

        pub(crate) fn try_recv_event(&self) -> Option<PairInboundEvent> {
            None
        }

        pub(crate) fn send_events(&self, _events: ValidatedEvents<'_>) -> bool {
            false
        }

        pub(crate) fn sync_metrics(&mut self, dst: &mut NvRuntimeMetrics) {
            dst.pair_connected = 0;
        }

        pub(crate) fn overlay_live_metrics(&self, dst: &mut NvRuntimeMetrics) {
            dst.pair_connected = 0;
        }

        pub(crate) fn dropped_inbound(&self) -> u64 {
            0
        }

        pub(crate) fn disable_wake(&self) {}

        pub(crate) fn shutdown(&mut self) {}
    }
}

#[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
pub(crate) use enabled::PairSession;

#[cfg(not(all(feature = "wire", not(target_arch = "wasm32"))))]
pub(crate) use disabled::PairSession;
