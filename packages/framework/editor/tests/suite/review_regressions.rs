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

// --- P0-1: all 3 origin-policy bypasses in `names_its_origin` ---

#[test]
fn names_its_origin_blocks_all_three_bypasses_and_accepts_valid_chains() {
    let peer = PeerId::new(2);
    let other = PeerId::new(1);
    let ns = 0u16;
    let text_id = 42u64;

    // Bypass (a): Fugue tree-order reorder — insert seq 3..4 at START (before seq 1..2), while
    // mark spans Before(seq 1)..After(seq 6).
    let reorder_unit = vec![
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 1),
                parent: Some(OpId::new(other, 1)),
                side: TextSide::Right,
                body: TextBody::Text("AB".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 3),
                parent: None,
                side: TextSide::Left,
                body: TextBody::Text("CD".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 5),
                parent: Some(OpId::new(other, 2)),
                side: TextSide::Right,
                body: TextBody::Text("EF".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 7),
                timestamp: HlcTimestamp::new(1, 0, peer.0),
                kind: ORIGIN_KIND,
                value: Some(CrdtValue::U32(1)),
                start: TextAnchor::before(OpId::new(peer, 1)),
                end: TextAnchor::after(OpId::new(peer, 6)),
            },
        },
    ];
    assert!(
        !names_its_origin(&reorder_unit, ORIGIN_KIND),
        "Fugue out-of-order insert must not pass origin mark check"
    );

    // Bypass (b): Same-unit clearing mark `value: None`.
    let clear_mark_unit = vec![
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 1),
                parent: None,
                side: TextSide::Right,
                body: TextBody::Text("secret".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 7),
                timestamp: HlcTimestamp::new(1, 0, peer.0),
                kind: ORIGIN_KIND,
                value: Some(CrdtValue::U32(1)),
                start: TextAnchor::before(OpId::new(peer, 1)),
                end: TextAnchor::after(OpId::new(peer, 6)),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 8),
                timestamp: HlcTimestamp::new(2, 0, peer.0),
                kind: ORIGIN_KIND,
                value: None,
                start: TextAnchor::START,
                end: TextAnchor::END,
            },
        },
    ];
    assert!(
        !names_its_origin(&clear_mark_unit, ORIGIN_KIND),
        "same-unit clearing mark must be rejected"
    );

    // Bypass (c): Same-unit `Say(false)` deactivating the origin mark.
    let say_off_unit = vec![
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 1),
                parent: None,
                side: TextSide::Right,
                body: TextBody::Text("secret".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 7),
                timestamp: HlcTimestamp::new(1, 0, peer.0),
                kind: ORIGIN_KIND,
                value: Some(CrdtValue::U32(1)),
                start: TextAnchor::before(OpId::new(peer, 1)),
                end: TextAnchor::after(OpId::new(peer, 6)),
            },
        },
        CrdtRecord::Say(Say {
            op: OpId::new(peer, 8),
            on: false,
            about: vec![About {
                slot: Slot {
                    namespace: ns,
                    entity: text_id,
                },
                ops: vec![IdSpan::new(OpId::new(peer, 7), 1)],
                chars: Vec::new(),
            }],
            answers: Vec::new(),
        }),
    ];
    assert!(
        !names_its_origin(&say_off_unit, ORIGIN_KIND),
        "same-unit Say(false) on origin mark must be rejected"
    );

    // Valid right-appended chunked insert chain with single spanning mark must pass.
    let valid_chunked = vec![
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 1),
                parent: None,
                side: TextSide::Right,
                body: TextBody::Text("AB".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 3),
                parent: Some(OpId::new(peer, 2)),
                side: TextSide::Right,
                body: TextBody::Text("CD".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 5),
                timestamp: HlcTimestamp::new(1, 0, peer.0),
                kind: ORIGIN_KIND,
                value: Some(CrdtValue::U32(1)),
                start: TextAnchor::before(OpId::new(peer, 1)),
                end: TextAnchor::after(OpId::new(peer, 4)),
            },
        },
    ];
    assert!(names_its_origin(&valid_chunked, ORIGIN_KIND));
}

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

// --- P1-1: P9 choose(A, None) keeps neighboring rewrite B clamped ---

#[test]
fn p9_choose_none_keeps_neighbor_clamped() {
    let mut desk = Desk::with(3, &["Payment is due within 30 weeks."]);
    let b = desk.blocks(0)[0].id;
    let p_num = passage(&desk, 0, Position::new(b, 22), Position::new(b, 24)); // "30"
    let p_unit = passage(&desk, 1, Position::new(b, 24), Position::new(b, 30)); // " weeks"

    // Alice rewrites "30" -> "14", Bob rewrites " weeks" -> " days", Carol types "0" between them.
    desk.act(0, |e, c, now| e.rewrite(c, now, &p_num, "14"));
    desk.act(1, |e, c, now| e.rewrite(c, now, &p_unit, " days"));
    desk.act(2, |e, c, now| {
        e.insert_text(c, now, Position::new(b, 24), "0", false)
    });
    desk.sync();
    desk.check();

    let blk = &desk.blocks(0)[0];
    assert_eq!(blk.open.len(), 1, "only front passage should be open");
    let open_id = blk.open[0].id;

    // Choose None (old "300") for the front passage -> neighboring " days" must stay clamped!
    desk.act(0, |e, c, now| e.choose(c, now, open_id, None));
    desk.sync();
    desk.check();
    assert_eq!(desk.texts(0), vec!["Payment is due within 300 days."]);
    assert!(desk.blocks(0)[0].open.is_empty());
}

// --- P1-2: concurrent accept(Keep::Before/After) vs decline preserves Beside version ---

#[test]
fn concurrent_accept_beside_vs_decline_keeps_beside_version() {
    for (keep, expected_beside) in [(Keep::After, "14 30"), (Keep::Before, "30 14")] {
        let mut desk = Desk::with(3, &["within 14 days"]);
        let b = desk.blocks(0)[0].id;
        let p = passage(&desk, 0, Position::new(b, 7), Position::new(b, 9));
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
        desk.sync();

        desk.act(1, |e, c, now| e.accept(c, now, &[sug], keep));
        desk.act(2, |e, c, now| e.decline(c, now, &[sug]));
        desk.sync();
        desk.check();

        let blks = desk.blocks(0);
        let open = blks[0]
            .open
            .first()
            .expect("must be contested open passage");
        let texts: Vec<String> = open
            .versions
            .iter()
            .map(|v| v.text(desk.client(0).doc()).0)
            .collect();
        assert_eq!(texts, vec![expected_beside.to_owned(), "14".to_owned()]);

        // Choosing the Beside version settles to expected_beside.
        let beside_ver = open.versions[0].id;
        let pass_id = open.id;
        desk.act(0, |e, c, now| e.choose(c, now, pass_id, beside_ver));
        desk.sync();
        desk.check();
        assert_eq!(desk.texts(0), vec![format!("within {expected_beside} days")]);
    }
}

// --- P1-3: withdraw reports Withdrawn for SetKind, Remove, and empty-text Rewrite/Insert ---

#[test]
fn withdraw_reports_withdrawn_for_set_kind_remove_and_empty_text_parts() {
    let mut desk = Desk::with(2, &["Alpha beta", "Gamma"]);
    let blks = desk.blocks(0);
    let p_del = passage(&desk, 0, Position::new(blks[0].id, 0), Position::new(blks[0].id, 5));
    let p_non_empty = passage(
        &desk,
        0,
        Position::new(blks[0].id, 6),
        Position::new(blks[0].id, 10),
    );

    let s_kind = desk.act(0, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::SetKind {
                block: blks[0].id,
                kind: "heading".into(),
            }],
        )
    });
    let s_rem = desk.act(0, |e, c, now| {
        e.suggest(c, now, &[Edit::Remove { block: blks[1].id }])
    });
    let s_empty_rw = desk.act(0, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::Rewrite {
                passage: p_del,
                text: RichText::new(""),
            }],
        )
    });
    let s_empty_ins = desk.act(0, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::Insert {
                after: Some(blks[0].id),
                blocks: vec![(TEXT.into(), RichText::new(""))],
            }],
        )
    });
    let s_non_empty_rw = desk.act(0, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::Rewrite {
                passage: p_non_empty,
                text: RichText::new("BETA"),
            }],
        )
    });
    let s_kind_declined = desk.act(0, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::SetKind {
                block: blks[1].id,
                kind: "heading".into(),
            }],
        )
    });
    desk.sync();

    desk.act(0, |e, c, now| {
        e.withdraw(c, now, &[s_kind, s_rem, s_empty_rw, s_empty_ins])
    });
    desk.act(0, |e, c, now| e.decline(c, now, &[s_non_empty_rw]));
    desk.act(1, |e, c, now| e.decline(c, now, &[s_kind_declined]));
    desk.sync();
    desk.check();

    let status_of = |id| {
        desk.structure(1)
            .suggestions
            .iter()
            .flat_map(|s| &s.parts)
            .find(|p| p.id == id)
            .expect("part")
            .status
    };
    assert_eq!(status_of(s_kind), SuggestionStatus::Withdrawn);
    assert_eq!(status_of(s_rem), SuggestionStatus::Withdrawn);
    assert_eq!(status_of(s_empty_rw), SuggestionStatus::Withdrawn);
    assert_eq!(status_of(s_empty_ins), SuggestionStatus::Withdrawn);
    assert_eq!(status_of(s_non_empty_rw), SuggestionStatus::Declined);
    assert_eq!(status_of(s_kind_declined), SuggestionStatus::Declined);
}

// --- P1-5: typing in stretch 1 of a multi-stretch suggestion keeps Changed from stretch 2 ---

#[test]
fn typing_in_stretch_one_keeps_changed_from_stretch_two_conflict() {
    let mut desk = Desk::with(2, &["Left ", "right"]);
    let blks = desk.blocks(0);
    // Join into one block with two segments (two distinct underlying texts).
    desk.act(0, |e, c, now| e.join_with_previous(c, now, blks[1].id));
    desk.sync();

    let b = desk.blocks(0)[0].id;
    // Multi-stretch suggestion spanning "ft " (seg 0) + "ri" (seg 1).
    let p_multi = passage(&desk, 1, Position::new(b, 2), Position::new(b, 7));
    let sug = desk.act(1, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::Rewrite {
                passage: p_multi,
                text: RichText::new("MID"),
            }],
        )
    });
    desk.sync();

    // Rewrite stretch 2 ("right" -> "RIGHT"), conflicting with the suggestion's stretch 2.
    let p_s2 = passage(&desk, 0, Position::new(b, 5), Position::new(b, 10));
    desk.act(0, |e, c, now| e.rewrite(c, now, &p_s2, "RIGHT"));
    desk.sync();

    // Now type outside the suggestion on stretch 1's text ("L" -> "XL") locally without sync!
    desk.act(0, |e, c, now| {
        e.insert_text(c, now, Position::new(b, 0), "X", false)
    });
    assert_matches_cold(&desk, 0, "multi-stretch suggestion after typing in stretch 1");
    let st = desk.structure(0);
    let part = st
        .suggestions
        .iter()
        .flat_map(|s| &s.parts)
        .find(|p| p.id == sug)
        .expect("part");
    assert_eq!(part.state, PassageState::Changed);
}

// --- P2-2: multi-stretch rewrite wrapping an unrelated rewrite on same text does not conflict ---

#[test]
fn multi_stretch_rewrite_wrapping_unrelated_rewrite_does_not_conflict() {
    let mut desk = Desk::with(2, &["AAA BBB CCC"]);
    let b = desk.blocks(0)[0].id;
    // Split out "BBB " into its own block, move it, then join back so "AAA " and "CCC" are two
    // non-adjacent stretches of the same text, with "BBB " in between on the same text.
    let mid = desk.act(0, |e, c, now| e.split(c, now, Position::new(b, 4), None));
    let tail = desk.act(0, |e, c, now| e.split(c, now, Position::new(mid.block, 4), None));
    // Move tail directly behind b, leaving mid at the end; join tail onto b!
    desk.act(0, |e, c, now| e.move_block(c, now, tail.block, Some(b)));
    desk.act(0, |e, c, now| e.join_with_previous(c, now, tail.block));
    desk.sync();

    // Now block 0 is "AAA CCC" (two stretches on text0: [0..4] and [8..11]), block 1 is "BBB "
    // (on the SAME text0: [4..8]!).
    let blks = desk.blocks(0);
    assert_eq!(desk.texts(0), vec!["AAA CCC", "BBB "]);
    let p_wrap = passage(
        &desk,
        0,
        Position::new(blks[0].id, 0),
        Position::new(blks[0].id, 7),
    );
    let p_mid = passage(
        &desk,
        1,
        Position::new(blks[1].id, 0),
        Position::new(blks[1].id, 3),
    );

    desk.act(0, |e, c, now| e.rewrite(c, now, &p_wrap, "OUTER"));
    desk.act(1, |e, c, now| e.rewrite(c, now, &p_mid, "INNER"));
    desk.sync();
    desk.check();

    // Neither passage conflicts — both must settle cleanly with zero open passages!
    assert!(desk.blocks(0).iter().all(|blk| blk.open.is_empty()));
    assert_eq!(desk.texts(0), vec!["OUTER", "INNER "]);
}

// --- P2-3: German closing quote `“` after `„` in smart_joint ---

#[test]
fn smart_joint_handles_german_closing_quote() {
    let mut desk = Desk::with(1, &["Pay 14 days."]);
    let b = desk.blocks(0)[0].id;
    let p = passage(&desk, 0, Position::new(b, 4), Position::new(b, 6));
    let sug = desk.act(0, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::Rewrite {
                passage: p,
                text: RichText::new("„30“"),
            }],
        )
    });
    desk.act(0, |e, c, now| e.accept(c, now, &[sug], Keep::Before));
    assert_eq!(desk.texts(0), vec!["Pay „30“ 14 days."]);

    // English opening quote still attaches without space.
    let mut en = Desk::with(1, &["Pay 14 days."]);
    let eb = en.blocks(0)[0].id;
    let ep = passage(&en, 0, Position::new(eb, 4), Position::new(eb, 6));
    let esug = en.act(0, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::Rewrite {
                passage: ep,
                text: RichText::new("“"),
            }],
        )
    });
    en.act(0, |e, c, now| e.accept(c, now, &[esug], Keep::Before));
    assert_eq!(en.texts(0), vec!["Pay “14 days."]);
}

// --- P2-4: Edit::Insert with repair Change::Put returns matching SuggestedPart::id ---

#[test]
fn suggest_insert_with_repair_put_returns_matching_part_id() {
    // Insert a raw paragraph separator without a matching `Change::Put` log entry so the rear
    // block exists without a standing slot; suggesting `Edit::Insert` behind it causes
    // `place_behind` -> `slot_of` to emit a repair `Change::Put` inside `proposed_unit` before
    // `Change::New`.
    let mut desk = Desk::with(2, &["AlphaBeta"]);
    let b0 = desk.blocks(0)[0].id;
    let sid0 = desk.people[0].sid;
    desk.now += 1;
    let mut sep_buf = [0u8; 4];
    let sep_str = SEPARATOR.encode_utf8(&mut sep_buf);
    desk.hub
        .client_mut(sid0)
        .expect("client 0")
        .edit_text(
            b0.text_key(),
            &TextCommand::Insert {
                at: 5,
                text: sep_str,
            },
            desk.now,
        )
        .expect("raw separator");
    desk.sync();
    assert_eq!(desk.texts(1), vec!["Alpha", "Beta"]);
    let rear = desk.blocks(1)[1].id;

    let sug_id = desk.act(1, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::Insert {
                after: Some(rear),
                blocks: vec![(TEXT.into(), RichText::new("After repaired"))],
            }],
        )
    });
    desk.sync();
    desk.check();

    let st = desk.structure(1);
    let part = st
        .suggestions
        .iter()
        .flat_map(|s| &s.parts)
        .find(|p| p.id == sug_id)
        .expect("returned suggestion id must match SuggestedPart::id even with repair Put");
    assert_eq!(part.status, SuggestionStatus::Open);

    desk.act(0, |e, c, now| e.accept(c, now, &[sug_id], Keep::New));
    desk.sync();
    desk.check();
    assert_eq!(desk.texts(0), vec!["Alpha", "Beta", "After repaired"]);

    // Verify MarkExpand origin mark compiles and produces valid RichText.
    let origin = MarkKind::new(ORIGIN_KIND, MarkExpand::None);
    let rich = RichText::new("bot").with_mark_everywhere(origin, CrdtValue::U32(1));
    assert_eq!(rich.as_str(), "bot");
}
