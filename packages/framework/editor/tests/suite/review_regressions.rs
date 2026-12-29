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

// =============================================================================
// Pass 2 Adversarial Review Regression Tests (P0-1..P0-4, P1-1, P2-1..P2-2)
// =============================================================================

#[test]
fn pass2_p0_1_names_its_origin_blocks_gap_anchors_fill_chain_and_u64_max() {
    let peer = PeerId::new(2);
    let ns = 0u16;
    let text_id = 77u64;

    // (a) Same-unit non-character op at gap seq (2,7) between chained inserts (2,1..=2) and
    // (2,9..=10) used as Mark.end anchor must be rejected.
    let gap_non_char_anchor = vec![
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
            op: TextOp::Delete {
                op: OpId::new(peer, 7),
                steps: nativeview_crdt::text::DeleteSteps::Once,
                spans: vec![IdSpan::new(OpId::new(PeerId::new(1), 1), 1)],
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 9),
                parent: Some(OpId::new(peer, 2)),
                side: TextSide::Right,
                body: TextBody::Text("CD".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 11),
                timestamp: HlcTimestamp::new(1, 0, peer.0),
                kind: ORIGIN_KIND,
                value: Some(CrdtValue::U32(1)),
                start: TextAnchor::before(OpId::new(peer, 1)),
                end: TextAnchor::after(OpId::new(peer, 7)),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 12),
                timestamp: HlcTimestamp::new(2, 0, peer.0),
                kind: ORIGIN_KIND,
                value: Some(CrdtValue::U32(1)),
                start: TextAnchor::before(OpId::new(peer, 9)),
                end: TextAnchor::after(OpId::new(peer, 10)),
            },
        },
    ];
    assert!(
        !names_its_origin(&gap_non_char_anchor, ORIGIN_KIND),
        "non-character gap seq anchor must be rejected"
    );

    // (b) Earlier out-of-order character at gap seq (2,7) (not in this unit's runs) used as
    // Mark.end anchor must be rejected.
    let gap_earlier_char_anchor = vec![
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
                id: OpId::new(peer, 9),
                parent: Some(OpId::new(peer, 2)),
                side: TextSide::Right,
                body: TextBody::Text("CD".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 11),
                timestamp: HlcTimestamp::new(1, 0, peer.0),
                kind: ORIGIN_KIND,
                value: Some(CrdtValue::U32(1)),
                start: TextAnchor::before(OpId::new(peer, 1)),
                end: TextAnchor::after(OpId::new(peer, 7)),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 12),
                timestamp: HlcTimestamp::new(2, 0, peer.0),
                kind: ORIGIN_KIND,
                value: Some(CrdtValue::U32(1)),
                start: TextAnchor::before(OpId::new(peer, 9)),
                end: TextAnchor::after(OpId::new(peer, 10)),
            },
        },
    ];
    assert!(
        !names_its_origin(&gap_earlier_char_anchor, ORIGIN_KIND),
        "out-of-chain gap seq anchor must be rejected"
    );

    // (c) Fill chain must never be extended by a subsequent Insert.
    let fill_plus_insert = vec![
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Fill {
                op: OpId::new(peer, 5),
                parts: vec![nativeview_crdt::text::TextFill {
                    span: IdSpan::new(OpId::new(peer, 1), 2),
                    text: "AB".into(),
                }],
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 6),
                parent: Some(OpId::new(peer, 2)),
                side: TextSide::Right,
                body: TextBody::Text("CD".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 9),
                timestamp: HlcTimestamp::new(1, 0, peer.0),
                kind: ORIGIN_KIND,
                value: Some(CrdtValue::U32(1)),
                start: TextAnchor::before(OpId::new(peer, 1)),
                end: TextAnchor::after(OpId::new(peer, 7)),
            },
        },
    ];
    assert!(
        !names_its_origin(&fill_plus_insert, ORIGIN_KIND),
        "Insert must not extend a Fill chain"
    );

    // (d) Near-u64::MAX insert seq must return false cleanly with zero overflow panic.
    let overflow_insert = vec![CrdtRecord::Text {
        namespace: ns,
        text_id,
        op: TextOp::Insert {
            id: OpId::new(peer, u64::MAX - 1),
            parent: None,
            side: TextSide::Right,
            body: TextBody::Text("ABC".into()),
        },
    }];
    assert!(!names_its_origin(&overflow_insert, ORIGIN_KIND));
}

#[test]
fn pass2_p0_2_shifted_interior_kind_does_not_overwrite_later_kind() {
    // Test both peer orderings so whichever peer's concurrent entries land earlier in RGA
    // exercises the exact shifted non-tail path (`rga_pos > prev_len` yet `rga_pos < last_old_pos`).
    let mut hit_shifted_interior = false;
    for (local, remote) in [(0usize, 1usize), (1usize, 0usize)] {
        let mut desk = Desk::with(2, &["B0", "B1"]);
        let b0 = desk.blocks(local)[0].id;
        let b1 = desk.blocks(local)[1].id;

        let remote_sid = desk.people[remote].sid;
        desk.hub.partition(remote_sid);

        // Local sets B0 kind to "heading" -> [New(B0), New(B1), Kind(B0, "heading")] (prev_len=3).
        desk.act(local, |e, c, now| e.set_kind(c, now, b0, "heading"));
        let prev_len = desk
            .client(local)
            .doc()
            .read_rga(DOC)
            .expect("rga")
            .visible_ids()
            .len();
        let mut tracked = Structure::read(desk.client(local).doc(), DOC);

        // Remote concurrently adds 2 blocks + Kind(B0, "quote").
        let r0 = desk.act(remote, |e, c, now| {
            e.insert_block(c, now, Some(b1), TEXT, "R0")
        });
        let _r1 = desk.act(remote, |e, c, now| {
            e.insert_block(c, now, Some(r0), TEXT, "R1")
        });
        desk.act(remote, |e, c, now| e.set_kind(c, now, b0, "quote"));

        desk.hub.heal(remote_sid);
        desk.sync();

        let vis = desk
            .client(local)
            .doc()
            .read_rga(DOC)
            .expect("rga")
            .visible_ids();
        assert_eq!(vis.len(), prev_len + 3);
        let cold = Structure::read(desk.client(local).doc(), DOC);
        if cold.blocks[cold.block_of(b0).expect("b0")].kind == "heading" {
            // Remote's 3 entries landed strictly before local's Kind("heading"), shifting
            // Kind("quote") to pos 5 > prev_len (3) while still < last_old_pos (6)!
            hit_shifted_interior = true;
        }
        tracked.update(desk.client(local).doc(), DOC);
        assert_eq!(tracked.blocks, cold.blocks, "tracked vs cold blocks");
        assert_matches_cold(&desk, local, "local editor after shifted interior kind");
        desk.check();
    }
    assert!(
        hit_shifted_interior,
        "at least one peer ordering must exercise shifted interior Kind before later Kind"
    );
}

#[test]
fn pass2_p0_3_split_with_multiple_followers_matches_cold_read() {
    let mut desk = Desk::with(1, &[]);
    let b0 = desk.act(0, |e, c, now| e.insert_block(c, now, None, TEXT, "AB"));
    let _b1 = desk.act(0, |e, c, now| e.insert_block(c, now, Some(b0), TEXT, "One"));
    desk.act(0, |e, c, now| {
        e.delete(c, now, Position::new(b0, 1), Position::new(b0, 2), false)
    });
    let _b2 = desk.act(0, |e, c, now| e.insert_block(c, now, Some(b0), TEXT, "Two"));
    desk.act(0, |e, c, now| {
        e.insert_text(c, now, Position::new(b0, 1), "C", false)
    });

    let mut tracked = Structure::read(desk.client(0).doc(), DOC);
    desk.act(0, |e, c, now| e.split(c, now, Position::new(b0, 1), None));

    tracked.update(desk.client(0).doc(), DOC);
    let cold = Structure::read(desk.client(0).doc(), DOC);
    assert_eq!(tracked.blocks, cold.blocks, "tracked split order mismatch");
    assert_matches_cold(&desk, 0, "editor split with 2 followers");
    assert_eq!(desk.texts(0), vec!["A", "C", "One", "Two"]);
}

#[test]
fn pass2_p0_4_move_joined_block_with_concurrent_split_preserves_companion() {
    let mut desk = Desk::with(2, &["Hello", "WorldFoo", "End"]);
    let blks = desk.blocks(0);
    let (b0, b1, b2) = (blks[0].id, blks[1].id, blks[2].id);
    desk.act(0, |e, c, now| e.join_with_previous(c, now, b1));
    desk.sync();
    assert_eq!(desk.texts(0), vec!["HelloWorldFoo", "End"]);

    let mut tracked_a = Structure::read(desk.client(0).doc(), DOC);
    let mut tracked_b = Structure::read(desk.client(1).doc(), DOC);
    let sid1 = desk.people[1].sid;
    desk.hub.partition(sid1);

    // Concurrently: Alice splits B0 inside joined B1 ("HelloWorld" | "Foo"), Bob moves B0 behind B2.
    desk.act(0, |e, c, now| e.split(c, now, Position::new(b0, 10), None));
    desk.act(1, |e, c, now| e.move_block(c, now, b0, Some(b2)));

    tracked_a.update(desk.client(0).doc(), DOC);
    tracked_b.update(desk.client(1).doc(), DOC);
    desk.hub.heal(sid1);
    desk.sync();

    tracked_a.update(desk.client(0).doc(), DOC);
    tracked_b.update(desk.client(1).doc(), DOC);
    let cold_a = Structure::read(desk.client(0).doc(), DOC);
    let cold_b = Structure::read(desk.client(1).doc(), DOC);
    assert_eq!(tracked_a.blocks, cold_a.blocks, "peer 0 tracked vs cold");
    assert_eq!(tracked_b.blocks, cold_b.blocks, "peer 1 tracked vs cold");
    assert_matches_cold(&desk, 0, "peer 0 editor after concurrent split+move");
    assert_matches_cold(&desk, 1, "peer 1 editor after concurrent split+move");
    desk.check();
    assert_eq!(desk.texts(0), vec!["End", "HelloWorld", "Foo"]);
}

#[test]
fn pass2_p1_1_join_multi_segment_rear_with_replaced_segment_updates_homes() {
    let mut desk = Desk::with(2, &["A", "B", "Pay 14 days"]);
    let blks = desk.blocks(0);
    let (b0, b1, b2) = (blks[0].id, blks[1].id, blks[2].id);
    let p = passage(&desk, 0, Position::new(b2, 4), Position::new(b2, 6));
    desk.act(0, |e, c, now| e.rewrite(c, now, &p, "30"));
    desk.act(0, |e, c, now| e.join_with_previous(c, now, b2));
    desk.sync();
    let r2 = desk.structure(0).replaced[0];

    let mut tracked_a = Structure::read(desk.client(0).doc(), DOC);
    let mut tracked_b = Structure::read(desk.client(1).doc(), DOC);
    let sid1 = desk.people[1].sid;
    desk.hub.partition(sid1);

    // Concurrently: Alice inserts B_mid behind B0 while Bob joins B1 (holding R2) onto B0.
    let _b_mid = desk.act(0, |e, c, now| e.insert_block(c, now, Some(b0), TEXT, "Mid"));
    desk.act(1, |e, c, now| e.join_with_previous(c, now, b1));

    tracked_a.update(desk.client(0).doc(), DOC);
    tracked_b.update(desk.client(1).doc(), DOC);
    desk.hub.heal(sid1);
    desk.sync();

    tracked_a.update(desk.client(0).doc(), DOC);
    tracked_b.update(desk.client(1).doc(), DOC);
    let cold_a = Structure::read(desk.client(0).doc(), DOC);
    let cold_b = Structure::read(desk.client(1).doc(), DOC);
    assert_eq!(tracked_a.block_of(r2), cold_a.block_of(r2));
    assert_eq!(tracked_b.block_of(r2), cold_b.block_of(r2));
    assert_eq!(desk.structure(0).block_of(r2), cold_a.block_of(r2));
    assert_eq!(desk.structure(1).block_of(r2), cold_b.block_of(r2));
    assert_eq!(cold_a.block_of(r2), cold_a.block_of(b0));
    desk.check();
}

#[test]
fn pass2_p2_1_wider_choose_none_does_not_shadow_active_front_rewrite_p9() {
    let mut desk = Desk::with(3, &["Pay 14 days."]);
    let b = desk.blocks(0)[0].id;
    // Create a wider settled Choose(None) span `A_big` over "14 days" via contested suggestion.
    let p_big = passage(&desk, 0, Position::new(b, 4), Position::new(b, 11));
    let sug_big = desk.act(0, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::Rewrite {
                passage: p_big,
                text: RichText::new("30 weeks"),
            }],
        )
    });
    desk.sync();
    desk.act(1, |e, c, now| e.accept(c, now, &[sug_big], Keep::New));
    desk.act(2, |e, c, now| e.decline(c, now, &[sug_big]));
    desk.sync();
    let big_open_id = desk.blocks(0)[0].open[0].id;
    desk.act(0, |e, c, now| e.choose(c, now, big_open_id, None));
    desk.sync();
    assert_eq!(desk.texts(0), vec!["Pay 14 days."]);

    // Now concurrently: A rewrites "14" -> "21", B rewrites " days" -> " months", C types "0"
    // between "14" and " days". Wider settled `A_big` must NOT shadow active front `A`!
    let p_a = passage(&desk, 0, Position::new(b, 4), Position::new(b, 6));
    let p_b = passage(&desk, 1, Position::new(b, 6), Position::new(b, 11));
    desk.act(0, |e, c, now| e.rewrite(c, now, &p_a, "21"));
    desk.act(1, |e, c, now| e.rewrite(c, now, &p_b, " months"));
    desk.act(2, |e, c, now| {
        e.insert_text(c, now, Position::new(b, 6), "0", false)
    });
    desk.sync();
    desk.check();

    let blks = desk.blocks(0);
    assert_eq!(blks[0].open.len(), 1, "B must stay clamped against A");
    let open_a_id = blks[0].open[0].id;
    desk.act(0, |e, c, now| e.choose(c, now, open_a_id, None));
    desk.sync();
    desk.check();
    assert_eq!(desk.texts(0), vec!["Pay 140 months."]);
}

#[test]
fn pass2_p2_2_choose_open_new_deactivates_superseded_choose_entries() {
    let mut desk = Desk::with(3, &["Base"]);
    let b0 = desk.blocks(0)[0].id;
    let sug = desk.act(0, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::Insert {
                after: Some(b0),
                blocks: vec![(TEXT.into(), RichText::new("Clause"))],
            }],
        )
    });
    desk.sync();

    // Contested insert -> open block `{ "Clause" | "" }`.
    desk.act(0, |e, c, now| e.withdraw(c, now, &[sug]));
    desk.act(1, |e, c, now| e.accept(c, now, &[sug], Keep::New));
    desk.sync();
    let passage_id = desk.blocks(1)[1].open[0].id;
    let own_text_key = desk.blocks(1)[1].id.text_key();

    // Partition Peer 2 so it writes foreign text into the block while Peer 1 chooses None.
    let sid2 = desk.people[2].sid;
    desk.hub.partition(sid2);
    desk.act(1, |e, c, now| e.choose(c, now, passage_id, None));
    desk.sync();
    assert_eq!(desk.texts(1), vec!["Base"]);

    // Peer 2 adds foreign text to the proposed block, then heals -> block reopens!
    desk.now += 1;
    desk.hub
        .client_mut(sid2)
        .expect("peer 2")
        .edit_text(
            own_text_key,
            &TextCommand::Insert { at: 0, text: "!" },
            desk.now,
        )
        .expect("foreign text");
    desk.hub.heal(sid2);
    desk.sync();
    assert_eq!(desk.blocks(2).len(), 2);
    assert_eq!(desk.blocks(2)[1].open.len(), 1);

    // Partition Peer 0 before Peer 2 chooses Some(passage_id), so Peer 0 can concurrently choose
    // None and contest it again after Peer 2's Choose(Some) supersedes Peer 1's Choose(None).
    let sid0 = desk.people[0].sid;
    desk.hub.partition(sid0);
    desk.act(2, |e, c, now| e.choose(c, now, passage_id, Some(passage_id)));
    desk.act(0, |e, c, now| e.choose(c, now, passage_id, None));
    desk.hub.heal(sid0);
    desk.sync();
    desk.check();

    let blks = desk.blocks(2);
    let open = blks[1]
        .open
        .first()
        .expect("re-contested inserted block must be open");
    let peer1_id = PeerId::new(2);
    assert!(
        !open.versions[1].chosen_by().contains(&peer1_id),
        "superseded Choose(None) peer must be excluded from chosen_by: {:?}",
        open.versions[1].chosen_by()
    );
    assert!(
        open.versions[1].chosen_by().contains(&PeerId::new(1)),
        "current concurrent Choose(None) peer must be included: {:?}",
        open.versions[1].chosen_by()
    );
}

// =============================================================================
// Pass 3 Adversarial Review Regression Tests (`slot_followers` + `apply_join`)
// =============================================================================

#[test]
fn pass3_trigger1_split_with_reparented_follower_then_join_back_matches_cold_read() {
    let mut desk = Desk::with(1, &[]);
    let b0 = desk.act(0, |e, c, now| e.insert_block(c, now, None, TEXT, "AB"));
    let _b1 = desk.act(0, |e, c, now| e.insert_block(c, now, Some(b0), TEXT, "One"));
    desk.act(0, |e, c, now| {
        e.delete(c, now, Position::new(b0, 1), Position::new(b0, 2), false)
    });
    let _b2 = desk.act(0, |e, c, now| e.insert_block(c, now, Some(b0), TEXT, "Two"));
    desk.act(0, |e, c, now| {
        e.insert_text(c, now, Position::new(b0, 1), "C", false)
    });
    let rear_pos = desk.act(0, |e, c, now| e.split(c, now, Position::new(b0, 1), None));
    assert_eq!(desk.texts(0), vec!["A", "C", "One", "Two"]);

    let mut tracked = Structure::read(desk.client(0).doc(), DOC);
    desk.act(0, |e, c, now| e.join_with_previous(c, now, rear_pos.block));

    tracked.update(desk.client(0).doc(), DOC);
    let cold = Structure::read(desk.client(0).doc(), DOC);
    assert_eq!(tracked.blocks, cold.blocks, "tracked vs cold after join");
    assert_matches_cold(&desk, 0, "editor vs cold after join of reparented rear");
    assert_eq!(desk.texts(0), vec!["AC", "Two", "One"]);
}

#[test]
fn pass3_trigger2_cold_read_preserves_reparented_followers_across_second_split() {
    let mut desk = Desk::with(1, &[]);
    let b0 = desk.act(0, |e, c, now| e.insert_block(c, now, None, TEXT, "ABDE"));
    let _b1 = desk.act(0, |e, c, now| e.insert_block(c, now, Some(b0), TEXT, "One"));
    let rear1_pos = desk.act(0, |e, c, now| e.split(c, now, Position::new(b0, 2), None));
    let rear1 = rear1_pos.block;

    // Materialize a cold `Structure::read` so `from_full_read` must populate `slot_followers`
    // with `B1("One")` reparented onto `rear1`.
    let mut tracked = Structure::read(desk.client(0).doc(), DOC);

    desk.act(0, |e, c, now| {
        e.delete(c, now, Position::new(rear1, 1), Position::new(rear1, 2), false)
    });
    let _b2 = desk.act(0, |e, c, now| {
        e.insert_block(c, now, Some(rear1), TEXT, "Two")
    });
    desk.act(0, |e, c, now| {
        e.insert_text(c, now, Position::new(rear1, 1), "F", false)
    });
    tracked.update(desk.client(0).doc(), DOC);

    desk.act(0, |e, c, now| e.split(c, now, Position::new(rear1, 1), None));

    tracked.update(desk.client(0).doc(), DOC);
    let cold = Structure::read(desk.client(0).doc(), DOC);
    assert_eq!(tracked.blocks, cold.blocks, "tracked vs cold on split2");
    assert_matches_cold(&desk, 0, "editor vs cold on split2 after cold read");
    assert_eq!(desk.texts(0), vec!["AB", "D", "F", "One", "Two"]);
}

#[test]
fn pass3_trigger3_transitive_join_breaks_split_off_chain_and_matches_cold_read() {
    // `b0("AE")` -> `b1("One")` behind `'E'` -> delete `'E'` -> `b2("Two")` behind `'A'` ->
    // insert `"BD"` at 1 -> split into `b0("A")`, `rear1("BD")` (0 direct followers), `rear2("")`
    // (holds deleted `'E'`, so `b1` is reparented onto `rear2`). Insert `b_other("Mid")` behind
    // `b0` (landing directly before `rear1`), then join `rear1` onto `b_other`: `head(rear1)`
    // becomes `b_other != b0`, breaking `Builder::split_off(b0, rear2)` and un-reparenting `b1`
    // back onto `b0` (behind `b2`)!
    let mut desk = Desk::with(1, &[]);
    let b0 = desk.act(0, |e, c, now| e.insert_block(c, now, None, TEXT, "AE"));
    let _b1 = desk.act(0, |e, c, now| e.insert_block(c, now, Some(b0), TEXT, "One"));
    desk.act(0, |e, c, now| {
        e.delete(c, now, Position::new(b0, 1), Position::new(b0, 2), false)
    });
    let _b2 = desk.act(0, |e, c, now| e.insert_block(c, now, Some(b0), TEXT, "Two"));
    desk.act(0, |e, c, now| {
        e.insert_text(c, now, Position::new(b0, 1), "BD", false)
    });
    let rear1 = desk
        .act(0, |e, c, now| e.split(c, now, Position::new(b0, 1), None))
        .block;
    let _rear2 = desk
        .act(0, |e, c, now| e.split(c, now, Position::new(rear1, 2), None))
        .block;
    let _b_other = desk.act(0, |e, c, now| {
        e.insert_block(c, now, Some(b0), TEXT, "Mid")
    });
    assert_eq!(desk.texts(0), vec!["A", "Mid", "BD", "", "One", "Two"]);

    let mut tracked = Structure::read(desk.client(0).doc(), DOC);
    desk.act(0, |e, c, now| e.join_with_previous(c, now, rear1));

    tracked.update(desk.client(0).doc(), DOC);
    let cold_after = Structure::read(desk.client(0).doc(), DOC);
    assert_eq!(
        tracked.blocks, cold_after.blocks,
        "tracked vs cold after transitive split-chain join"
    );
    assert_matches_cold(&desk, 0, "editor vs cold after transitive split-chain join");
    assert_eq!(desk.texts(0), vec!["A", "MidBD", "", "Two", "One"]);
}
