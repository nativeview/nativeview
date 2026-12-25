//! Deterministic in-memory `MemorySyncHub` connecting one sans-I/O [`Room`] and `N`
//! [`SyncClient`]s with programmable drop, reorder, duplicate, and partition/heal fault injection.

use std::collections::{BTreeMap, BTreeSet};

use bytes::Bytes;

use crate::client::SyncClient;
use crate::error::SyncError;
use crate::handles::SessionId;
use crate::people::{Connection, Person};
use crate::presence::PresenceTickScratch;
use crate::room::{AllowAllPolicy, OutboundChannel, OutboundPacket, Room, RoomConfig, RoomPolicy};
use crate::wire::{PRESENCE_SINGLE_UPDATE_BUF_LEN, SyncFrame};

/// Programmable network fault model for deterministic property and convergence testing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NetworkFaults {
    /// Percentage (`0..=100`) of reliable sync frames dropped in flight (recovered via digest).
    pub drop_sync_percent: u8,
    /// Percentage (`0..=100`) of reliable sync frames duplicated in flight.
    pub duplicate_sync_percent: u8,
    /// When `true`, buffered sync frames are deterministically shuffled before delivery.
    pub reorder_sync: bool,
    /// Percentage (`0..=100`) of unreliable presence datagrams dropped in flight.
    pub drop_datagram_percent: u8,
}

#[derive(Debug, Clone)]
struct HubRng(u64);

impl HubRng {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn percent(&mut self, pct: u8) -> bool {
        if pct == 0 {
            return false;
        }
        if pct >= 100 {
            return true;
        }
        (self.next_u64() % 100) < u64::from(pct)
    }

    fn shuffle<T>(&mut self, slice: &mut [T]) {
        for i in (1..slice.len()).rev() {
            let j = (self.next_u64() as usize) % (i + 1);
            slice.swap(i, j);
        }
    }
}

/// Deterministic in-memory room + client testbed supporting fault injection and partition/heal.
pub struct MemorySyncHub<P: RoomPolicy = AllowAllPolicy> {
    room: Room<P>,
    clients: BTreeMap<SessionId, SyncClient>,
    connections: BTreeMap<SessionId, Connection>,
    partitioned: BTreeSet<SessionId>,
    next_session_raw: u32,
    faults: NetworkFaults,
    rng: HubRng,
    scratch: PresenceTickScratch,
}

impl MemorySyncHub<AllowAllPolicy> {
    /// Creates an in-memory hub with [`AllowAllPolicy`] and a fixed deterministic RNG seed.
    pub fn new(config: RoomConfig) -> Self {
        Self::with_policy(config, AllowAllPolicy, 0x5EED_CAFE_1234_5678)
    }
}

impl<P: RoomPolicy> MemorySyncHub<P> {
    /// Creates an in-memory hub governed by `policy` with an explicit RNG `seed` for fault injection.
    pub fn with_policy(config: RoomConfig, policy: P, seed: u64) -> Self {
        let cap = config.max_peers;
        Self {
            room: Room::with_epoch(config, policy, (seed as u32).max(1)),
            clients: BTreeMap::new(),
            connections: BTreeMap::new(),
            partitioned: BTreeSet::new(),
            next_session_raw: 1,
            faults: NetworkFaults::default(),
            rng: HubRng::new(seed),
            scratch: PresenceTickScratch::with_capacity(cap),
        }
    }

    /// Returns a shared reference to the authoritative [`Room`].
    #[inline]
    pub const fn room(&self) -> &Room<P> {
        &self.room
    }

    /// Returns a mutable reference to the authoritative [`Room`].
    #[inline]
    pub fn room_mut(&mut self) -> &mut Room<P> {
        &mut self.room
    }

    /// Looks up a registered [`SyncClient`] by its [`SessionId`].
    #[inline]
    pub fn client(&self, sid: SessionId) -> Option<&SyncClient> {
        self.clients.get(&sid)
    }

    /// Looks up a registered [`SyncClient`] mutably by its [`SessionId`].
    #[inline]
    pub fn client_mut(&mut self, sid: SessionId) -> Option<&mut SyncClient> {
        self.clients.get_mut(&sid)
    }

    /// Updates the programmable [`NetworkFaults`] profile applied during frame pumping.
    #[inline]
    pub fn set_faults(&mut self, faults: NetworkFaults) {
        self.faults = faults;
    }

    /// Registers a client of [`Person::anonymous`] ([`Self::add_client_of`]).
    pub fn add_client(&mut self, client: SyncClient) -> SessionId {
        self.add_client_of(Person::anonymous(), client)
    }

    /// Registers a client with a fresh non-zero [`SessionId`] and initiates its join handshake.
    /// `person` is who a server would have found behind the connection.
    pub fn add_client_of(&mut self, person: Person, mut client: SyncClient) -> SessionId {
        let raw = self.next_session_raw;
        self.next_session_raw = self.next_session_raw.saturating_add(1).max(1);
        let sid = SessionId::new(raw).unwrap_or_else(|| {
            // `raw` starts at 1 and saturates at u32::MAX; unreachable 0 fallback to 1.
            SessionId::from_non_zero(core::num::NonZeroU32::MIN)
        });
        client.connect();
        self.connections
            .insert(sid, Connection::new(sid, person, u64::from(raw)));
        self.clients.insert(sid, client);
        sid
    }

    /// Simulates an abrupt transport disconnect for `sid`, triggering reliable `PeerLeft`.
    pub fn disconnect_client(&mut self, sid: SessionId, now_ms: u64) -> Option<SyncClient> {
        self.partitioned.remove(&sid);
        self.connections.remove(&sid);
        let _ = self.room.on_peer_disconnected(sid, now_ms);
        self.clients.remove(&sid)
    }

    /// Simulates a network partition cutting off `sid` from the room (offline local edits work).
    pub fn partition(&mut self, sid: SessionId) {
        self.partitioned.insert(sid);
    }

    /// Heals a previously partitioned session and triggers reconnect `JoinRoom` anti-entropy.
    pub fn heal(&mut self, sid: SessionId) {
        self.partitioned.remove(&sid);
        if let Some(client) = self.clients.get_mut(&sid) {
            client.on_reconnect();
        }
    }

    /// Triggers a `SyncDigest` exchange from every non-partitioned client (anti-entropy healing
    /// after simulated frame drops).
    pub fn trigger_anti_entropy(&mut self) {
        for (&sid, client) in &mut self.clients {
            if !self.partitioned.contains(&sid) {
                client.enqueue_digest();
            }
        }
    }

    /// Pumps all client and room sync outboxes across wire encode/decode until quiescent or
    /// `max_rounds` is reached. Returns total delivered frames.
    pub fn pump_until_idle(&mut self, now_ms: u64, max_rounds: usize) -> Result<usize, SyncError> {
        let mut total_delivered = 0usize;
        let max_delta = self.room.config().max_delta_bytes;

        for _ in 0..max_rounds {
            let mut round_work = 0usize;

            // 1. Collect outbound frames from all non-partitioned clients (real binary encode).
            let mut client_to_room: Vec<(SessionId, Bytes)> = Vec::new();
            for (&sid, client) in &mut self.clients {
                if self.partitioned.contains(&sid) {
                    continue;
                }
                client.tick(now_ms);
                while let Some(frame) = client.pop_sync_outbound() {
                    let bytes = frame.encode_bytes()?;
                    if self.rng.percent(self.faults.drop_sync_percent) {
                        continue;
                    }
                    client_to_room.push((sid, bytes.clone()));
                    if self.rng.percent(self.faults.duplicate_sync_percent) {
                        client_to_room.push((sid, bytes));
                    }
                }
            }
            if self.faults.reorder_sync && client_to_room.len() > 1 {
                self.rng.shuffle(&mut client_to_room);
            }
            for (sid, bytes) in client_to_room {
                let decoded = SyncFrame::decode(&bytes, max_delta)?;
                let from = self
                    .connections
                    .get(&sid)
                    .cloned()
                    .unwrap_or_else(|| sid.into());
                let _ = self.room.handle_sync_frame(from, decoded, now_ms);
                round_work += 1;
            }

            // 2. Drain outbound packets from the room to all non-partitioned clients.
            let mut room_to_client: Vec<(SessionId, OutboundPacket)> = Vec::new();
            let _ = self.room.drain_all_outbound(&mut room_to_client);
            if self.faults.reorder_sync && room_to_client.len() > 1 {
                self.rng.shuffle(&mut room_to_client);
            }
            for (sid, pkt) in room_to_client {
                if self.partitioned.contains(&sid) {
                    continue;
                }
                match pkt.channel {
                    OutboundChannel::ReliableSync => {
                        if self.rng.percent(self.faults.drop_sync_percent) {
                            continue;
                        }
                        let dup = self.rng.percent(self.faults.duplicate_sync_percent);
                        if let Some(client) = self.clients.get_mut(&sid) {
                            let decoded = SyncFrame::decode(&pkt.payload, max_delta)?;
                            client.handle_sync_frame(decoded, now_ms)?;
                            round_work += 1;
                            if dup {
                                let decoded_dup = SyncFrame::decode(&pkt.payload, max_delta)?;
                                client.handle_sync_frame(decoded_dup, now_ms)?;
                                round_work += 1;
                            }
                        }
                    }
                    OutboundChannel::ReliablePresence => {
                        if let Some(client) = self.clients.get_mut(&sid) {
                            let _ = client.handle_presence_bytes(&pkt.payload, now_ms)?;
                            round_work += 1;
                        }
                    }
                    OutboundChannel::PresenceDatagram => {
                        if self.rng.percent(self.faults.drop_datagram_percent) {
                            continue;
                        }
                        if let Some(client) = self.clients.get_mut(&sid) {
                            let _ = client.handle_presence_bytes(&pkt.payload, now_ms)?;
                            round_work += 1;
                        }
                    }
                }
            }

            total_delivered += round_work;
            if round_work == 0 {
                break;
            }
        }
        Ok(total_delivered)
    }

    /// Runs one presence tick: polls all non-partitioned clients' throttlers into `Room`,
    /// flushes `Room`'s dirty presence tick + TTL sweep, and delivers resulting packets.
    pub fn tick_presence(&mut self, now_ms: u64) -> Result<usize, SyncError> {
        let mut stack_buf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
        let sids: Vec<SessionId> = self.clients.keys().copied().collect();
        for sid in sids {
            if self.partitioned.contains(&sid) {
                continue;
            }
            let written = if let Some(client) = self.clients.get_mut(&sid) {
                client.poll_presence_into(now_ms, &mut stack_buf)?
            } else {
                None
            };
            if let Some(len) = written
                && !self.rng.percent(self.faults.drop_datagram_percent)
            {
                let _ = self
                    .room
                    .handle_presence_bytes(sid, &stack_buf[..len], now_ms);
            }
        }
        let frames = self.room.flush_presence_tick(now_ms, &mut self.scratch)?;
        let _ = self.pump_until_idle(now_ms, 4)?;
        Ok(frames)
    }
}
