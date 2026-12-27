//! One open room of a [`super::DirectSyncEngine`].

use std::collections::HashMap;

use nativeview_crdt::{History, PeerId};

use super::convert::map_status;
use crate::client::SyncClient;
use crate::error::SyncError;
use crate::handles::{RoomId, SeededKeyBuildHasher, StateKey, SyncSlotId};
use crate::random::SyncRandom;
use crate::spec::{PeerPresence, RoomAccess, RoomStatus, SyncPerson};
use crate::wire::PeerRole;

pub(super) struct RoomEntry {
    pub(super) client: SyncClient,
    pub(super) key_names: HashMap<StateKey, String, SeededKeyBuildHasher>,
    pub(super) dirty_scratch: Vec<SyncSlotId>,
    pub(super) text_history: History,
}

impl RoomEntry {
    pub(super) fn new(room_name: &str, random: &dyn SyncRandom) -> Result<Self, SyncError> {
        let room_id = RoomId::of(room_name);
        Ok(Self {
            client: SyncClient::new(room_id, random)?,
            key_names: HashMap::with_hasher(SeededKeyBuildHasher::new_random()),
            dirty_scratch: Vec::with_capacity(16),
            text_history: History::new(),
        })
    }

    pub(super) fn record_key_name(&mut self, key_str: &str) -> StateKey {
        let sk = StateKey::of(key_str);
        self.key_names
            .entry(sk)
            .or_insert_with(|| key_str.to_owned());
        sk
    }

    pub(super) fn snapshot_peers(&self) -> Vec<PeerPresence> {
        let mut out: Vec<PeerPresence> = self
            .client
            .presence()
            .iter_active()
            .map(|(slot, meta)| {
                let cursor = slot.cursor();
                PeerPresence {
                    peer_id: slot.peer_id.0,
                    person: self.person(slot.peer_id),
                    meta: meta.to_vec(),
                    cursor_x: cursor.map(|(x, _)| x),
                    cursor_y: cursor.map(|(_, y)| y),
                    last_seen_ms: slot.last_seen_ms,
                }
            })
            .collect();
        out.sort_unstable_by_key(|p| p.peer_id);
        out
    }

    pub(super) fn key_name(&self, key: StateKey) -> String {
        let name = self.key_names.get(&key).cloned();
        name.unwrap_or_else(|| key.to_string())
    }

    pub(super) fn person(&self, peer: PeerId) -> Option<SyncPerson> {
        let person = self.client.people().of_peer(peer)?;
        (!person.is_anonymous()).then(|| SyncPerson {
            id: person.id().as_str().to_owned(),
            name: person.name().to_owned(),
            image: person.image().map(str::to_owned),
        })
    }

    /// Everything besides the document an app wants to hear about.
    pub(super) fn standing(&self) -> (RoomStatus, RoomAccess) {
        let access = match self.client.role() {
            PeerRole::ReadOnly => RoomAccess::ReadOnly,
            PeerRole::CrdtPeer | PeerRole::ThinClient => RoomAccess::ReadWrite,
        };
        (map_status(self.client.status()), access)
    }

    pub(super) fn drain_dirty_key_names(&mut self) -> Vec<String> {
        self.dirty_scratch.clear();
        self.client
            .doc_mut()
            .drain_dirty_slots(&mut self.dirty_scratch);
        let mut names = Vec::with_capacity(self.dirty_scratch.len());
        for &slot in &self.dirty_scratch {
            if let Some(meta) = self.client.doc().meta(slot) {
                names.push(self.key_name(meta.state_key));
            }
        }
        names
    }
}
