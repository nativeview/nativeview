//! A room with several editors at one text, driven frame by frame.
#![allow(dead_code, reason = "every test binary uses its own part")]

pub mod people;

use nativeview_sync::says::{About, Slot};
use nativeview_sync::text::{IdSpan, TextOp, TextSeq};
use nativeview_sync::{
    CrdtRecord, History, ManualSyncRandom, MemorySyncHub, NvCrdtDelta, OpId, PeerId, PeerRole,
    Person, RoomConfig, RoomId, RoomPolicy, Say, SessionId, StateKey, Step, SyncBody, SyncClient,
    SyncError, SyncFrame, TextCommand, VersionVector,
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

    pub fn edit(&mut self, sid: SessionId, command: &TextCommand<'_>) -> CrdtRecord {
        self.now += 1;
        let now = self.now;
        let edit = self.client(sid).edit_text(BODY, command, now);
        edit.expect("edit")
    }

    /// Makes an edit that is a history by itself.
    pub fn step(&mut self, sid: SessionId, command: &TextCommand<'_>) -> History {
        let record = self.edit(sid, command);
        history_of([record])
    }

    /// Brings deleted characters back, as far as they are deleted.
    pub fn restore(&mut self, sid: SessionId, chars: &[IdSpan]) -> History {
        self.now += 1;
        let now = self.now;
        let said = self.client(sid).restore_text(BODY, chars, now);
        history_of(said.expect("restore"))
    }

    pub fn undo(&mut self, sid: SessionId, history: &mut History) -> bool {
        self.now += 1;
        let now = self.now;
        self.client(sid).undo(history, now).expect("undo")
    }

    pub fn redo(&mut self, sid: SessionId, history: &mut History) -> bool {
        self.now += 1;
        let now = self.now;
        self.client(sid).redo(history, now).expect("redo")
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
        let record = CrdtRecord::Text {
            namespace: 0,
            text_id: text.raw(),
            op,
        };
        self.send_records(sid, vec![record])
    }

    /// Sends records the way a modified client could.
    pub fn send_records(
        &mut self,
        sid: SessionId,
        records: Vec<CrdtRecord>,
    ) -> Result<(), SyncError> {
        let sender = records[0].op_ids().id.peer;
        let delta = NvCrdtDelta::new(sender, VersionVector::new(), records);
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

/// A history with these operations as its only step.
fn history_of(records: impl IntoIterator<Item = CrdtRecord>) -> History {
    let mut step = Step::default();
    records.into_iter().for_each(|record| step.add(&record));
    let mut history = History::new();
    history.record(step, false);
    history
}

/// The statement `op` about operations of the shared text.
pub fn say(op: OpId, on: bool, ops: Vec<IdSpan>, chars: Vec<IdSpan>) -> CrdtRecord {
    let slot = Slot {
        namespace: 0,
        entity: BODY.raw(),
    };
    CrdtRecord::Say(Say {
        op,
        on,
        about: vec![About { slot, ops, chars }],
        answers: Vec::new(),
    })
}
