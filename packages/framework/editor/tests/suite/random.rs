//! Random commands of several people over a room that loses, repeats, and reorders frames.

use std::collections::BTreeMap;

use nativeview_crdt::CrdtValue;
use nativeview_crdt::OpId;
use nativeview_crdt::text::{MarkExpand, MarkKind};
use nativeview_editor::{EditorError, Position};
use nativeview_sync::NetworkFaults;

use super::harness::{Desk, TEXT, characters, check_partition};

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

fn for_seeds(count: u64, test: impl Fn(u64)) {
    let seeds = std::env::var("NV_TEXT_SEED").unwrap_or_else(|_| format!("1-{count}"));
    let (first, last) = seeds.split_once('-').unwrap_or((&seeds, &seeds));
    let number = |s: &str| s.parse::<u64>().expect("a number or a range");
    for seed in number(first)..=number(last) {
        let _guard = SeedGuard(seed);
        test(seed);
    }
}

const PIECES: [&str; 8] = ["a", "word ", "ß", "👩‍👩‍👧", "e\u{301}", "שָׁ", "\n", "x"];

/// One random command. `deletes` allows those that take text away.
fn act(desk: &mut Desk, rng: &mut Rng, who: usize, deletes: bool) {
    let blocks = desk.blocks(who);
    if blocks.is_empty() {
        desk.act(who, |e, c, now| e.insert_block(c, now, None, TEXT, "first"));
        return;
    }
    let place = |rng: &mut Rng| {
        let ix = rng.below(blocks.len());
        (
            ix,
            Position::new(blocks[ix].id, rng.below(blocks[ix].len() + 1)),
        )
    };
    let (ix, at) = place(rng);
    let other = (rng.below(4) > 0).then(|| blocks[rng.below(blocks.len())].id);
    let piece = PIECES[rng.below(PIECES.len())];
    let result: Result<(), EditorError> = desk.try_act(who, |e, c, now| {
        match rng.below(if deletes { 16 } else { 12 }) {
            0..=3 => e
                .insert_text(c, now, at, piece, rng.below(2) == 0)
                .map(drop),
            4 | 5 => e
                .split(c, now, at, (rng.below(3) == 0).then_some("heading"))
                .map(drop),
            6 | 7 if ix > 0 => e.join_with_previous(c, now, at.block).map(drop),
            8 | 9 => e.move_block(c, now, at.block, other),
            10 => {
                let kind = ["image", TEXT, "heading", "later/9"][rng.below(4)];
                e.insert_block(c, now, other, kind, piece).map(drop)
            }
            11 => e.set_kind(c, now, at.block, ["heading", TEXT][rng.below(2)]),
            12 => e.remove_block(c, now, at.block),
            13 => {
                let (_, to) = place(rng);
                e.delete(c, now, at, to, false).map(drop)
            }
            14 => {
                let (_, to) = place(rng);
                let kind = MarkKind::new(1, MarkExpand::After);
                e.format(c, now, at, to, kind, Some(&CrdtValue::Bool(true)))
            }
            15 => (if rng.below(3) == 0 {
                e.redo(c, now)
            } else {
                e.undo(c, now)
            })
            .map(drop),
            _ => Ok(()),
        }
    });
    match result {
        Ok(()) | Err(EditorError::Locked(_) | EditorError::NoText | EditorError::UnknownBlock) => {}
        Err(error) => panic!("{error:?}"),
    }
}

/// Sixty commands must stay in proportion: nothing is kept or sent over and over.
fn assert_bounded(desk: &Desk) {
    for who in 0..desk.people.len() {
        let client = desk.client(who);
        assert!(client.pending_ack_count() <= 600);
        let entries = client
            .doc()
            .read_rga(super::harness::DOC)
            .map_or(0, |l| l.visible_len());
        assert!(entries <= 1_500, "{entries} entries");
    }
}

fn run(seed: u64, deletes: bool, faults: bool) -> Desk {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut desk = Desk::new(2 + rng.below(3) as u64, seed);
    desk.act(0, |e, c, now| {
        e.insert_block(c, now, None, TEXT, "one two three")
    });
    desk.act(0, |e, c, now| e.insert_block(c, now, None, TEXT, "four"));
    desk.sync();
    if faults {
        desk.hub.set_faults(NetworkFaults {
            drop_sync_percent: 15,
            duplicate_sync_percent: 15,
            reorder_sync: true,
            drop_datagram_percent: 0,
        });
    }
    let mut offline = None;
    for _ in 0..60 {
        let who = rng.below(desk.people.len());
        act(&mut desk, &mut rng, who, deletes);
        check_partition(desk.client(who), &desk.structure(who));
        let sid = desk.people[who].sid;
        match (rng.below(10), offline) {
            (0, None) => {
                desk.hub.partition(sid);
                desk.hub
                    .client_mut(sid)
                    .expect("client")
                    .on_transport_lost();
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
            desk.hub
                .pump_until_idle(desk.now, 1 + rng.below(3))
                .expect("pump");
        }
        assert_bounded(&desk);
    }
    desk.hub.set_faults(NetworkFaults::default());
    if let Some(gone) = offline {
        desk.hub.heal(gone);
    }
    for person in 0..desk.people.len() {
        let sid = desk.people[person].sid;
        desk.hub.client_mut(sid).expect("client").on_reconnect();
    }
    for _ in 0..6 {
        desk.sync();
        desk.hub.trigger_anti_entropy();
    }
    desk.sync();
    desk.join_late();
    desk.check();
    desk
}

#[test]
fn everybody_sees_the_same_blocks_and_every_segment_once() {
    for_seeds(120, |seed| {
        run(seed, true, seed % 2 == 0);
    });
}

/// Nobody deletes anything here, so every character ever typed is shown exactly once.
#[test]
fn splitting_joining_and_moving_never_lose_a_character() {
    for_seeds(120, |seed| {
        let desk = run(seed, false, seed % 2 == 0);
        let client = desk.client(0);
        let shown = characters(client, &desk.structure(0));
        let mut by_id: BTreeMap<OpId, char> = BTreeMap::new();
        for (id, c) in &shown {
            assert_eq!(by_id.insert(*id, *c), None, "{id:?} is shown twice");
        }
        let mut typed: BTreeMap<OpId, char> = BTreeMap::new();
        for record in desk
            .hub
            .room()
            .doc()
            .delta_since(&Default::default())
            .records
        {
            let nativeview_sync::CrdtRecord::Text { op, .. } = record else {
                continue;
            };
            if let nativeview_crdt::text::TextOp::Insert {
                id,
                body: nativeview_crdt::text::TextBody::Text(text),
                ..
            } = op
            {
                let ids = (0u64..).map(|i| OpId::new(id.peer, id.seq + i));
                typed.extend(
                    ids.zip(text.chars())
                        .filter(|(_, c)| *c != nativeview_editor::SEPARATOR),
                );
            }
        }
        assert_eq!(by_id, typed);
    });
}
