//! Collaborative text in rooms: merging, refusals, offline edits, late joiners, and undo.

use nativeview_sync::text::{
    AnchorBias, MarkExpand, MarkKind, TextBody, TextChange, TextHistory, TextOp, TextUndo,
};
use nativeview_sync::{
    AuthorityMode, CrdtRecord, CrdtValue, MemorySyncHub, NetworkFaults, PeerId, PeerPrincipal,
    PeerRole, RoomConfig, RoomPolicy, SessionId, StateKey, SyncClient, SyncError, SyncRejectReason,
    TextCommand, TextUpdate,
};

mod common;

use common::{BODY, Desk, ROOM};

const BOLD: MarkKind = MarkKind::new(1, MarkExpand::After);

/// Refuses text with a `#`, deletes that touch the character `!`-owner peer 9, marks of kind 7,
/// and everything from read-only peers.
struct House;

impl RoomPolicy for House {
    fn validate_record(
        &self,
        principal: &PeerPrincipal,
        record: &CrdtRecord,
        _people: &nativeview_sync::People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        if principal.role == PeerRole::ReadOnly {
            return Err((SyncRejectReason::Unauthorized, "read only"));
        }
        let CrdtRecord::Text { op, .. } = record else {
            return Ok(());
        };
        let refused = match op {
            TextOp::Insert {
                body: TextBody::Text(text),
                ..
            } => text.contains('#'),
            TextOp::Insert { .. } => false,
            TextOp::Delete { spans, .. } => spans.iter().any(|s| s.id.peer == PeerId::new(9)),
            TextOp::Mark { kind, .. } => *kind == 7,
            // Text comes in here as well, letting a delete count again is a delete, and only the
            // peers 1 to 4 may bring back what someone else deleted.
            TextOp::TakeBack {
                taken,
                targets,
                chars,
                fill,
                ..
            } => {
                let me = principal.peer_id;
                fill.iter().any(|f| f.text.contains('#'))
                    || (!taken && chars.iter().any(|s| s.id.peer == PeerId::new(9)))
                    || (targets.iter().any(|t| t.id.peer != me) && me == PeerId::new(9))
            }
        };
        if refused {
            Err((SyncRejectReason::ConflictRejected, "house rule"))
        } else {
            Ok(())
        }
    }
}

fn desk(seed: u64) -> Desk<House> {
    Desk::with_policy(House, seed)
}

/// What has to hold in every room.
trait Checks {
    /// Sixty edits must stay sixty edits: nothing is queued, kept, or sent over and over.
    fn assert_bounded(&self, sids: &[SessionId]);
    /// Everyone has what the room has.
    fn assert_same(&self, sids: &[SessionId]);
}

impl Checks for Desk<House> {
    fn assert_bounded(&self, sids: &[SessionId]) {
        let docs = sids
            .iter()
            .map(|&sid| self.hub.client(sid).expect("client").doc())
            .chain([self.hub.room().doc()]);
        for doc in docs {
            if let Some(text) = doc.read_text(BODY) {
                assert!(text.waiting_ops() <= 200, "{} wait", text.waiting_ops());
                assert!(text.run_count() <= 600, "{} runs", text.run_count());
            }
            let records = doc.delta_since(&Default::default()).records.len();
            assert!(records <= 1_000, "{records} records describe the document");
        }
        for &sid in sids {
            let unacked = self.hub.client(sid).expect("client").pending_ack_count();
            assert!(unacked <= 200, "{unacked} records without a verdict");
            let queued = self.hub.room().peer_outbox_len(sid);
            assert!(queued <= 256, "{queued} deltas queued");
        }
    }

    fn assert_same(&self, sids: &[SessionId]) {
        let room = self.hub.room().doc();
        for &sid in sids {
            let client = self.hub.client(sid).expect("client");
            if self.text(sid) != self.room_text() {
                let mine = client.doc().read_text(BODY);
                eprintln!("waiting {:?}", mine.map(|t| t.waiting_ops()));
                for span in room
                    .read_text(BODY)
                    .into_iter()
                    .flat_map(|t| t.visible_spans())
                {
                    let seen = mine.is_some_and(|t| t.visible_spans().any(|s| s.contains(span.id)));
                    if !seen {
                        eprintln!(
                            "not visible {span:?}, known {:?}",
                            mine.map(|t| t.contains_id(span.id))
                        );
                    }
                }
            }
            assert_eq!(
                self.text(sid),
                self.room_text(),
                "peer {} is {:?} at {:?}, room at {:?}",
                client.peer_id(),
                client.status(),
                client.doc().version_vector(),
                room.version_vector()
            );
            assert_eq!(client.doc().canonical_digest(), room.canonical_digest());
            assert_eq!(client.pending_ack_count(), 0);
            if let Some(text) = client.doc().read_text(BODY) {
                text.check_invariants();
                assert_eq!(
                    text.waiting_ops(),
                    0,
                    "peer {} waits: {:?}",
                    client.peer_id(),
                    text
                );
            }
        }
    }
}

#[test]
fn two_people_type_at_the_same_time() {
    let mut desk = desk(1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.insert(a, 0, "Hello world");
    desk.pump();
    assert_eq!(desk.text(b), "Hello world");
    desk.insert(a, 5, ",");
    desk.insert(b, 11, "!");
    desk.pump();
    assert_eq!(desk.text(a), "Hello, world!");
    desk.assert_same(&[a, b]);
}

#[test]
fn a_late_joiner_gets_text_formatting_and_history_in_few_records() {
    let mut desk = desk(1);
    let a = desk.join(1);
    for (i, c) in "typed one by one".chars().enumerate() {
        desk.insert(a, i, c.encode_utf8(&mut [0; 4]));
        desk.pump();
    }
    desk.edit(
        a,
        &TextCommand::Mark {
            range: 0..5,
            kind: BOLD,
            value: Some(CrdtValue::Bool(true)),
        },
    );
    desk.edit(a, &TextCommand::Delete(5..9));
    desk.pump();
    let b = desk.join(2);
    assert_eq!(desk.text(b), "typed by one");
    desk.assert_same(&[a, b]);
    let delta = desk.hub.room().doc().delta_since(&Default::default());
    assert!(delta.records.len() <= 6, "{} records", delta.records.len());
}

#[test]
fn refused_typing_disappears_and_later_typing_stays() {
    let mut desk = desk(1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.insert(a, 0, "good ");
    desk.pump();
    // Three frames under way at once: the author types on before the refusal arrives.
    for (at, text) in [(5, "b#d "), (9, "fine"), (13, " end")] {
        desk.insert(a, at, text);
        desk.client(a).flush_local_deltas();
    }
    assert_eq!(desk.text(a), "good b#d fine end");
    desk.pump();
    assert_eq!(desk.text(a), "good fine end");
    desk.assert_same(&[a, b]);
    let client = desk.client(a);
    assert_eq!(
        client.last_rejected_for_key(BODY),
        Some(SyncRejectReason::ConflictRejected)
    );
    assert_eq!(client.rejections().len(), 1);

    // Everybody can go on right where the refused text was, and newcomers agree.
    desk.insert(b, 5, "very ");
    desk.insert(a, 5, "really ");
    desk.pump();
    let c = desk.join(3);
    desk.assert_same(&[a, b, c]);
    assert!(desk.text(c).contains("very ") && desk.text(c).contains("really "));
}

#[test]
fn a_refused_delete_brings_the_text_back_with_its_formatting() {
    let mut desk = desk(1);
    let (a, owner) = (desk.join(1), desk.join(9));
    desk.insert(owner, 0, "do not touch");
    desk.edit(
        owner,
        &TextCommand::Mark {
            range: 3..6,
            kind: BOLD,
            value: Some(CrdtValue::Bool(true)),
        },
    );
    desk.pump();
    desk.edit(a, &TextCommand::Delete(0..7));
    desk.client(a).flush_local_deltas();
    desk.insert(a, 0, "please ");
    assert_eq!(desk.text(a), "please touch");
    desk.pump();
    // The typing lands where it was typed: in front of the text that came back.
    assert_eq!(desk.text(a), "please do not touch");
    desk.assert_same(&[a, owner]);
}

#[test]
fn a_refused_mark_disappears() {
    let mut desk = desk(1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.insert(a, 0, "text");
    desk.edit(
        a,
        &TextCommand::Mark {
            range: 0..4,
            kind: MarkKind::new(7, MarkExpand::Both),
            value: Some(CrdtValue::U32(1)),
        },
    );
    desk.pump();
    let client = desk.client(a);
    let text = client.doc().read_text(BODY).expect("text");
    assert_eq!(text.mark_spans(), []);
    assert_eq!(text.marks().count(), 0);
    desk.assert_same(&[a, b]);
}

#[test]
fn a_peer_without_write_permission_changes_nothing_anywhere() {
    for mode in [AuthorityMode::CrdtPeer, AuthorityMode::ServerValidated] {
        let config = RoomConfig::new(ROOM).with_authority_mode(mode);
        let mut desk = Desk {
            hub: MemorySyncHub::with_policy(config, House, 3),
            now: 1_000,
        };
        let (a, reader) = (desk.join(1), desk.join_as(2, PeerRole::ReadOnly));
        desk.insert(a, 0, "contents");
        desk.pump();
        let runs = |desk: &Desk<House>| {
            let doc = desk.hub.room().doc();
            let runs = doc.read_text(BODY).map(|t| t.run_count());
            (runs, doc.slot_count(), doc.canonical_digest())
        };
        let before = runs(&desk);
        for i in 0..50 {
            desk.insert(reader, i, "x");
            desk.client(reader).flush_local_deltas();
        }
        desk.edit(reader, &TextCommand::Delete(0..desk.text(reader).len()));
        desk.now += 1;
        let now = desk.now;
        desk.client(reader)
            .edit_text(
                StateKey::of("other"),
                &TextCommand::Insert { at: 0, text: "new" },
                now,
            )
            .expect("edit");
        desk.pump();
        assert_eq!(runs(&desk), before);
        assert_eq!(desk.text(reader), "contents");
        desk.assert_same(&[a, reader]);
        let placeholders = |sid| {
            let doc = desk.hub.client(sid).expect("client").doc();
            doc.read_text(BODY).map(|t| t.refused_spans().count())
        };
        assert_eq!(placeholders(a), Some(0));
        assert_eq!(placeholders(reader), Some(0));

        // The writer's next edit still arrives, and the numbers stay exact.
        desk.insert(a, 8, "!");
        desk.pump();
        assert_eq!(desk.text(reader), "contents!");
    }
}

#[test]
fn a_long_offline_session_merges_as_few_records() {
    let mut desk = desk(1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.insert(a, 0, "start end");
    desk.pump();
    desk.hub.partition(a);
    desk.client(a).on_transport_lost();
    for i in 0..500 {
        desk.insert(a, 6 + i, "a");
        desk.insert(b, desk.text(b).len(), "b");
        desk.pump();
    }
    for _ in 0..100 {
        let at = desk.text(a).len() - 4;
        desk.edit(a, &TextCommand::Delete(at..at + 1));
    }
    assert_eq!(desk.client(a).pending_ack_count(), 2);
    desk.hub.heal(a);
    desk.pump();
    desk.assert_same(&[a, b]);
    let text = desk.text(a);
    assert_eq!(text.matches('a').count(), 401);
    assert_eq!(text.matches('b').count(), 500);
}

#[test]
fn an_offline_refusal_takes_back_the_whole_record_and_nothing_else() {
    let mut desk = desk(1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.insert(a, 0, "kept");
    desk.pump();
    desk.hub.partition(a);
    desk.client(a).on_transport_lost();
    for (i, c) in "b#d".chars().enumerate() {
        desk.insert(a, 4 + i, c.encode_utf8(&mut [0; 4]));
    }
    desk.insert(a, 0, "also ");
    desk.insert(b, 4, ", too");
    desk.pump();
    desk.hub.heal(a);
    desk.pump();
    assert_eq!(desk.text(a), "also kept, too");
    desk.assert_same(&[a, b]);
}

#[test]
fn a_refused_delete_does_not_bring_back_text_nobody_else_has() {
    let mut desk = desk(1);
    let (a, owner) = (desk.join(1), desk.join(9));
    desk.insert(owner, 0, "protected");
    desk.pump();
    desk.hub.partition(a);
    desk.client(a).on_transport_lost();
    desk.insert(a, 9, " draft");
    desk.edit(a, &TextCommand::Delete(0..15));
    desk.insert(a, 0, "note ");
    let catch_up = {
        let ack = nativeview_sync::SyncBody::JoinAck {
            role: nativeview_sync::PeerRole::CrdtPeer,
            authority_mode: AuthorityMode::CrdtPeer,
            presence_hz: 30,
            max_presence_bytes: 256,
            room_epoch: 1,
            seen: 0,
            acked: 0,
            behind: Vec::new(),
            takes_over: false,
        };
        let client = desk.client(a);
        client
            .handle_sync_frame(nativeview_sync::SyncFrame::new(ROOM, ack), 0)
            .expect("ack");
        format!("{:?}", client.pop_sync_outbound())
    };
    assert!(catch_up.contains("note "));
    assert!(!catch_up.contains("draft"), "unsent text stays private");
    desk.hub.heal(a);
    desk.pump();
    assert_eq!(desk.text(a), "note protected");
    desk.assert_same(&[a, owner]);
}

#[test]
fn changes_are_reported_as_ranges() {
    let mut desk = desk(1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.insert(a, 0, "one three");
    desk.pump();
    let slot = |desk: &Desk<House>| {
        let doc = desk.hub.client(b).expect("client").doc();
        doc.slot_for_key(BODY).expect("slot")
    };
    let at = slot(&desk);
    let mut seen = desk.client(b).doc().text_revision(at);
    let mut out = Vec::new();
    let poll = |desk: &Desk<House>, seen: &mut _, out: &mut Vec<_>| {
        out.clear();
        let doc = desk.hub.client(b).expect("client").doc();
        doc.text_changes_since(slot(desk), seen, out)
    };
    assert_eq!(poll(&desk, &mut seen, &mut out), TextUpdate::Unchanged);

    desk.insert(a, 4, "two ");
    desk.pump();
    desk.insert(b, 0, "> ");
    assert_eq!(poll(&desk, &mut seen, &mut out), TextUpdate::Changed);
    let splice = |at, inserted| TextChange::Splice {
        at,
        removed: 0,
        inserted,
    };
    let seen_changes: Vec<_> = out.iter().map(|c| (c.change, c.local)).collect();
    assert_eq!(seen_changes, [(splice(4, 4), false), (splice(0, 2), true)]);

    // Nobody looked for a long time.
    for i in 0..300 {
        desk.insert(a, 0, "x");
        if i % 50 == 0 {
            desk.pump();
        }
        desk.client(a).flush_local_deltas();
    }
    desk.pump();
    assert_eq!(poll(&desk, &mut seen, &mut out), TextUpdate::Reset);
    assert_eq!(poll(&desk, &mut seen, &mut out), TextUpdate::Unchanged);
}

#[test]
fn undo_in_a_room_reverts_only_own_edits() {
    let mut desk = desk(1);
    let (a, b) = (desk.join(1), desk.join(2));
    let mut history: TextHistory = TextHistory::new();
    let edit = |desk: &mut Desk<House>, history: &mut TextHistory, command: &TextCommand<'_>| {
        let edit = desk.edit_op(a, command);
        history.record(edit.map(|e| e.entry(())), false);
        desk.pump();
    };
    edit(
        &mut desk,
        &mut history,
        &TextCommand::Insert {
            at: 0,
            text: "alpha beta",
        },
    );
    desk.insert(b, 6, "and ");
    desk.pump();
    edit(&mut desk, &mut history, &TextCommand::Delete(0..14));
    assert_eq!(desk.room_text(), "");
    let undo = |desk: &mut Desk<House>, history: &mut TextHistory| {
        let acted = history.undo(|((), undo)| {
            let edit = desk.edit_op(a, &TextCommand::Revert(undo));
            Ok::<_, SyncError>(edit.map(|e| e.entry(())))
        });
        assert_eq!(acted, Ok(true));
        desk.pump();
    };
    undo(&mut desk, &mut history);
    assert_eq!(desk.text(b), "alpha and beta");
    undo(&mut desk, &mut history);
    // "and " is B's: A's delete of it was taken back, and undoing A's typing leaves it.
    assert_eq!(desk.text(b), "and ");
    desk.assert_same(&[a, b]);
}

#[test]
fn anchors_point_to_the_same_place_for_everyone() {
    let mut desk = desk(1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.insert(a, 0, "one two");
    desk.pump();
    let caret = desk
        .client(a)
        .doc()
        .text_anchor(BODY, 4, AnchorBias::Right)
        .expect("anchor");
    desk.insert(b, 0, "zero ");
    desk.pump();
    for sid in [a, b] {
        let at = desk.client(sid).doc().resolve_text_anchor(BODY, &caret);
        assert_eq!(at.map(|p| (p.offset, p.gone)), Some((9, false)));
    }
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 20) as usize) % bound.max(1)
    }
}

/// Prints the seed when the test using it panics.
struct SeedGuard(u64);

impl Drop for SeedGuard {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("replay with NV_TEXT_SEED={}", self.0);
        }
    }
}

fn random_room(seed: u64) {
    let _guard = SeedGuard(seed);
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut desk = desk(seed);
    let count = 2 + rng.below(3) as u64;
    let mut sids: Vec<SessionId> = (1..=count).map(|p| desk.join(p)).collect();
    sids.push(desk.join(9));
    let reader = desk.join_as(20, PeerRole::ReadOnly);
    sids.push(reader);
    let faults = NetworkFaults {
        drop_sync_percent: 15,
        duplicate_sync_percent: 15,
        reorder_sync: true,
        drop_datagram_percent: 0,
    };
    desk.hub.set_faults(faults);
    let mut offline: Option<SessionId> = None;
    let mut undos: Vec<(SessionId, TextUndo)> = Vec::new();
    for _ in 0..60 {
        let sid = sids[rng.below(sids.len())];
        let text = desk.text(sid);
        let boundary = |rng: &mut Rng| {
            let mut at = rng.below(text.len() + 1);
            while !text.is_char_boundary(at) {
                at -= 1;
            }
            at
        };
        let (x, y) = (boundary(&mut rng), boundary(&mut rng));
        let range = x.min(y)..x.max(y);
        let made = match rng.below(13) {
            0..=6 => {
                let piece = ["a", "word ", "ß", "👩‍👩‍👧", "אב", "#", "x"][rng.below(7)];
                desk.edit(sid, &TextCommand::Insert { at: x, text: piece })
            }
            7 | 8 if !range.is_empty() => desk.edit(sid, &TextCommand::Delete(range)),
            9 if !range.is_empty() => {
                let kind = [BOLD, MarkKind::new(7, MarkExpand::Both)][rng.below(2)];
                let value = (rng.below(3) > 0).then_some(CrdtValue::Bool(true));
                desk.edit(sid, &TextCommand::Mark { range, kind, value })
            }
            10 if !undos.is_empty() => {
                let (sid, undo) = undos.swap_remove(rng.below(undos.len()));
                // What comes back can be undone again, in any order and long after others went on.
                desk.edit(sid, &TextCommand::Revert(&undo))
            }
            11 => {
                // The room knows more than a client that joined after the delete.
                let doc = match rng.below(2) {
                    0 => desk.hub.room().doc(),
                    _ => desk.hub.client(sid).expect("client").doc(),
                };
                let deletions = doc.read_text(BODY).map(|t| t.deletions());
                let deletions = deletions.unwrap_or_default();
                match deletions.get(rng.below(deletions.len())) {
                    Some(d) => desk.edit(sid, &TextCommand::Restore(&d.chars)),
                    None => None,
                }
            }
            _ => None,
        };
        undos.extend(made.into_iter().map(|undo| (sid, undo)));
        if rng.below(3) == 0 {
            desk.client(sid).flush_local_deltas();
        }
        match (rng.below(12), offline) {
            (0, None) => {
                desk.hub.partition(sid);
                desk.client(sid).on_transport_lost();
                offline = Some(sid);
            }
            (1, Some(gone)) => {
                desk.hub.heal(gone);
                offline = None;
            }
            _ => {}
        }
        if rng.below(3) == 0 {
            desk.now += 1;
            let now = desk.now;
            desk.hub
                .pump_until_idle(now, 1 + rng.below(3))
                .expect("pump");
        }
        if rng.below(10) == 0 {
            desk.hub.trigger_anti_entropy();
        }
        // Somebody starts again without the local state and types before the room answers.
        if rng.below(40) == 0 && offline != Some(sid) {
            // Not while something of theirs is lost on the way: nobody else could bring it.
            desk.client(sid).on_reconnect();
            desk.hub.set_faults(NetworkFaults::default());
            desk.pump();
            desk.hub.set_faults(faults);
            let old = desk.hub.disconnect_client(sid, desk.now).expect("known");
            let peer = PeerId::new(1_000 + desk.now);
            let mut fresh = SyncClient::with_peer_id(ROOM, peer).with_role(old.role());
            for text in ["fresh ", "b"] {
                let typed = TextCommand::Insert { at: 0, text };
                fresh.edit_text(BODY, &typed, desk.now).expect("edit");
            }
            let first = TextCommand::Delete(0..1);
            fresh.edit_text(BODY, &first, desk.now).expect("edit");
            let new = desk.hub.add_client(fresh);
            sids.iter_mut()
                .filter(|s| **s == sid)
                .for_each(|s| *s = new);
            undos.retain(|(s, _)| *s != sid);
        }
        desk.assert_bounded(&sids);
    }
    desk.hub.set_faults(NetworkFaults::default());
    if let Some(gone) = offline {
        desk.hub.heal(gone);
    }
    for &sid in &sids {
        // A join that got lost is repeated by the transport.
        desk.client(sid).on_reconnect();
    }
    for _ in 0..8 {
        desk.pump();
        desk.assert_bounded(&sids);
        desk.hub.trigger_anti_entropy();
    }
    desk.pump();
    desk.assert_same(&sids);
    let text = desk.room_text();
    assert!(!text.contains('#'));
    let room = desk.hub.room().doc();
    if let Some(text) = room.read_text(BODY) {
        assert!(text.visible_spans().all(|s| s.id.peer != PeerId::new(20)));
        assert_eq!(text.waiting_ops(), 0);
        assert!(
            text.marks()
                .all(|m| m.kind != 7 && m.op.peer != PeerId::new(20))
        );
    }
}

#[test]
fn random_rooms_converge_with_loss_reordering_offline_peers_and_refusals() {
    // One seed, or a range such as `1000-1999`.
    let seeds = std::env::var("NV_TEXT_SEED").unwrap_or_else(|_| "1-150".into());
    let (first, last) = seeds.split_once('-').unwrap_or((&seeds, &seeds));
    let number = |s: &str| {
        s.parse::<u64>()
            .expect("NV_TEXT_SEED is a number or a range")
    };
    for seed in number(first)..=number(last) {
        random_room(seed);
    }
}

/// Regression: a placeholder whose own parent got lost was created again without end.
#[test]
fn text_after_refused_text_after_lost_text_waits_once() {
    let mut desk = desk(1);
    let (a, b) = (desk.join(1), desk.join(2));
    let mut frames = Vec::new();
    // Each piece hangs below the one before it.
    for (at, text) in [(0, "x"), (1, "#"), (2, "ok")] {
        desk.insert(a, at, text);
        frames.push(desk.client(a).pop_sync_outbound().expect("frame"));
    }
    let lost = frames.remove(0);
    let now = desk.now;
    for frame in frames {
        desk.hub
            .room_mut()
            .handle_sync_frame(a, frame, now)
            .expect("handled");
    }
    let waiting = |desk: &Desk<House>| {
        let text = desk.hub.room().doc().read_text(BODY).expect("text");
        (text.waiting_ops(), text.run_count())
    };
    assert_eq!(waiting(&desk), (2, 0));
    desk.hub
        .room_mut()
        .handle_sync_frame(a, lost, now)
        .expect("handled");
    assert_eq!(waiting(&desk).0, 0);
    desk.pump();
    assert_eq!(desk.room_text(), "xok");
    desk.assert_same(&[a, b]);
}

/// Refused inserts of a hostile client can name each other as parent.
#[test]
fn refused_text_that_refers_to_itself_is_refused() {
    use nativeview_sync::text::TextSide;
    use nativeview_sync::{NvCrdtDelta, OpId, SyncBody, SyncFrame, VersionVector};
    let mut desk = desk(1);
    let (a, b) = (desk.join(1), desk.join(2));
    let id = |seq| OpId::new(PeerId::new(1), seq);
    let insert = |seq, parent, text: &str| CrdtRecord::Text {
        namespace: 0,
        text_id: BODY.raw(),
        op: TextOp::Insert {
            id: id(seq),
            parent: Some(id(parent)),
            side: TextSide::Left,
            body: TextBody::Text(text.into()),
        },
    };
    let records = vec![insert(1, 2, "#"), insert(2, 1, "#"), insert(3, 2, "x")];
    let delta = NvCrdtDelta::new(PeerId::new(1), VersionVector::new(), records);
    let body = SyncBody::SyncDelta {
        room_epoch: desk.hub.room().room_epoch(),
        delta,
    };
    let now = desk.now;
    desk.hub
        .room_mut()
        .handle_sync_frame(a, SyncFrame::new(ROOM, body), now)
        .expect("handled");
    assert_eq!(desk.room_text(), "");
    desk.insert(b, 0, "fine");
    desk.pump();
    assert_eq!(desk.text(b), "fine");
}

/// Regression: a mark waited for its start while the text at its end was refused.
#[test]
fn a_mark_from_lost_text_to_refused_text_arrives() {
    let mut desk = desk(1);
    let (a, b) = (desk.join(1), desk.join(2));
    let mut frames = Vec::new();
    desk.insert(a, 0, "lost ");
    frames.push(desk.client(a).pop_sync_outbound().expect("frame"));
    desk.insert(a, 5, "#");
    frames.push(desk.client(a).pop_sync_outbound().expect("frame"));
    desk.edit(
        a,
        &TextCommand::Mark {
            range: 0..6,
            kind: MarkKind::new(2, MarkExpand::None),
            value: Some(CrdtValue::Bool(true)),
        },
    );
    frames.push(desk.client(a).pop_sync_outbound().expect("frame"));
    let now = desk.now;
    for frame in frames.into_iter().rev() {
        desk.hub
            .room_mut()
            .handle_sync_frame(a, frame, now)
            .expect("handled");
    }
    desk.pump();
    assert_eq!(desk.room_text(), "lost ");
    let room = desk.hub.room().doc().read_text(BODY).expect("text");
    assert_eq!(room.waiting_ops(), 0);
    assert_eq!(room.mark_spans().len(), 1);
    desk.assert_same(&[a, b]);
}

/// A wrong clock costs the formatting it was used for, not everything typed with it.
#[test]
fn a_clock_ahead_refuses_only_what_carries_the_time() {
    let mut desk = desk(1);
    let (a, b) = (desk.join(1), desk.join(2));
    let client = desk.client(a);
    let edits = [
        TextCommand::Insert {
            at: 0,
            text: "typed",
        },
        TextCommand::Mark {
            range: 0..5,
            kind: BOLD,
            value: Some(CrdtValue::Bool(true)),
        },
        TextCommand::Insert { at: 5, text: " on" },
    ];
    for edit in &edits {
        client.edit_text(BODY, edit, 10_000_000).expect("edit");
    }
    desk.pump();
    assert_eq!(desk.room_text(), "typed on");
    desk.assert_same(&[a, b]);
    let client = desk.client(a);
    let reasons: Vec<_> = client.rejections().iter().map(|r| r.reason).collect();
    assert_eq!(reasons, [SyncRejectReason::ClockDriftExceeded]);
    assert_eq!(client.doc().read_text(BODY).expect("text").mark_spans(), []);
}
