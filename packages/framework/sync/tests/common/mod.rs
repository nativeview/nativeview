//! A room with several editors at one text, driven frame by frame.
#![allow(dead_code, reason = "every test binary uses its own part")]

pub mod people;

use nativeview_sync::text::{TextEdit, TextOp, TextSeq, TextUndo};
use nativeview_sync::{
    CrdtRecord, ManualSyncRandom, MemorySyncHub, NvCrdtDelta, PeerId, PeerRole, Person, RoomConfig,
    RoomId, RoomPolicy, SessionId, StateKey, SyncBody, SyncClient, SyncError, SyncFrame,
    TextCommand, VersionVector,
};

pub const ROOM: RoomId = RoomId::of("text");
pub const BODY: StateKey = StateKey::of("body");
/// Gives every client and every start of a room another number.
pub static RANDOM: ManualSyncRandom = ManualSyncRandom::new(1);

pub struct Desk<P: RoomPolicy> {
    pub hub: MemorySyncHub<P>,
    pub now: u64,
}

impl<P: RoomPolicy> Desk<P> {
    pub fn with_policy(policy: P, seed: u64) -> Self {
        Self::with_config(RoomConfig::new(ROOM), policy, seed)
    }

    pub fn with_config(config: RoomConfig, policy: P, seed: u64) -> Self {
        Self {
            hub: MemorySyncHub::with_policy(config, policy, seed),
            now: 1_000,
        }
    }

    pub fn join(&mut self, peer: u64) -> SessionId {
        self.join_as(peer, PeerRole::CrdtPeer)
    }

    pub fn join_as(&mut self, peer: u64, role: PeerRole) -> SessionId {
        let client = SyncClient::with_peer_id(ROOM, PeerId::new(peer)).with_role(role);
        let sid = self.hub.add_client(client);
        self.pump();
        sid
    }

    /// Connects `peer` over a connection the server found `person` behind.
    pub fn join_person(&mut self, person: &Person, peer: u64) -> SessionId {
        let client = SyncClient::with_peer_id(ROOM, PeerId::new(peer));
        let sid = self.hub.add_client_of(person.clone(), client);
        self.pump();
        sid
    }

    pub fn pump(&mut self) {
        self.now += 1;
        self.hub.pump_until_idle(self.now, 20).expect("pump");
    }

    pub fn client(&mut self, sid: SessionId) -> &mut SyncClient {
        self.hub.client_mut(sid).expect("client")
    }

    pub fn edit(&mut self, sid: SessionId, command: &TextCommand<'_>) -> Option<TextUndo> {
        self.edit_op(sid, command).map(|e| e.undo)
    }

    pub fn edit_op(&mut self, sid: SessionId, command: &TextCommand<'_>) -> Option<TextEdit> {
        self.now += 1;
        let now = self.now;
        let edit = self.client(sid).edit_text(BODY, command, now);
        edit.expect("edit")
    }

    pub fn insert(&mut self, sid: SessionId, at: usize, text: &str) {
        self.edit(sid, &TextCommand::Insert { at, text });
    }

    pub fn text(&self, sid: SessionId) -> String {
        let doc = self.hub.client(sid).expect("client").doc();
        doc.read_text(BODY)
            .map_or_else(String::new, |t| t.as_str().to_owned())
    }

    pub fn room_text(&self) -> String {
        let doc = self.hub.room().doc();
        doc.read_text(BODY)
            .map_or_else(String::new, |t| t.as_str().to_owned())
    }

    /// Sends an operation the way a modified client could.
    pub fn send_raw(
        &mut self,
        sid: SessionId,
        text: StateKey,
        op: TextOp,
    ) -> Result<(), SyncError> {
        let sender = op.op_ids().id.peer;
        let record = CrdtRecord::Text {
            namespace: 0,
            text_id: text.raw(),
            op,
        };
        let delta = NvCrdtDelta::new(sender, VersionVector::new(), vec![record]);
        let body = SyncBody::SyncDelta {
            room_epoch: self.hub.room().room_epoch(),
            delta,
        };
        let bytes = SyncFrame::new(ROOM, body).encode().expect("encode");
        let frame = SyncFrame::decode(&bytes, 16 << 20).expect("decode");
        self.hub.room_mut().handle_sync_frame(sid, frame, self.now)
    }

    pub fn room_seq(&self) -> &TextSeq {
        self.hub.room().doc().read_text(BODY).expect("text")
    }
}
