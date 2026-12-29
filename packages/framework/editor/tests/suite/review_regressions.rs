//! Targeted regression tests for Wave 9A Pass 1 adversarial review findings (P0-1..P0-4,
//! P1-1..P1-3, P1-5, P2-2..P2-4).

use nativeview_crdt::says::{About, Say, Slot};
use nativeview_crdt::text::{
    IdSpan, MarkExpand, MarkKind, PassageState, TextAnchor, TextBody, TextOp, TextSide,
};
use nativeview_crdt::{CrdtRecord, CrdtValue, HlcTimestamp, OpId, PeerId};
use nativeview_editor::{
    Edit, Keep, Passage, Position, RichText, SEPARATOR, Structure, SuggestionStatus,
    is_in_open_passage, names_its_origin,
};
use nativeview_sync::{PeerPrincipal, RoomPolicy, StateKey, SyncDoc, TextCommand};

use crate::harness::{DOC, Desk, TEXT};

const ORIGIN_KIND: u16 = 900;

struct OpenPassageHiddenPolicy;

impl RoomPolicy for OpenPassageHiddenPolicy {
    fn may_read_hidden(
        &self,
        _principal: &PeerPrincipal,
        doc: &SyncDoc,
        key: StateKey,
        spans: &[IdSpan],
    ) -> bool {
        is_in_open_passage(doc, key, spans)
    }
}

fn passage<P: RoomPolicy>(desk: &Desk<P>, who: usize, from: Position, to: Position) -> Passage {
    desk.people[who]
        .editor
        .passage(desk.client(who).doc(), from, to)
        .expect("passage")
}

fn assert_matches_cold<P: RoomPolicy>(desk: &Desk<P>, who: usize, label: &str) {
    let doc = desk.client(who).doc();
    let cached = desk.structure(who);
    let cold = Structure::read(doc, DOC);
    assert_eq!(cached.blocks, cold.blocks, "{label}: blocks");
    assert_eq!(cached.removed, cold.removed, "{label}: removed");
    assert_eq!(cached.replaced, cold.replaced, "{label}: replaced");
    assert_eq!(cached.suggestions, cold.suggestions, "{label}: suggestions");
}

mod order;
mod origin;
mod suggestions;

// --- P0-2: local insert on Beside, parted rewrite text, and settled rewrite cut edges ---

#[test]
fn local_insert_on_beside_parted_rewrite_and_cut_edges_matches_cold_read() {
    // 1. Typing at Beside (`Keep::Before` & `Keep::After`) boundaries.
    for keep in [Keep::Before, Keep::After] {
        let mut desk = Desk::with(1, &["Pay 14 days."]);
        let b = desk.blocks(0)[0].id;
        let p = passage(&desk, 0, Position::new(b, 4), Position::new(b, 6));
        let sug = desk.act(0, |e, c, now| {
            e.suggest(
                c,
                now,
                &[Edit::Rewrite {
                    passage: p,
                    text: RichText::new("30"),
                }],
            )
        });
        desk.act(0, |e, c, now| e.accept(c, now, &[sug], keep));
        let len = desk.blocks(0)[0].len();
        for off in 0..=len {
            let b0 = desk.blocks(0)[0].id;
            desk.act(0, |e, c, now| {
                e.insert_text(c, now, Position::new(b0, off), "x", false)
            });
            assert_matches_cold(&desk, 0, &format!("beside {keep:?} off={off}"));
        }
    }

    // 2. Typing on a settled rewrite's cut boundary (`"Pay "` [settled `"30"`] `" days."`).
    let mut desk = Desk::with(1, &["Pay 14 days."]);
    let b = desk.blocks(0)[0].id;
    let p = passage(&desk, 0, Position::new(b, 4), Position::new(b, 6));
    desk.act(0, |e, c, now| e.rewrite(c, now, &p, "30"));
    for off in [0usize, 4, 6, 12] {
        let b0 = desk.blocks(0)[0].id;
        desk.act(0, |e, c, now| {
            e.insert_text(c, now, Position::new(b0, off), "!", false)
        });
        assert_matches_cold(&desk, 0, &format!("cut edge off={off}"));
    }

    // 3. Typing inside a cross-block parted settled rewrite text (no separator in rewrite text).
    let mut desk = Desk::with(2, &["Hello world"]);
    let b = desk.blocks(0)[0].id;
    let p = passage(&desk, 0, Position::new(b, 0), Position::new(b, 5));
    desk.act(0, |e, c, now| e.rewrite(c, now, &p, "Hi there"));
    desk.sync();
    // Split inside the rewritten segment so the replacement text spans two blocks!
    let b0 = desk.blocks(0)[0].id;
    desk.act(0, |e, c, now| e.split(c, now, Position::new(b0, 3), None));
    desk.sync();
    let blks = desk.blocks(0);
    assert_eq!(blks.len(), 2);
    desk.act(0, |e, c, now| {
        e.insert_text(c, now, Position::new(blks[0].id, 1), "Z", false)
    });
    assert_matches_cold(&desk, 0, "parted rewrite block 0");
    let blks = desk.blocks(0);
    desk.act(0, |e, c, now| {
        e.insert_text(c, now, Position::new(blks[1].id, 1), "Q", false)
    });
    assert_matches_cold(&desk, 0, "parted rewrite block 1");
}

// --- P0-3: local set_kind / remove_block / join / split refresh suggestions immediately ---

#[test]
fn local_structural_ops_refresh_p18_suggestions_immediately_before_sync() {
    let mut desk = Desk::with(2, &["First block", "Second block", "Third block"]);
    let blks = desk.blocks(0);

    let s_kind = desk.act(1, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::SetKind {
                block: blks[0].id,
                kind: "heading".into(),
            }],
        )
    });
    let s_ins = desk.act(1, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::Insert {
                after: Some(blks[1].id),
                blocks: vec![(TEXT.into(), RichText::new("Inserted"))],
            }],
        )
    });
    let s_kind2 = desk.act(1, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::SetKind {
                block: blks[2].id,
                kind: "heading".into(),
            }],
        )
    });
    desk.sync();

    // 1. Local `set_kind` before sync must mark `s_kind` as `Changed` immediately.
    desk.act(0, |e, c, now| e.set_kind(c, now, blks[0].id, "heading"));
    assert_matches_cold(&desk, 0, "after local set_kind");
    let st = desk.structure(0);
    let p_kind = st
        .suggestions
        .iter()
        .flat_map(|s| &s.parts)
        .find(|p| p.id == s_kind)
        .expect("s_kind");
    assert_eq!(p_kind.state, PassageState::Changed);

    // 2. Local `join_with_previous` on blks[2] before sync must refresh `s_kind2`.
    desk.act(0, |e, c, now| e.join_with_previous(c, now, blks[2].id));
    assert_matches_cold(&desk, 0, "after local join_with_previous");
    let st = desk.structure(0);
    let p_kind2 = st
        .suggestions
        .iter()
        .flat_map(|s| &s.parts)
        .find(|p| p.id == s_kind2)
        .expect("s_kind2");
    assert_eq!(p_kind2.state, PassageState::Changed);

    // 3. Local `remove_block` on blks[1] before sync must mark `s_ins` as `Changed`.
    desk.act(0, |e, c, now| e.remove_block(c, now, blks[1].id));
    assert_matches_cold(&desk, 0, "after local remove_block");
    let st = desk.structure(0);
    let p_ins = st
        .suggestions
        .iter()
        .flat_map(|s| &s.parts)
        .find(|p| p.id == s_ins)
        .expect("s_ins");
    assert_eq!(p_ins.state, PassageState::Changed);
}

// --- P0-4: withdraw / accept / choose on Edit::Insert (concurrent + sequential + late joiner) ---

#[test]
fn insert_suggestion_withdraw_accept_choose_preserves_text_concurrent_and_sequential() {
    // 1. Concurrent withdraw (Alice) vs accept (Bob) + late joiner request_text + choose(Some).
    let mut desk = Desk::with_policy(2, 1, OpenPassageHiddenPolicy);
    let b0 = desk.act(0, |e, c, now| e.insert_block(c, now, None, TEXT, "Base"));
    desk.sync();
    let sug = desk.act(0, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::Insert {
                after: Some(b0),
                blocks: vec![(TEXT.into(), RichText::new("Proposed clause"))],
            }],
        )
    });
    desk.sync();

    desk.act(0, |e, c, now| e.withdraw(c, now, &[sug]));
    desk.act(1, |e, c, now| e.accept(c, now, &[sug], Keep::New));
    desk.sync();
    desk.check();

    let blocks = desk.blocks(0);
    assert_eq!(blocks.len(), 2);
    let open = blocks[1].open.first().expect("contested insert open passage");
    assert_eq!(open.versions.len(), 2);
    assert_eq!(
        open.versions[0].text(desk.client(0).doc()),
        ("Proposed clause".to_owned(), true)
    );
    assert_eq!(
        open.versions[1].text(desk.client(0).doc()),
        (String::new(), true)
    );

    // Late joiner joins while withdrawn text is deleted: `missing_text` + `request_text` recovers it!
    desk.join_late();
    let late = desk.people.len() - 1;
    let missing = desk.people[late]
        .editor
        .missing_text(desk.client(late).doc());
    assert!(
        !missing.is_empty(),
        "late joiner must detect missing text for contested withdrawn Edit::Insert"
    );
    let late_sid = desk.people[late].sid;
    for (k, spans) in missing {
        desk.hub
            .client_mut(late_sid)
            .expect("late client")
            .request_text(k, spans);
    }
    desk.sync();
    let late_open = &desk.blocks(late)[1].open[0];
    assert_eq!(
        late_open.versions[0].text(desk.client(late).doc()),
        ("Proposed clause".to_owned(), true)
    );

    // Choose the proposed block version -> withdrawal delete turns off and text is visible!
    let pass_id = open.id;
    let keep_ver = open.versions[0].id;
    desk.act(1, |e, c, now| e.choose(c, now, pass_id, keep_ver));
    desk.sync();
    desk.check();
    assert_eq!(desk.texts(0), vec!["Base", "Proposed clause"]);

    // 2. Sequential withdraw (Alice) then accept (Bob) restores proposed block text immediately!
    let mut seq_desk = Desk::with(2, &["Top"]);
    let t0 = seq_desk.blocks(0)[0].id;
    let seq_sug = seq_desk.act(0, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::Insert {
                after: Some(t0),
                blocks: vec![(TEXT.into(), RichText::new("Restored block"))],
            }],
        )
    });
    seq_desk.sync();
    seq_desk.act(0, |e, c, now| e.withdraw(c, now, &[seq_sug]));
    seq_desk.sync();
    seq_desk.act(1, |e, c, now| e.accept(c, now, &[seq_sug], Keep::New));
    seq_desk.sync();
    seq_desk.check();
    assert_eq!(seq_desk.texts(0), vec!["Top", "Restored block"]);
}
