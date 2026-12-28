//! Batch 6C sync-server hardening tests: deterministic per-room lock concurrency proof,
//! quadratic frame rejection without sibling-room starvation, and authenticated `mutate_room_doc_as`.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use nativeview_crdt::says::About;
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{CrdtRecord, MAX_WIRE_BYTES, NvCrdtDelta, OpId, PeerId, Say, VersionVector};
use nativeview_sync::{
    OutboundPacket, PeerPrincipal, PeerRole, People, Person, PersonId, RoomConfig, RoomId,
    RoomPolicy, SessionId, StateKey, SyncBody, SyncClient, SyncDoc, SyncError, SyncFrame,
    SyncRejectReason,
};
use nativeview_sync_server::{
    RoomRegistry, SyncServerError, SyncWireServer, SyncWireServerConfig, WireSyncTransport,
};
use nativeview_sync_view::RoomHandle;
use nativeview_wire::{
    NvWireClientConfig, NvWireServer, NvWireServerConfig, NvWireTransportKind, NvWireUri,
    ReconnectConfig,
};

fn extract_join_ack_epoch(outbound: &[(SessionId, OutboundPacket)]) -> u32 {
    outbound
        .iter()
        .find_map(|(_, pkt)| match SyncFrame::decode(&pkt.payload, MAX_WIRE_BYTES) {
            Ok(SyncFrame {
                body: SyncBody::JoinAck { room_epoch, .. },
                ..
            }) => Some(room_epoch),
            _ => None,
        })
        .expect("JoinAck not found in outbound packets")
}

/// Policy whose `validate_record` on `slow_peer` pauses on a bounded gate until another room makes
/// progress. With a global registry lock this would time out; with per-room locks it completes!
struct BarrierPolicy {
    gate: Arc<BoundedGate>,
}

impl RoomPolicy for BarrierPolicy {
    fn validate_record(
        &self,
        principal: &PeerPrincipal,
        _doc: &SyncDoc,
        _record: &CrdtRecord,
        _people: &People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        if principal.peer_id == PeerId::new(100) {
            self.gate.signal_entered_and_wait_release();
        }
        Ok(())
    }
}

#[test]
fn per_room_locks_never_stall_unrelated_rooms() {
    let room_a = RoomId::of("locked-room-a");
    let room_b = RoomId::of("fast-room-b");
    let gate = Arc::new(BoundedGate::default());
    let _release_guard = GateReleaseGuard(Arc::clone(&gate));
    let registry = RoomRegistry::<BarrierPolicy>::with_rooms();

    registry
        .create_room(RoomConfig::new(room_a), BarrierPolicy { gate: Arc::clone(&gate) })
        .expect("create room a");
    registry
        .create_room(RoomConfig::new(room_b), BarrierPolicy { gate: Arc::clone(&gate) })
        .expect("create room b");

    let sid_a = SessionId::new(1).expect("sid");
    let join_a = SyncFrame::new(
        room_a,
        SyncBody::JoinRoom {
            last_seq: 0,
            room_epoch: 0,
            accept_less: false,
            peer_id: PeerId::new(100),
            role: PeerRole::CrdtPeer,
            version_vector: VersionVector::new(),
        },
    )
    .encode_bytes()
    .expect("join a");
    let mut out_a = Vec::new();
    registry
        .handle_sync_frame_bytes(sid_a, &join_a, 100, &mut out_a)
        .expect("join a");
    let room_a_epoch = extract_join_ack_epoch(&out_a);

    let mut doc_a = SyncDoc::new(PeerId::new(100));
    let rec_a = doc_a
        .set_lww(StateKey::of("k"), &"v".to_owned(), 110)
        .expect("lww");
    let delta_a = SyncFrame::new(
        room_a,
        SyncBody::SyncDelta {
            room_epoch: room_a_epoch,
            delta: NvCrdtDelta::new(
                PeerId::new(100),
                doc_a.version_vector().clone(),
                vec![rec_a],
            ),
        },
    )
    .encode_bytes()
    .expect("delta a");

    let reg_a = registry.clone();
    let handle_a = thread::spawn(move || {
        let mut out = Vec::new();
        reg_a
            .handle_sync_frame_bytes(sid_a, &delta_a, 120, &mut out)
            .expect("room a handled");
    });

    // Wait until Room A is actively holding Room A's mutex inside `RoomPolicy::validate_record`.
    gate.wait_entered();

    // While Room A is blocked inside its room lock, Room B must complete freely!
    let mut out_b = Vec::new();
    let mutated = registry
        .mutate_room_doc(
            room_b,
            |doc| Ok(vec![doc.set_lww(StateKey::of("ok"), &"fast".to_owned(), 200)?]),
            &mut out_b,
        )
        .expect("room b must not block on room a");
    assert_eq!(mutated, 1);
    assert_eq!(
        registry.with_room_doc(room_b, |d| d.read_lww_str(StateKey::of("ok")).map(str::to_owned)),
        Some(Some("fast".to_owned()))
    );

    gate.release();
    handle_a.join().expect("thread a");
}

#[test]
fn quadratic_dos_frame_rejected_without_starving_sibling_room() {
    let room_a = RoomId::of("dos-room-a");
    let room_b = RoomId::of("healthy-room-b");
    let registry = RoomRegistry::new();
    registry.create_default_room(RoomConfig::new(room_a).with_max_frame_work_units(8_192)).expect("create room a");
    registry.create_default_room(RoomConfig::new(room_b)).expect("create room b");

    let sid = SessionId::new(1).expect("sid");
    let peer = PeerId::new(1);
    let join = SyncFrame::new(
        room_a,
        SyncBody::JoinRoom {
            last_seq: 0,
            room_epoch: 0,
            accept_less: false,
            peer_id: peer,
            role: PeerRole::CrdtPeer,
            version_vector: VersionVector::new(),
        },
    )
    .encode_bytes()
    .expect("join");
    let mut out = Vec::new();
    registry
        .handle_sync_frame_bytes(sid, &join, 100, &mut out)
        .expect("join");
    let epoch = extract_join_ack_epoch(&out);

    let mut records = Vec::with_capacity(2_000);
    for seq in 1..=2_000u64 {
        records.push(CrdtRecord::Say(Say {
            op: OpId::new(peer, seq),
            on: false,
            answers: Vec::new(),
            about: vec![About {
                slot: nativeview_crdt::says::Slot {
                    namespace: 0,
                    entity: StateKey::of("doc.body").raw(),
                },
                ops: vec![IdSpan::new(OpId::new(PeerId::new(77), 1), 2_000)],
                chars: Vec::new(),
            }],
        }));
    }
    let mut vv = VersionVector::new();
    vv.observe(OpId::new(peer, 2_000));
    let evil = SyncFrame::new(
        room_a,
        SyncBody::SyncDelta {
            room_epoch: epoch,
            delta: NvCrdtDelta::new(peer, vv, records),
        },
    )
    .encode_bytes()
    .expect("encode evil");

    out.clear();
    let err = registry
        .handle_sync_frame_bytes(sid, &evil, 200, &mut out)
        .expect_err("evil frame rejected");
    assert!(matches!(
        err,
        SyncServerError::Sync(SyncError::FrameWorkBudgetExceeded { .. })
    ));

    // Sibling room remains healthy.
    let mut out_b = Vec::new();
    let count = registry
        .mutate_room_doc(
            room_b,
            |doc| Ok(vec![doc.set_lww(StateKey::of("status"), &"ok".to_owned(), 210)?]),
            &mut out_b,
        )
        .expect("room b ok");
    assert_eq!(count, 1);
}

struct FormAuthPolicy {
    allowed_id: PersonId,
    forbidden_key: StateKey,
}

impl RoomPolicy for FormAuthPolicy {
    fn authorize(
        &self,
        _room_id: RoomId,
        person: &Person,
        _peer_id: PeerId,
        requested: PeerRole,
    ) -> Result<PeerRole, SyncRejectReason> {
        if person.id() == &self.allowed_id {
            Ok(requested)
        } else {
            Err(SyncRejectReason::Unauthorized)
        }
    }

    fn validate_record(
        &self,
        _principal: &PeerPrincipal,
        _doc: &SyncDoc,
        record: &CrdtRecord,
        _people: &People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        if let CrdtRecord::LwwSet { entity_id, .. } = record
            && *entity_id == self.forbidden_key.raw()
        {
            return Err((SyncRejectReason::Unauthorized, "restricted slot"));
        }
        Ok(())
    }
}

#[test]
fn mutate_room_doc_as_enforces_policy_attributes_person_and_reuses_peer() {
    let room_id = RoomId::of("form-auth-room");
    let alice_id = PersonId::new("alice").expect("id");
    let alice = Person::new("alice", "Alice").expect("alice");
    let bob = Person::new("bob", "Bob").expect("bob");
    let allowed_key = StateKey::of("form.title");
    let forbidden_key = StateKey::of("admin.secret");

    let registry = RoomRegistry::<FormAuthPolicy>::with_rooms();
    registry
        .create_room(
            RoomConfig::new(room_id),
            FormAuthPolicy {
                allowed_id: alice_id,
                forbidden_key,
            },
        )
        .expect("create room");

    // 1. Unauthorized user (Bob) is rejected by RoomPolicy::authorize.
    let mut out = Vec::new();
    let err = registry
        .mutate_room_doc_as(
            room_id,
            &bob,
            1_000,
            |doc| Ok(vec![doc.set_lww(allowed_key, &"hack".to_owned(), 1_000)?]),
            &mut out,
        )
        .expect_err("bob must be denied");
    assert!(matches!(
        err,
        SyncServerError::Sync(SyncError::Unauthorized(SyncRejectReason::Unauthorized))
    ));
    assert_eq!(
        registry.with_room_doc(room_id, |d| d.read_lww_str(allowed_key).map(str::to_owned)),
        Some(None)
    );

    // 2. Authorized user (Alice) attempting a forbidden slot has that record refused.
    out.clear();
    let accepted = registry
        .mutate_room_doc_as(
            room_id,
            &alice,
            1_010,
            |doc| {
                Ok(vec![
                    doc.set_lww(allowed_key, &"From Alice".to_owned(), 1_010)?,
                    doc.set_lww(forbidden_key, &"denied".to_owned(), 1_011)?,
                ])
            },
            &mut out,
        )
        .expect("alice admitted");
    assert_eq!(accepted, 1);
    assert_eq!(
        registry.with_room_doc(room_id, |d| d.read_lww_str(allowed_key).map(str::to_owned)),
        Some(Some("From Alice".to_owned()))
    );
    assert_eq!(
        registry.with_room_doc(room_id, |d| d.read_lww_str(forbidden_key).map(str::to_owned)),
        Some(None)
    );

    // 3. Repeated form submissions by Alice reuse the exact same deterministic hosted PeerId.
    let peers_after_first = registry
        .with_room_doc(room_id, |d| d.version_vector().len())
        .expect("doc");
    let accepted2 = registry
        .mutate_room_doc_as(
            room_id,
            &alice,
            1_020,
            |doc| Ok(vec![doc.set_lww(allowed_key, &"Updated by Alice".to_owned(), 1_020)?]),
            &mut out,
        )
        .expect("alice second submit");
    assert_eq!(accepted2, 1);
    let peers_after_second = registry
        .with_room_doc(room_id, |d| d.version_vector().len())
        .expect("doc");
    assert_eq!(
        peers_after_first, peers_after_second,
        "repeated form actions by the same person must reuse one hosted PeerId"
    );
    assert_eq!(
        registry.with_room_doc(room_id, |d| d.read_lww_str(allowed_key).map(str::to_owned)),
        Some(Some("Updated by Alice".to_owned()))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn idle_joining_peer_receives_all_paced_snapshot_chunks_over_sync_wire_server() {
    let room_id = RoomId::of("paced-idle-wire-peer");
    let any = "127.0.0.1:0".parse().expect("addr");
    let wire_cfg = NvWireServerConfig::new(any, any, "paced-token");
    let wire = Arc::new(NvWireServer::bind_async(wire_cfg).await.expect("bind"));

    let registry = RoomRegistry::new();
    registry
        .create_default_room(
            RoomConfig::new(room_id)
                .with_snapshot_chunk_bytes(256)
                .with_max_snapshot_bytes(32 * 1024 * 1024),
        )
        .expect("create room");
    let mut out = Vec::new();
    for i in 0..80u32 {
        let key = StateKey::of(&format!("k.{i}"));
        let val = format!("v-{i:03}-{}", "y".repeat(200));
        registry
            .mutate_room_doc(
                room_id,
                |doc| Ok(vec![doc.set_lww(key, &val, 1_000 + u64::from(i))?]),
                &mut out,
            )
            .expect("seed");
    }

    let _sync_server = SyncWireServer::attach(
        Arc::clone(&wire),
        registry.clone(),
        None,
        SyncWireServerConfig::default(),
    )
    .expect("attach");

    let uri = NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: Some(wire.quic_addr().port()),
        wss_port: None,
        token: "paced-token".to_owned(),
        cert_sha256: Some(wire.cert_sha256()),
        transport: NvWireTransportKind::Quic,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };
    let client_cfg =
        NvWireClientConfig::new("paced-token", "test").with_cert_sha256(wire.cert_sha256());
    let handle = RoomHandle::from_client(SyncClient::with_peer_id(room_id, PeerId::new(42)));
    let mut transport = WireSyncTransport::connect_sync(
        handle.clone(),
        uri,
        client_cfg,
        ReconnectConfig::default(),
        None,
    )
    .expect("connect");

    // Client stays completely idle (no manual registry drains, no writes): the real
    // `SyncWireServer` periodic tick loop must proactively drain all >32 paced snapshot chunks.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut now = 2_000u64;
    let received = loop {
        transport.pump(now).expect("pump");
        if handle
            .with_doc(|doc| {
                doc.read_lww_str(StateKey::of("k.79"))
                    .is_some_and(|v| v.starts_with("v-079-"))
            })
        {
            break true;
        }
        if Instant::now() >= deadline {
            break false;
        }
        now += 20;
        tokio::time::sleep(Duration::from_millis(15)).await;
    };
    assert!(
        received,
        "idle joining peer must receive all >32 paced snapshot chunks via SyncWireServer tick loop"
    );
}

/// Bounded failure-aware synchronization gate (`Condvar::wait_timeout` + RAII drop release)
/// so a worker panic fails fast instead of hanging indefinitely on an unbounded `Barrier`.
#[derive(Default)]
struct BoundedGate {
    state: std::sync::Mutex<(bool, bool)>, // (entered, released)
    cv: std::sync::Condvar,
}

impl BoundedGate {
    fn signal_entered_and_wait_release(&self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.0 = true;
        self.cv.notify_all();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !st.1 {
            let rem = deadline.saturating_duration_since(Instant::now());
            assert!(!rem.is_zero(), "timed out waiting for gate release");
            st = self.cv.wait_timeout(st, rem).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    fn wait_entered(&self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let deadline = Instant::now() + Duration::from_secs(5);
        while !st.0 {
            let rem = deadline.saturating_duration_since(Instant::now());
            assert!(!rem.is_zero(), "timed out waiting for worker to enter gate");
            st = self.cv.wait_timeout(st, rem).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    fn release(&self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.1 = true;
        self.cv.notify_all();
    }
}

struct GateReleaseGuard(Arc<BoundedGate>);
impl Drop for GateReleaseGuard {
    fn drop(&mut self) {
        self.0.release();
    }
}

/// Policy pausing `authorize` on the `pause_on_nth` (1-indexed) join of `(pause_room, pause_peer)`
/// to deterministically interleave route publication and deferred old-room cleanup.
struct MigrationBarrierPolicy {
    pause_room: RoomId,
    pause_peer: PeerId,
    pause_on_nth: usize,
    hits: std::sync::atomic::AtomicUsize,
    gate: Arc<BoundedGate>,
}

impl MigrationBarrierPolicy {
    fn pausing(room: RoomId, peer: PeerId, nth: usize, gate: Arc<BoundedGate>) -> Self {
        Self {
            pause_room: room,
            pause_peer: peer,
            pause_on_nth: nth,
            hits: std::sync::atomic::AtomicUsize::new(0),
            gate,
        }
    }

    fn passthrough() -> Self {
        Self::pausing(RoomId::of("_"), PeerId::new(0), 0, Arc::new(BoundedGate::default()))
    }
}

impl RoomPolicy for MigrationBarrierPolicy {
    fn authorize(
        &self,
        room_id: RoomId,
        _person: &Person,
        peer_id: PeerId,
        requested: PeerRole,
    ) -> Result<PeerRole, SyncRejectReason> {
        if self.pause_on_nth > 0 && room_id == self.pause_room && peer_id == self.pause_peer {
            let n = self.hits.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
            if n == self.pause_on_nth {
                self.gate.signal_entered_and_wait_release();
            }
        }
        Ok(requested)
    }
}

fn wait_until_bounded(what: &str, mut cond: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !cond() {
        assert!(Instant::now() < deadline, "timed out waiting for: {what}");
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn rapid_a_to_b_to_a_and_a_to_b_to_c_migrations_preserve_exact_single_room_membership() {
    let (room_a, room_b, room_c) = (RoomId::of("mig-a"), RoomId::of("mig-b"), RoomId::of("mig-c"));
    let (sid, peer) = (SessionId::new(77).expect("sid"), PeerId::new(77));
    let (blk_sid, blk_peer) = (SessionId::new(78).expect("blk"), PeerId::new(78));
    let join_bytes = |rid: RoomId, p: PeerId| {
        SyncFrame::new(
            rid,
            SyncBody::JoinRoom {
                last_seq: 0, room_epoch: 0, accept_less: false, peer_id: p,
                role: PeerRole::CrdtPeer, version_vector: VersionVector::new(),
            },
        )
        .encode_bytes()
        .expect("encode join")
    };

    // 1. Deterministic `A -> B -> A` race with bounded failure-aware gate.
    {
        let gate_a = Arc::new(BoundedGate::default());
        let _guard_a = GateReleaseGuard(Arc::clone(&gate_a));
        let registry: RoomRegistry<MigrationBarrierPolicy> = RoomRegistry::with_rooms();
        registry.create_room(RoomConfig::new(room_a), MigrationBarrierPolicy::pausing(room_a, peer, 2, Arc::clone(&gate_a))).expect("room a");
        registry.create_room(RoomConfig::new(room_b), MigrationBarrierPolicy::passthrough()).expect("room b");

        registry.handle_sync_frame_bytes(sid, &join_bytes(room_a, peer), 1_000, &mut Vec::new()).expect("join A");
        let (reg_ba, ja) = (registry.clone(), join_bytes(room_a, peer));
        let t_ba = thread::spawn(move || reg_ba.handle_sync_frame_bytes(sid, &ja, 1_020, &mut Vec::new()));
        gate_a.wait_entered();

        let (reg_ab, jb) = (registry.clone(), join_bytes(room_b, peer));
        let t_ab = thread::spawn(move || reg_ab.handle_sync_frame_bytes(sid, &jb, 1_010, &mut Vec::new()));
        wait_until_bounded("A->B enters room B", || registry.room_peer_count(room_b) > 0);
        gate_a.release();
        assert!(t_ba.join().expect("ba").is_ok());
        assert!(t_ab.join().expect("ab").is_ok());
        assert_eq!(registry.room_peer_count(room_a), 1, "successor membership in A must survive");
        assert_eq!(registry.room_peer_count(room_b), 0, "stale membership in B must be evicted");
    }

    // 2. Deterministic `A -> B -> C` race with bounded failure-aware gate.
    {
        let gate_a = Arc::new(BoundedGate::default());
        let _guard_a = GateReleaseGuard(Arc::clone(&gate_a));
        let registry: RoomRegistry<MigrationBarrierPolicy> = RoomRegistry::with_rooms();
        registry.create_room(RoomConfig::new(room_a), MigrationBarrierPolicy::pausing(room_a, blk_peer, 1, Arc::clone(&gate_a))).expect("room a");
        registry.create_room(RoomConfig::new(room_b), MigrationBarrierPolicy::passthrough()).expect("room b");
        registry.create_room(RoomConfig::new(room_c), MigrationBarrierPolicy::passthrough()).expect("room c");

        registry.handle_sync_frame_bytes(sid, &join_bytes(room_a, peer), 2_000, &mut Vec::new()).expect("join A");
        let (reg_blk, j_blk) = (registry.clone(), join_bytes(room_a, blk_peer));
        let t_blk = thread::spawn(move || reg_blk.handle_sync_frame_bytes(blk_sid, &j_blk, 2_010, &mut Vec::new()));
        gate_a.wait_entered();

        let (reg_ab, jb) = (registry.clone(), join_bytes(room_b, peer));
        let t_ab = thread::spawn(move || reg_ab.handle_sync_frame_bytes(sid, &jb, 2_020, &mut Vec::new()));
        wait_until_bounded("A->B enters room B", || registry.room_peer_count(room_b) > 0);
        registry.handle_sync_frame_bytes(sid, &join_bytes(room_c, peer), 2_030, &mut Vec::new()).expect("B->C");
        assert_eq!((registry.room_peer_count(room_b), registry.room_peer_count(room_c)), (0, 1));

        gate_a.release();
        assert!(t_blk.join().expect("blk").is_ok());
        assert!(t_ab.join().expect("ab").is_ok());
        assert_eq!(registry.room_peer_count(room_a), 1, "only blk_peer must remain in A");
        assert_eq!((registry.room_peer_count(room_b), registry.room_peer_count(room_c)), (0, 1));
    }
}
