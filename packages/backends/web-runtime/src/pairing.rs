//! Binary `NvWireFrame` v2 thin-client pairing state machine and cross-target
//! [`PairedWebSession`] backed by `nativeview-wire-core` (works identically in browser `wasm32`
//! over `WebTransport` / `WebSocket` and in native tests).

use std::collections::VecDeque;

use nativeview_abi::{
    DisplayCornerRadii, DisplayCutout, EventBatchBuf, EventFlags, NvHostEventBatchBuilder,
    SafeAreaInsets, SurfaceId, TimestampUs, WindowStateLatch, NV_EVENT_WINDOW_DISPLAY_CORNERS,
    NV_EVENT_WINDOW_DISPLAY_CUTOUT, NV_EVENT_WINDOW_HIGH_CONTRAST,
    NV_EVENT_WINDOW_KEYBOARD_INSETS, NV_EVENT_WINDOW_PRINTING, NV_EVENT_WINDOW_REDUCED_MOTION,
    NV_EVENT_WINDOW_SAFE_AREA_INSETS, NV_EVENT_WINDOW_TEXT_SCALE, ROOT_NODE_ID, SERVICE_WINDOW,
};
use nativeview_abi::keyboard::KeyboardInsets;
use nativeview_backend_web::WebBackend;
use nativeview_engine::{BackendError, StoreBackend, StoreWireReplica, Viewport};
use nativeview_store::NodeStore;
use nativeview_wire_core::{
    NvWireClientSession, NvWireClientState, NvWireIngestOutcome, DEFAULT_MAX_WIRE_FRAME_BYTES,
};

/// Connection lifecycle state of [`PairClientMachine`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairClientState {
    /// Not connected to a remote pairing host.
    Disconnected,
    /// `ClientHello` sent; awaiting server handshake acceptance.
    Connecting,
    /// Handshake succeeded with an active server-assigned session ID.
    Connected {
        /// Server-assigned pairing session identifier.
        session_id: u32,
    },
    /// Server rejected the pairing handshake with an explanation.
    Rejected(String),
}

/// Decoded result of feeding one inbound binary `NvWireFrame` v2 message into [`PairClientMachine`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PairInboundOutcome {
    /// `true` when this message completed the initial pairing handshake.
    pub handshake_completed: bool,
    /// Decoded `(sequence, nv02_payload)` scene frames ready to apply.
    pub frames: Vec<(u32, Vec<u8>)>,
    /// Protocol-generated outbound reply frames (e.g. `Pong` or `Ack`) to send back.
    pub outbound: Vec<Vec<u8>>,
    /// `true` when the remote peer sent a graceful `Bye` frame.
    pub peer_closed: bool,
}

/// Thin `wasm32`-clean wrapper around [`nativeview_wire_core::NvWireClientSession`].
pub struct PairClientMachine {
    session: NvWireClientSession,
    raw_bytes_rx: u64,
}

impl PairClientMachine {
    /// Creates a new pairing client state machine using `token` for authentication.
    pub fn new(token: impl Into<String>) -> Self {
        Self {
            session: NvWireClientSession::new(token, "nativeview-web-shell")
                .with_max_frame_bytes(DEFAULT_MAX_WIRE_FRAME_BYTES),
            raw_bytes_rx: 0,
        }
    }

    /// Returns the current [`PairClientState`].
    pub fn state(&self) -> PairClientState {
        match self.session.state() {
            NvWireClientState::Disconnected | NvWireClientState::Closed => {
                PairClientState::Disconnected
            }
            NvWireClientState::Connecting => PairClientState::Connecting,
            NvWireClientState::Connected { session_id } => PairClientState::Connected {
                session_id: *session_id,
            },
            NvWireClientState::Rejected { reason, detail } => {
                PairClientState::Rejected(format!("pairing rejected ({reason:?}): {detail}"))
            }
        }
    }

    /// Returns `true` once the pairing handshake has completed.
    pub fn is_connected(&self) -> bool {
        self.session.is_connected()
    }

    /// Returns the server-assigned session ID (`0` before connecting).
    pub fn session_id(&self) -> u32 {
        self.session.session_id().unwrap_or(0)
    }

    /// Returns the last applied wire frame sequence number.
    pub fn last_applied_seq(&self) -> u32 {
        self.session.metrics().last_sequence
    }

    /// Returns the total number of scene frames received so far.
    pub fn frames_received(&self) -> u64 {
        self.session.metrics().frames_received
    }

    /// Returns total compressed/framed wire bytes received.
    pub fn wire_bytes_rx(&self) -> u64 {
        self.session.metrics().wire_bytes_rx
    }

    /// Returns total decoded `NV02` payload bytes received.
    pub fn raw_bytes_rx(&self) -> u64 {
        self.raw_bytes_rx
    }

    /// Returns the total number of input event batches transmitted.
    pub fn events_tx(&self) -> u64 {
        self.session.metrics().events_sent
    }

    /// Encodes the initial `ClientHello` handshake frame.
    pub fn build_hello(&mut self) -> Vec<u8> {
        self.session.build_hello().unwrap_or_default()
    }

    /// Ingests one inbound binary `NvWireFrame` v2 packet and returns its decoded outcome.
    pub fn on_binary_message(&mut self, bytes: &[u8]) -> Result<PairInboundOutcome, String> {
        let mut out = PairInboundOutcome::default();
        let outcome = self
            .session
            .ingest_frame_bytes(bytes)
            .map_err(|e| e.to_string())?;
        let seq = self.session.metrics().last_sequence;

        match outcome {
            NvWireIngestOutcome::Connected { .. } => {
                out.handshake_completed = true;
            }
            NvWireIngestOutcome::Rejected { reason, detail } => {
                return Err(format!("pairing rejected ({reason:?}): {detail}"));
            }
            NvWireIngestOutcome::CommandDelta(payload)
            | NvWireIngestOutcome::SceneKeyframe(payload) => {
                self.raw_bytes_rx = self.raw_bytes_rx.saturating_add(payload.len() as u64);
                out.frames.push((seq, payload));
            }
            NvWireIngestOutcome::CrdtDelta(_)
            | NvWireIngestOutcome::Presence(_)
            | NvWireIngestOutcome::HotPatch(_)
            | NvWireIngestOutcome::Rpc(_)
            | NvWireIngestOutcome::Push(_)
            | NvWireIngestOutcome::DispatchOutcome { .. }
            | NvWireIngestOutcome::Ping
            | NvWireIngestOutcome::Pong => {}
            NvWireIngestOutcome::Bye => {
                out.peer_closed = true;
            }
        }

        while let Some(reply) = self.session.pop_outbound() {
            out.outbound.push(reply);
        }
        Ok(out)
    }

    /// Encodes a non-empty [`EventBatchBuf`] into a binary wire frame once connected.
    pub fn encode_input_events(&mut self, events: &EventBatchBuf) -> Result<Vec<u8>, String> {
        if events.is_empty() {
            return Ok(Vec::new());
        }
        if !self.is_connected() {
            return Err("cannot send EventBatch before handshake completes".to_string());
        }
        let encoded_ring = events.to_wire_bytes();
        self.session
            .encode_event_batch(&encoded_ring)
            .map_err(|e| e.to_string())
    }

    /// Encodes an upstream `HostEvents` frame (the rendering host's window state batch) once
    /// connected.
    pub fn encode_host_events(&mut self, batch: &[u8]) -> Option<Vec<u8>> {
        if !self.is_connected() {
            return None;
        }
        self.session.encode_host_events(batch).ok()
    }

    /// Encodes a keyframe resync request when connected.
    pub fn build_keyframe_request(&mut self) -> Option<Vec<u8>> {
        if !self.is_connected() {
            return None;
        }
        self.session.build_keyframe_request().ok()
    }

    /// Encodes a graceful `Bye` disconnect frame when connected.
    pub fn build_bye(&mut self) -> Option<Vec<u8>> {
        if !self.is_connected() {
            return None;
        }
        self.session.build_bye().ok()
    }
}

/// Cross-target paired thin-client web session binding [`PairClientMachine`] directly to
/// `StoreWireReplica<WebBackend>` (zero local app VDOM).
pub struct PairedWebSession {
    surface_id: SurfaceId,
    client: PairClientMachine,
    replica: StoreWireReplica<WebBackend>,
    viewport: Viewport,
    outbound_queue: VecDeque<Vec<u8>>,
    /// This browser host's window state (its `WebBackend` environment): sent to the remote app
    /// on every handshake and again whenever it changes.
    window_state: WindowStateLatch,
    window_batch: NvHostEventBatchBuilder,
}

impl PairedWebSession {
    /// Creates a paired thin-client session using only core tables and default web systems.
    pub fn new(
        surface_id: SurfaceId,
        backend: WebBackend,
        viewport: Viewport,
        token: impl Into<String>,
    ) -> Self {
        Self::new_with_registrar(surface_id, backend, viewport, token, |_| {}, || {})
    }

    /// Creates a paired thin-client session with custom web system and table registrars.
    pub fn new_with_registrar(
        surface_id: SurfaceId,
        mut backend: WebBackend,
        viewport: Viewport,
        token: impl Into<String>,
        register_systems: fn(&mut WebBackend),
        register_tables: fn(),
    ) -> Self {
        register_systems(&mut backend);
        backend.set_viewport(surface_id, viewport);
        nativeview_tables::tables::register_core_tables();
        register_tables();
        let window_state = WindowStateLatch::new();
        let _ = window_state.ingest_batch(&backend.host_environment_batch());
        let mut window_batch = NvHostEventBatchBuilder::with_capacity(768);
        // Seed a complete baseline snapshot (zero safe area, no cutout, zero display corners,
        // hidden keyboard, and default false reduced-motion/high-contrast/printing) so a newly
        // connected client with defaults clears any non-zero state latched by a previous peer.
        let zero_u32 = 0u32.to_le_bytes();
        let _ = window_batch.push_push(
            SERVICE_WINDOW,
            NV_EVENT_WINDOW_SAFE_AREA_INSETS,
            &SafeAreaInsets::ZERO.to_le_bytes(),
        );
        let (cutout_buf, cutout_len) = DisplayCutout::NONE.to_le_bytes();
        let _ = window_batch.push_push(
            SERVICE_WINDOW,
            NV_EVENT_WINDOW_DISPLAY_CUTOUT,
            &cutout_buf[..cutout_len],
        );
        let _ = window_batch.push_push(
            SERVICE_WINDOW,
            NV_EVENT_WINDOW_DISPLAY_CORNERS,
            &DisplayCornerRadii::ZERO.to_le_bytes(),
        );
        let _ = window_batch.push_push(
            SERVICE_WINDOW,
            NV_EVENT_WINDOW_KEYBOARD_INSETS,
            &KeyboardInsets::HIDDEN.to_le_bytes(),
        );
        let _ = window_batch.push_push(
            SERVICE_WINDOW,
            NV_EVENT_WINDOW_REDUCED_MOTION,
            &zero_u32,
        );
        let _ = window_batch.push_push(
            SERVICE_WINDOW,
            NV_EVENT_WINDOW_HIGH_CONTRAST,
            &zero_u32,
        );
        let _ = window_batch.push_push(
            SERVICE_WINDOW,
            NV_EVENT_WINDOW_PRINTING,
            &zero_u32,
        );
        let _ = window_batch.push_push(
            SERVICE_WINDOW,
            NV_EVENT_WINDOW_TEXT_SCALE,
            &1.0f32.to_le_bytes(),
        );
        let _ = window_state.ingest_batch(window_batch.as_bytes());
        window_batch.clear();
        let replica = StoreWireReplica::new(backend, nativeview_tables::tables::core_realization_order());
        Self {
            surface_id,
            client: PairClientMachine::new(token),
            replica,
            viewport,
            outbound_queue: VecDeque::new(),
            window_state,
            window_batch,
        }
    }

    /// Encodes host-event records directly into the session's reusable `NvHostEventBatchBuilder`
    /// scratch buffer (zero intermediate `Vec<u8>` allocation), updates the latch, and queues an
    /// outbound frame when connected. Returns `true` when `write` emitted at least one record.
    pub fn report_host_events_with(
        &mut self,
        write: impl FnOnce(&mut NvHostEventBatchBuilder) -> bool,
    ) -> bool {
        self.window_batch.clear();
        if !write(&mut self.window_batch) {
            return false;
        }
        if self.window_state.ingest_batch(self.window_batch.as_bytes()) {
            self.queue_window_state();
        }
        true
    }

    /// Reports this host's window state (an `NvHostEventBatch`: host environment, insets; other
    /// records are ignored) to the remote app. Queues an outbound frame when it changed and the
    /// session is connected; the latest state is sent again after every handshake.
    pub fn report_host_events(&mut self, batch: &[u8]) {
        if self.window_state.ingest_batch(batch) {
            self.queue_window_state();
        }
    }

    /// Queues the window state the remote app has not seen yet.
    fn queue_window_state(&mut self) {
        if !self.client.is_connected() {
            return;
        }
        self.window_batch.clear();
        if self.window_state.drain_into(&mut self.window_batch) == 0 {
            return;
        }
        if let Some(pkt) = self.client.encode_host_events(self.window_batch.as_bytes()) {
            self.outbound_queue.push_back(pkt);
        }
    }

    /// Returns a shared reference to the underlying [`WebBackend`].
    pub fn backend(&self) -> &WebBackend {
        self.replica.backend()
    }

    /// Returns a mutable reference to the underlying [`WebBackend`].
    pub fn backend_mut(&mut self) -> &mut WebBackend {
        self.replica.backend_mut()
    }

    /// Returns a shared reference to the replicated [`NodeStore`].
    pub fn store(&self) -> &NodeStore {
        self.replica.store()
    }

    /// Returns the number of live nodes in the replicated store.
    pub fn node_count(&self) -> usize {
        self.replica.store().live_nodes().count()
    }

    /// Renders the replicated DOM mirror tree as an HTML fragment string.
    pub fn render_html(&self) -> String {
        self.replica.backend().render_html(self.replica.store())
    }

    /// Returns a shared reference to the inner [`PairClientMachine`].
    pub fn client(&self) -> &PairClientMachine {
        &self.client
    }

    /// Returns `true` once the pairing handshake has completed.
    pub fn is_connected(&self) -> bool {
        self.client.is_connected()
    }

    /// Returns the server-assigned session ID (`0` before connecting).
    pub fn session_id(&self) -> u32 {
        self.client.session_id()
    }

    /// Returns the total number of remote scene frames received.
    pub fn frames_received(&self) -> u64 {
        self.client.frames_received()
    }

    /// Returns the sequence number of the last applied remote scene frame.
    pub fn last_applied_seq(&self) -> u32 {
        self.client.last_applied_seq()
    }

    /// Encodes the initial `ClientHello` handshake frame.
    pub fn build_hello(&mut self) -> Vec<u8> {
        self.client.build_hello()
    }

    /// Processes an inbound pairing frame, applies scene deltas, and returns the next outbound frame (if any).
    pub fn on_pair_binary_message(&mut self, raw: &[u8]) -> Result<Vec<u8>, String> {
        let outcome = self.client.on_binary_message(raw)?;
        for msg in outcome.outbound {
            if !msg.is_empty() {
                self.outbound_queue.push_back(msg);
            }
        }
        let mut last_seq = None;
        for (seq, cmd_bytes) in outcome.frames {
            if let Err(e) = self.apply_remote_frame(&cmd_bytes) {
                if let Ok(ack) = self
                    .client
                    .session
                    .build_frame_ack(seq, nativeview_wire_core::FRAME_ACK_STATUS_DECODE_ERROR)
                {
                    self.outbound_queue.push_back(ack);
                }
                if let Ok(req) = self.client.session.build_keyframe_request() {
                    self.outbound_queue.push_back(req);
                }
                return Err(format!(
                    "WebBackend submit_nv02_frame failed for seq {seq}: {e}"
                ));
            }
            last_seq = Some(seq);
        }
        if let Some(seq) = last_seq
            && let Ok(ack) = self
                .client
                .session
                .build_frame_ack(seq, nativeview_wire_core::FRAME_ACK_STATUS_APPLIED)
        {
            self.outbound_queue.push_back(ack);
        }
        if outcome.handshake_completed {
            // A new session: the remote app has none of this host's state yet.
            let _ = self.window_state.rearm();
            self.queue_window_state();
        }
        if outcome.handshake_completed
            && self.viewport.width.is_finite()
            && self.viewport.height.is_finite()
            && self.viewport.width > 0.0
            && self.viewport.height > 0.0
            && let Ok(Some(layout_pkt)) = self.encode_viewport_resize(self.viewport)
        {
            self.outbound_queue.push_back(layout_pkt);
        }
        Ok(self.outbound_queue.pop_front().unwrap_or_default())
    }

    /// Pops the next queued outbound protocol frame (`FrameAck`, `KeyframeRequest`, or layout event).
    pub fn take_outbound_message(&mut self) -> Option<Vec<u8>> {
        self.outbound_queue.pop_front()
    }

    /// Re-evaluates pure-Rust style-driven `LayoutEvent::Visibility` transitions against the
    /// replicated [`NodeStore`] using the backend's current `MediaEnv` and `InteractionTracker`.
    pub fn refresh_visibility(&mut self) {
        let (store, backend) = self.replica.store_and_backend_mut();
        backend.refresh_visibility(store);
    }

    /// Re-evaluates pure-Rust style-driven visibility transitions and queues an outbound
    /// `EventBatch` wire frame when connected and any events were emitted.
    pub fn refresh_visibility_and_queue_events(&mut self) -> bool {
        match self.drain_dom_events_as_wire_frame() {
            Ok(Some(pkt)) => {
                self.outbound_queue.push_back(pkt);
                true
            }
            _ => false,
        }
    }

    /// Re-evaluates pure-Rust style-driven visibility transitions, drains pending DOM events from
    /// `WebBackend`, and encodes them into an outbound wire frame.
    pub fn drain_dom_events_as_wire_frame(&mut self) -> Result<Option<Vec<u8>>, String> {
        let mut events = EventBatchBuf::new();
        {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.refresh_visibility(store);
            backend.drain_events(&mut events);
        }
        if events.is_empty() || !self.client.is_connected() {
            return Ok(None);
        }
        let pkt = self.client.encode_input_events(&events)?;
        Ok((!pkt.is_empty()).then_some(pkt))
    }

    /// Updates the local viewport, refreshes style-driven visibility transitions, and encodes a
    /// root layout event frame (including any newly emitted visibility events) if connected.
    pub fn encode_viewport_resize(
        &mut self,
        viewport: Viewport,
    ) -> Result<Option<Vec<u8>>, String> {
        let surface_id = self.surface_id;
        self.viewport = viewport;
        {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.set_viewport(surface_id, viewport);
            backend.refresh_visibility(store);
        }

        if !self.client.is_connected()
            || !viewport.width.is_finite()
            || !viewport.height.is_finite()
            || viewport.width <= 0.0
            || viewport.height <= 0.0
        {
            return Ok(None);
        }

        let mut batch = EventBatchBuf::with_capacity(1, 0);
        batch.push_viewport(surface_id, TimestampUs::ZERO, viewport.width, viewport.height);
        self.replica.backend_mut().drain_events(&mut batch);
        let pkt = self.client.encode_input_events(&batch)?;
        Ok((!pkt.is_empty()).then_some(pkt))
    }

    /// Encodes a root `keydown` interaction event into an outbound wire frame if connected.
    pub fn encode_keydown(
        &mut self,
        key: &str,
        meta: bool,
        ctrl: bool,
    ) -> Result<Option<Vec<u8>>, String> {
        if !self.client.is_connected() || key.is_empty() {
            return Ok(None);
        }
        let surface_id = self.surface_id;
        let mut batch = EventBatchBuf::with_capacity(1, 0);
        batch.push_key_down(nativeview_abi::KeyEventInput { surface: surface_id, node: ROOT_NODE_ID, timestamp: TimestampUs::ZERO, key, code: "", flags: EventFlags::from_modifiers(meta, ctrl, false, false, false), key_code: 0 });
        let pkt = self.client.encode_input_events(&batch)?;
        Ok((!pkt.is_empty()).then_some(pkt))
    }

    /// Encodes a graceful `Bye` disconnect frame when connected.
    pub fn build_bye(&mut self) -> Option<Vec<u8>> {
        self.client.build_bye()
    }

    fn apply_remote_frame(&mut self, command_bytes: &[u8]) -> Result<(), BackendError> {
        if command_bytes.is_empty() {
            return Ok(());
        }
        let _ = self.replica.submit_nv02_frame(command_bytes)?;
        Ok(())
    }
}
