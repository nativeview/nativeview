//! Random commands of several people over a room that loses, repeats, and reorders frames.

use std::collections::{BTreeMap, BTreeSet};

use nativeview_crdt::CrdtValue;
use nativeview_crdt::OpId;
use nativeview_crdt::text::{IdSpan, MarkExpand, MarkKind};
use nativeview_editor::{
    Edit, EditorError, Keep, Passage, Position, SEPARATOR, SuggestedEdit, SuggestionStatus,
};
use nativeview_sync::{
    CrdtRecord, NetworkFaults, PeerPrincipal, RoomPolicy, StateKey, SyncRejectReason,
};

use super::harness::{DOC, Desk, TEXT, characters, check_partition};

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

/// One random command. `deletes` allows those that take text away. Passages in `kept` were read some
/// time ago, by anybody.
fn act<P: RoomPolicy>(
    desk: &mut Desk<P>,
    rng: &mut Rng,
    who: usize,
    deletes: bool,
    kept: &mut Vec<Passage>,
) {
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
    if deletes && rng.below(4) == 0 {
        rewrite_or_choose(desk, rng, who, at, kept);
        return;
    }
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
    assert_expected(result);
}

fn assert_expected(result: Result<(), EditorError>) {
        let expected = matches!(
            result,
            Ok(())
                | Err(EditorError::Locked(_)
                    | EditorError::NoText
                    | EditorError::UnknownBlock
                    | EditorError::OpenPassage
                    | EditorError::NothingToInsert)
        );
        assert!(expected, "{result:?}");
}

fn rewrite_or_choose<P: RoomPolicy>(
    desk: &mut Desk<P>,
    rng: &mut Rng,
    who: usize,
    at: Position,
    kept: &mut Vec<Passage>,
) {
    let blocks = desk.blocks(who);
    let open: Vec<_> = blocks.iter().flat_map(|b| &b.open).collect();
    if !open.is_empty() && rng.below(3) == 0 {
        let open = open[rng.below(open.len())];
        let version_id = open.versions[rng.below(open.versions.len())].id;
        let result = desk.try_act(who, |e, c, now| e.choose(c, now, open.id, version_id));
        return assert_expected(result);
    }
    if rng.below(6) == 0 {
        let (from, to) = (
            &blocks[rng.below(blocks.len())],
            &blocks[rng.below(blocks.len())],
        );
        let (from, to) = (
            Position::new(from.id, rng.below(from.len() + 1)),
            Position::new(to.id, rng.below(to.len() + 1)),
        );
        let editor = &desk.people[who].editor;
        let result = editor
            .copy(desk.client(who).doc(), from, to)
            .and_then(|copied| {
                // Copies of copies would grow without end.
                let small = copied.blocks.len() <= 3 && blocks.len() < 30;
                desk.try_act(who, |e, c, now| match small {
                    true => e.paste(c, now, at, &copied).map(drop),
                    false => Ok(()),
                })
            });
        return assert_expected(result);
    }
    let suggestions = desk.structure(who).suggestions;
    if !suggestions.is_empty() && rng.below(3) == 0 {
        let one = &suggestions[suggestions.len() - 1 - rng.below(suggestions.len().min(4))];
        let part_ids: Vec<_> = if rng.below(2) == 0 {
            vec![one.parts[rng.below(one.parts.len())].id]
        } else {
            one.parts.iter().map(|p| p.id).collect()
        };
        let keep = [Keep::New, Keep::New, Keep::After, Keep::Before][rng.below(4)];
        let result = desk.try_act(who, |e, c, now| match rng.below(5) {
            0 => e.decline(c, now, &part_ids),
            1 => e.withdraw(c, now, &part_ids),
            _ => e.accept(c, now, &part_ids, keep),
        });
        return assert_expected(result);
    }
    let end = blocks
        .iter()
        .find(|b| b.id == at.block)
        .map_or(0, |b| b.len());
    let to = Position::new(at.block, at.offset + rng.below(end - at.offset + 1));
    let editor = &desk.people[who].editor;
    match editor.passage(desk.client(who).doc(), at, to) {
        Ok(passage) => kept.push(passage),
        Err(error) => assert_expected(Err(error)),
    }
    // Mostly the latest one, sometimes one that is long out of date.
    let back = if rng.below(3) == 0 {
        rng.below(kept.len())
    } else {
        0
    };
    let Some(passage) = kept.len().checked_sub(1 + back).map(|ix| kept[ix].clone()) else {
        return;
    };
    // Each one different: the same words twice would be shown once.
    let text = match rng.below(5) {
        0 => String::new(),
        n => format!("{}{}", ["new", "ganz neu", "אב", "👩‍👩‍👧"][n - 1], desk.now),
    };
    let result = if rng.below(2) == 0 {
        desk.try_act(who, |e, c, now| e.rewrite(c, now, &passage, text.as_str()))
    } else {
        let text = text.as_str().into();
        let mut edits = vec![Edit::Rewrite { passage, text }];
        match rng.below(4) {
            0 => edits.push(Edit::Remove { block: at.block }),
            1 => edits.push(Edit::SetKind {
                block: at.block,
                kind: "heading".into(),
            }),
            2 => edits.push(Edit::Insert {
                after: (rng.below(2) == 0).then_some(at.block),
                blocks: vec![(TEXT.into(), "i".into()), (TEXT.into(), "ii".into())],
            }),
            _ => {}
        }
        desk.try_act(who, |e, c, now| e.suggest(c, now, &edits))
    };
    assert_expected(result.map(drop));
}

/// Characters by id.
fn each(spans: impl IntoIterator<Item = IdSpan>) -> impl Iterator<Item = OpId> {
    let ids = |s: IdSpan| (0..u64::from(s.len)).map(move |i| OpId::new(s.id.peer, s.id.seq + i));
    spans.into_iter().flat_map(ids)
}

/// Whatever somebody typed and nobody deleted can be found: in a block, in a version of an open
/// passage, or in a suggestion that waits. It looks at every text the room has, so a text that the
/// structure has lost sight of does not go unnoticed.
fn assert_nothing_hidden<P: RoomPolicy>(desk: &Desk<P>, refusals: bool) {
    let structure = desk.structure(0);
    let shown = characters(desk.client(0), &structure);
    let mut found: BTreeSet<OpId> = shown.iter().map(|c| c.0).collect();
    let versions = structure.blocks.iter().flat_map(|b| &b.open);
    for version in versions.flat_map(|open| &open.versions) {
        let spans = version.chars().flat_map(|(_, spans)| spans.iter().copied());
        found.extend(each(spans));
    }
    let mut waiting: BTreeMap<StateKey, u64> = BTreeMap::new();
    for suggestion in &structure.suggestions {
        let parts = suggestion.parts.iter();
        for part in parts.filter(|p| p.status != SuggestionStatus::Accepted) {
            let texts = match &part.edit {
                SuggestedEdit::Rewrite { text, .. } => vec![*text],
                SuggestedEdit::Insert { blocks } => blocks.iter().map(|b| b.1).collect(),
                _ => Vec::new(),
            };
            waiting.extend(texts.into_iter().map(|text| (text, suggestion.id.peer)));
        }
    }
    // Also collect texts belonging to `Beside` joints (owned by their author's Beside entry) and
    // chosen-against rewrites or chosen-None passages whose text is intentionally hidden by an
    // explicit `Choose` (not lost).
    let room = desk.hub.room().doc();
    let entries = room.read_rga(DOC).expect("log").visible_ids();
    let mut chosen_hidden: BTreeSet<OpId> = BTreeSet::new();
    let mut beside_texts: BTreeSet<StateKey> = BTreeSet::new();
    let mut chosen_rewrites_off: BTreeSet<StateKey> = BTreeSet::new();
    let text_of = |id: &OpId| format!("{:016x}/{:x}.{:x}", DOC.raw(), id.peer.0, id.seq);
    if let Some(rga) = room.read_rga(DOC) {
        for node in rga.iter_visible() {
            if let Some(entry) = nativeview_editor::Entry::from_value(&node.value) {
                match entry.change {
                    nativeview_editor::Change::Choose { seen, .. } if room.is_on(DOC, node.id) => {
                        for s in seen {
                            chosen_hidden.extend(each([s.into()]));
                        }
                    }
                    nativeview_editor::Change::Beside { .. } => {
                        beside_texts.insert(StateKey::of(&text_of(&node.id)));
                    }
                    nativeview_editor::Change::Replace { .. } if !room.is_on(DOC, node.id) => {
                        chosen_rewrites_off.insert(StateKey::of(&text_of(&node.id)));
                    }
                    _ => {}
                }
            }
        }
    }
    let records = room.delta_since(&Default::default()).records;
    let texts = records.iter().filter_map(|record| match record {
        CrdtRecord::Text { text_id, .. } => Some(StateKey(*text_id)),
        _ => None,
    });
    let made_by = entries
        .iter()
        .map(|id| (StateKey::of(&text_of(id)), id.peer.0));
    let made_by: BTreeMap<StateKey, u64> = made_by.collect();
    let mut hidden = Vec::new();
    for text in texts.collect::<BTreeSet<StateKey>>() {
        if beside_texts.contains(&text) {
            continue;
        }
        let Some(seq) = room.read_text(text) else {
            continue;
        };
        let first = seq.visible_spans().next().map(|span| span.id.peer.0);
        let own = made_by.get(&text).copied().or(first).filter(|_| refusals);
        let suggested_by = waiting.get(&text);
        let off_author = chosen_rewrites_off
            .contains(&text)
            .then(|| made_by.get(&text).copied())
            .flatten();
        let chars = each(seq.visible_spans()).zip(seq.as_str().chars());
        let chars = chars.filter(|(id, c)| {
            let peer = Some(id.peer.0);
            let is_own = peer == own || peer == suggested_by.copied() || peer == off_author;
            *c != SEPARATOR
                && !found.contains(id)
                && !chosen_hidden.contains(id)
                && !is_own
        });
        hidden.extend(chars);
    }
    assert!(hidden.is_empty(), "{hidden:?} are nowhere");
}

/// Sixty commands must stay in proportion: nothing is kept or sent over and over.
fn assert_bounded<P: RoomPolicy>(desk: &Desk<P>) {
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

/// Refuses some percent of all records.
struct Moody(u64);

impl RoomPolicy for Moody {
    fn validate_record(
        &self,
        _: &PeerPrincipal,
        _doc: &nativeview_sync::SyncDoc,
        record: &CrdtRecord,
        _people: &nativeview_sync::People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        let id = record.op_ids().id;
        let mixed = (id.seq ^ (id.peer.0 << 32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        if (mixed >> 40) % 100 < self.0 {
            return Err((SyncRejectReason::RateLimited, "not now"));
        }
        Ok(())
    }
}

fn run(seed: u64, deletes: bool, faults: bool, refused: u64) -> Desk<Moody> {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut desk = Desk::with_policy(2 + rng.below(3) as u64, seed, Moody(refused));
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
    let mut kept = Vec::new();
    let mut offline = None;
    for _ in 0..60 {
        let who = rng.below(desk.people.len());
        act(&mut desk, &mut rng, who, deletes, &mut kept);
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
    for_seeds(80, |seed| {
        assert_nothing_hidden(&run(seed, true, seed % 2 == 0, 0), false);
    });
}

/// A rule refuses one record in twenty, whatever it belongs to, on a good and on a bad network. What
/// the room accepted of somebody else is still there.
#[test]
fn everybody_sees_the_same_blocks_after_refusals() {
    for_seeds(60, |seed| {
        assert_nothing_hidden(&run(seed, true, seed % 2 == 0, 5), true);
    });
}

/// Nobody deletes anything here, so every character ever typed is shown exactly once.
#[test]
fn splitting_joining_and_moving_never_lose_a_character() {
    for_seeds(80, |seed| {
        let desk = run(seed, false, seed % 2 == 0, 0);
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
            let CrdtRecord::Text { op, .. } = record else {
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
