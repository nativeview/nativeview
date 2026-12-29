//! Full §3.4 Statements verification matrix: every row P1–P24, the 5 extra rows below P24,
//! `names_its_origin`, `is_in_open_passage`, `Editor::missing_text`, and `SyncClient::request_text`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nativeview_crdt::CrdtValue;
use nativeview_crdt::text::{IdSpan, PassageState};
use nativeview_editor::{
    Edit, EditorError, Fragment, FragmentBlock, Id, Keep, Position, RichText, Structure,
    SuggestionStatus, is_in_open_passage, names_its_origin,
};
use nativeview_sync::{
    CrdtRecord, PeerId, PeerPrincipal, People, RoomPolicy, StateKey, SyncDoc, SyncRejectReason,
};

use super::harness::{BOLD, COMMENT, DOC, DRAFT, Desk, TEXT};
use super::rewrites::{open_passage, passage, redo, rewrite, seen, type_behind, undo};

const SENTENCE: &str = "Payment is due within 14 days.";
const YES: CrdtValue = CrdtValue::Bool(true);

fn open_ids<P: RoomPolicy>(desk: &Desk<P>, who: usize) -> Vec<Id> {
    desk.structure(who)
        .suggestions
        .into_iter()
        .flat_map(|s| s.parts)
        .map(|p| p.id)
        .collect()
}

/// P1: A inserts "30", B inserts "7 working" at one place -> {30 | 7 working};
/// the second of two suggestions at the same caret is `Changed` once the first is accepted.
#[test]
fn p1_concurrent_insertions_at_one_place_conflict_and_mark_second_suggestion_changed() {
    let mut desk = Desk::with(2, &[SENTENCE]);
    let caret = {
        let at = desk.behind(0, "within");
        desk.people[0]
            .editor
            .passage(desk.client(0).doc(), at, at)
            .expect("caret")
    };
    let sid1 = desk.people[1].sid;
    desk.hub.partition(sid1);
    desk.act(0, |e, c, now| e.rewrite(c, now, &caret, " 30"));
    desk.act(1, |e, c, now| e.rewrite(c, now, &caret, " 7 working"));
    desk.hub.heal(sid1);
    desk.sync();
    desk.check();
    assert_eq!(
        seen(&desk, 0),
        ["Payment is due within{ 30| 7 working} 14 days."]
    );

    // Two suggestions at the same caret: accepting the first makes the second `Changed`.
    let mut desk = Desk::with(2, &[SENTENCE]);
    let at = desk.behind(0, "within");
    let c0 = desk.people[0]
        .editor
        .passage(desk.client(0).doc(), at, at)
        .expect("caret");
    let p1 = desk.act(0, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::Rewrite {
                passage: c0.clone(),
                text: " 30".into(),
            }],
        )
    });
    let p2 = desk.act(1, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::Rewrite {
                passage: c0,
                text: " 7 working".into(),
            }],
        )
    });
    desk.sync();
    desk.act(0, |e, c, now| e.accept(c, now, &[p1], Keep::New));
    desk.sync();
    let part2 = desk
        .structure(1)
        .suggestions
        .into_iter()
        .flat_map(|s| s.parts)
        .find(|p| p.id == p2)
        .expect("part2");
    assert_eq!(part2.state, PassageState::Changed);
}

/// P2: A: "14" -> "30", B inserts "0" behind or inside "14" -> {30 | 140}, {30 | 104}.
#[test]
fn p2_typing_behind_or_inside_replaced_passage_opens_both_versions() {
    for (behind, expected) in [
        ("14", "Payment is due within {140|30} days."),
        ("1", "Payment is due within {104|30} days."),
    ] {
        let mut desk = Desk::with(2, &[SENTENCE]);
        let sid1 = desk.people[1].sid;
        desk.hub.partition(sid1);
        rewrite(&mut desk, 0, "14", "30");
        type_behind(&mut desk, 1, behind, "0");
        desk.hub.heal(sid1);
        desk.sync();
        desk.check();
        assert_eq!(seen(&desk, 0), [expected]);
    }
}

/// P3: A: "14" -> "30". B, knowing it: "within 30 days" -> "at once". A undoes ->
/// {at once | within 14 days}.
#[test]
fn p3_undoing_inner_rewrite_below_outer_rewrite_brings_old_words_inside_outer_place() {
    let mut desk = Desk::with(2, &[SENTENCE]);
    rewrite(&mut desk, 0, "14", "30");
    desk.sync();
    rewrite(&mut desk, 1, "within 30 days", "at once");
    desk.sync();
    assert_eq!(seen(&desk, 0), ["Payment is due at once."]);

    undo(&mut desk, 0);
    desk.sync();
    desk.check();
    assert_eq!(
        seen(&desk, 0),
        ["Payment is due {at once|within 14 days}."]
    );

    // Choosing either version works cleanly and is undoable.
    let open = desk.blocks(0)[0].open[0].clone();
    let v_at_once = open
        .versions
        .iter()
        .find(|v| v.text(desk.client(0).doc()).0 == "at once")
        .expect("at once")
        .id;
    desk.act(1, |e, c, now| e.choose(c, now, open.id, v_at_once));
    desk.sync();
    assert_eq!(seen(&desk, 0), ["Payment is due at once."]);
    undo(&mut desk, 1);
    desk.sync();
    assert_eq!(
        seen(&desk, 0),
        ["Payment is due {at once|within 14 days}."]
    );
    desk.act(1, |e, c, now| e.choose(c, now, open.id, None));
    desk.sync();
    assert_eq!(seen(&desk, 0), [SENTENCE]);
}

/// P4 (both rows):
/// - A accepts "30", B types " working" behind it, A undoes -> {30 working | 14}, B in authors().
/// - A accepts block "Clause.", B writes in it and adds "B's block" behind it, A undoes ->
///   {Clause. B's words | } where it was, "B's block" right behind it.
#[test]
fn p4_undoing_accepted_rewrite_and_block_keeps_others_words_as_open_passages() {
    let mut desk = Desk::with(3, &["a", SENTENCE, "z"]);
    let p = passage(&desk, 0, "14");
    let p_rw = desk.act(0, |e, c, now| {
        e.suggest(c, now, &[Edit::Rewrite { passage: p, text: "30".into() }])
    });
    let after_a = desk.id(0, "a");
    let p_blk = desk.act(0, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::Insert {
                after: Some(after_a),
                blocks: vec![(TEXT.into(), "Clause.".into())],
            }],
        )
    });
    desk.sync();
    desk.act(1, |e, c, now| e.accept(c, now, &[p_rw, p_blk], Keep::New));
    desk.sync();

    type_behind(&mut desk, 2, "30", " working");
    type_behind(&mut desk, 2, "Clause.", " B's words");
    let clause_id = desk.id(2, "Clause.");
    desk.act(2, |e, c, now| {
        e.insert_block(c, now, Some(clause_id), TEXT, "B's block")
    });
    desk.sync();

    undo(&mut desk, 1);
    desk.sync();
    desk.check();
    assert_eq!(
        seen(&desk, 0),
        [
            "a",
            "{|Clause. B's words}",
            "B's block",
            "Payment is due within {14|30 working} days.",
            "z"
        ]
    );
    // Verify B (PeerId(3)) is among authors of "30 working" and "Clause. B's words".
    let blocks = desk.blocks(0);
    let blk_v = &blocks[1].open[0].versions[0];
    assert!(blk_v.authors().contains(&PeerId::new(3)), "{blk_v:?}");
    let rw_v = blocks[3].open[0]
        .versions
        .iter()
        .find(|v| v.id.is_some())
        .expect("rw version");
    assert!(rw_v.authors().contains(&PeerId::new(3)), "{rw_v:?}");

    // Choosing None on the open block removes it while "B's block" stays right after "a".
    let blk_open = blocks[1].open[0].id;
    desk.act(2, |e, c, now| e.choose(c, now, blk_open, None));
    desk.sync();
    desk.check();
    assert_eq!(
        seen(&desk, 0),
        [
            "a",
            "B's block",
            "Payment is due within {14|30 working} days.",
            "z"
        ]
    );
}

/// P5: Passage over two joined parts, then somebody parts them there -> `Changed`.
/// Accepted -> {1+2 | one} in the first block, " two omega" untouched in the second.
#[test]
fn p5_passage_over_joined_parts_after_parting_is_changed_and_leaves_second_block_untouched() {
    let mut desk = Desk::with(2, &["one", " two omega"]);
    let second = desk.id(0, " two omega");
    desk.act(0, |e, c, now| e.join_with_previous(c, now, second));
    desk.sync();
    assert_eq!(seen(&desk, 0), ["one two omega"]);

    let p = passage(&desk, 0, "one two");
    let pid = desk.act(0, |e, c, now| {
        e.suggest(c, now, &[Edit::Rewrite { passage: p, text: "1+2".into() }])
    });
    desk.sync();

    // B parts them at the seam ("one" | " two omega").
    let seam = desk.behind(1, "one");
    desk.act(1, |e, c, now| e.split(c, now, seam, None));
    desk.sync();
    assert_eq!(seen(&desk, 0), ["one", " two omega"]);
    assert_eq!(
        desk.structure(0).suggestions[0].parts[0].state,
        PassageState::Changed
    );

    // Accept while parted: Block 0 gets {1+2 | one}, Block 1 stays " two omega" untouched!
    desk.act(0, |e, c, now| e.accept(c, now, &[pid], Keep::New));
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 0), ["{1+2|one}", " two omega"]);
}

/// P6: A and B write "30", one bold or as a program -> {30 | **30**}.
/// Collapses once only if words, formatting, AND origin are identical.
#[test]
fn p6_identical_words_with_different_formatting_or_origin_stay_open() {
    // Plain vs Bold -> open.
    let mut desk = Desk::with(2, &[SENTENCE]);
    let sid1 = desk.people[1].sid;
    desk.hub.partition(sid1);
    let p0 = passage(&desk, 0, "14");
    let p1 = passage(&desk, 1, "14");
    desk.act(0, |e, c, now| e.rewrite(c, now, &p0, "30"));
    desk.act(1, |e, c, now| {
        let bold = RichText::new("30").with_mark_everywhere(BOLD, YES);
        e.rewrite(c, now, &p1, bold)
    });
    desk.hub.heal(sid1);
    desk.sync();
    desk.check();
    assert_eq!(desk.blocks(0)[0].open.len(), 1);
    assert_eq!(seen(&desk, 0), ["Payment is due within {30|30} days."]);

    // Human vs Origin mark -> open.
    let mut desk = Desk::with(2, &[SENTENCE]);
    let sid1 = desk.people[1].sid;
    desk.hub.partition(sid1);
    let p0 = passage(&desk, 0, "14");
    let p1 = passage(&desk, 1, "14");
    desk.act(0, |e, c, now| e.rewrite(c, now, &p0, "30"));
    desk.act(1, |e, c, now| {
        let bot = RichText::new("30").with_mark_everywhere(DRAFT, CrdtValue::U32(1));
        e.rewrite(c, now, &p1, bot)
    });
    desk.hub.heal(sid1);
    desk.sync();
    desk.check();
    assert_eq!(desk.blocks(0)[0].open.len(), 1);

    // Same words + same bold formatting (no origin) -> collapses once!
    let mut desk = Desk::with(2, &[SENTENCE]);
    let sid1 = desk.people[1].sid;
    desk.hub.partition(sid1);
    let p0 = passage(&desk, 0, "14");
    let p1 = passage(&desk, 1, "14");
    for (who, p) in [(0, p0), (1, p1)] {
        desk.act(who, |e, c, now| {
            let bold = RichText::new("30").with_mark_everywhere(BOLD, YES);
            e.rewrite(c, now, &p, bold)
        });
    }
    desk.hub.heal(sid1);
    desk.sync();
    desk.check();
    assert!(desk.blocks(0)[0].open.is_empty());
    assert_eq!(seen(&desk, 0), ["Payment is due within 30 days."]);
}

/// P7 (all 6 rows) & P20: concurrent choices, accept vs decline, Keep::New vs Keep::After,
/// concurrent Keep::After single joint, and undo restoring disagreement.
#[test]
fn p7_and_p20_concurrent_decisions_and_keep_modes() {
    // Row 1: A chooses "30", B chooses "7 working" -> {30 (A) | 7 working (B)}, NO "14".
    let mut desk = Desk::with(3, &[SENTENCE]);
    let sid1 = desk.people[1].sid;
    desk.hub.partition(sid1);
    rewrite(&mut desk, 0, "14", "30");
    rewrite(&mut desk, 1, "14", "7 working");
    desk.hub.heal(sid1);
    desk.sync();
    let open = desk.blocks(0)[0].open[0].clone();
    let v30 = open
        .versions
        .iter()
        .find(|v| v.text(desk.client(0).doc()).0 == "30")
        .expect("30")
        .id;
    let v7 = open
        .versions
        .iter()
        .find(|v| v.text(desk.client(0).doc()).0 == "7 working")
        .expect("7 working")
        .id;
    desk.hub.partition(sid1);
    desk.act(0, |e, c, now| e.choose(c, now, open.id, v30));
    desk.act(1, |e, c, now| e.choose(c, now, open.id, v7));
    desk.hub.heal(sid1);
    desk.sync();
    desk.check();
    let contested = desk.blocks(2)[0].open[0].clone();
    assert_eq!(contested.versions.len(), 2, "must not expose 14 as 3rd version");
    assert_eq!(seen(&desk, 2), ["Payment is due within {30|7 working} days."]);
    let c30 = contested.versions.iter().find(|v| v.id == v30).expect("30");
    let c7 = contested.versions.iter().find(|v| v.id == v7).expect("7");
    assert_eq!(c30.chosen_by(), &[PeerId::new(1)]);
    assert_eq!(c7.chosen_by(), &[PeerId::new(2)]);

    // Peer 3 resolves for "30", then undoes -> exact disagreement returns with both names!
    desk.act(2, |e, c, now| e.choose(c, now, contested.id, v30));
    desk.sync();
    assert_eq!(seen(&desk, 0), ["Payment is due within 30 days."]);
    undo(&mut desk, 2);
    desk.sync();
    desk.check();
    let back = desk.blocks(0)[0].open[0].clone();
    assert_eq!(back.versions.len(), 2);
    assert_eq!(
        back.versions.iter().find(|v| v.id == v30).expect("30").chosen_by(),
        &[PeerId::new(1)]
    );
    assert_eq!(
        back.versions.iter().find(|v| v.id == v7).expect("7").chosen_by(),
        &[PeerId::new(2)]
    );

    // Row 2: A chooses "30", B chooses typed "140" -> {30 (A) | 140 (B)}.
    let mut desk = Desk::with(2, &[SENTENCE]);
    let sid1 = desk.people[1].sid;
    desk.hub.partition(sid1);
    rewrite(&mut desk, 0, "14", "30");
    type_behind(&mut desk, 1, "14", "0");
    desk.hub.heal(sid1);
    desk.sync();
    let open = desk.blocks(0)[0].open[0].clone();
    let v30 = open.versions.iter().find(|v| v.id.is_some()).expect("30").id;
    desk.hub.partition(sid1);
    desk.act(0, |e, c, now| e.choose(c, now, open.id, v30));
    desk.act(1, |e, c, now| e.choose(c, now, open.id, None));
    desk.hub.heal(sid1);
    desk.sync();
    desk.check();
    let contested = desk.blocks(0)[0].open[0].clone();
    assert_eq!(seen(&desk, 0), ["Payment is due within {140|30} days."]);
    assert_eq!(
        contested.versions.iter().find(|v| v.id == v30).expect("30").chosen_by(),
        &[PeerId::new(1)]
    );
    assert_eq!(
        contested.versions.iter().find(|v| v.id.is_none()).expect("140").chosen_by(),
        &[PeerId::new(2)]
    );

    // Row 3: Both choose the same -> settled cleanly.
    let mut desk = Desk::with(2, &[SENTENCE]);
    let sid1 = desk.people[1].sid;
    desk.hub.partition(sid1);
    rewrite(&mut desk, 0, "14", "30");
    rewrite(&mut desk, 1, "14", "7 working");
    desk.hub.heal(sid1);
    desk.sync();
    let open = desk.blocks(0)[0].open[0].clone();
    let v30 = open
        .versions
        .iter()
        .find(|v| v.text(desk.client(0).doc()).0 == "30")
        .expect("30")
        .id;
    desk.hub.partition(sid1);
    desk.act(0, |e, c, now| e.choose(c, now, open.id, v30));
    desk.act(1, |e, c, now| e.choose(c, now, open.id, v30));
    desk.hub.heal(sid1);
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 0), ["Payment is due within 30 days."]);

    // Row 4: A accepts, B declines -> {30 (A) | 14 (B)}, Contested.
    let mut desk = Desk::with(3, &[SENTENCE]);
    let p = passage(&desk, 0, "14");
    let pid = desk.act(0, |e, c, now| {
        e.suggest(c, now, &[Edit::Rewrite { passage: p, text: "30".into() }])
    });
    desk.sync();
    let sid2 = desk.people[2].sid;
    desk.hub.partition(sid2);
    desk.act(1, |e, c, now| e.accept(c, now, &[pid], Keep::New));
    desk.act(2, |e, c, now| e.decline(c, now, &[pid]));
    desk.hub.heal(sid2);
    desk.sync();
    desk.check();
    assert_eq!(
        desk.structure(0).suggestions[0].parts[0].status,
        SuggestionStatus::Contested
    );
    let contested = desk.blocks(0)[0].open[0].clone();
    assert_eq!(seen(&desk, 0), ["Payment is due within {14|30} days."]);
    assert_eq!(
        contested.versions.iter().find(|v| v.id == Some(pid)).expect("30").chosen_by(),
        &[PeerId::new(2)]
    );
    assert_eq!(
        contested.versions.iter().find(|v| v.id.is_none()).expect("14").chosen_by(),
        &[PeerId::new(3)]
    );

    // Row 5: A accepts Keep::New, B accepts Keep::After -> {30 (A) | 14 30 (B)}.
    let mut desk = Desk::with(3, &[SENTENCE]);
    let p = passage(&desk, 0, "14");
    let pid = desk.act(0, |e, c, now| {
        e.suggest(c, now, &[Edit::Rewrite { passage: p, text: "30".into() }])
    });
    desk.sync();
    let sid2 = desk.people[2].sid;
    desk.hub.partition(sid2);
    desk.act(1, |e, c, now| e.accept(c, now, &[pid], Keep::New));
    desk.act(2, |e, c, now| e.accept(c, now, &[pid], Keep::After));
    desk.hub.heal(sid2);
    desk.sync();
    desk.check();
    let contested = desk.blocks(0)[0].open[0].clone();
    assert_eq!(seen(&desk, 0), ["Payment is due within {14 30|30} days."]);
    let v_beside = contested
        .versions
        .iter()
        .find(|v| v.text(desk.client(0).doc()).0 == "14 30")
        .expect("14 30");
    assert_eq!(v_beside.chosen_by(), &[PeerId::new(3)]);
    let v_new = contested
        .versions
        .iter()
        .find(|v| v.id == Some(pid))
        .expect("30");
    assert_eq!(v_new.chosen_by(), &[PeerId::new(2)]);
    // Choosing "14 30" settles cleanly.
    let beside_id = v_beside.id;
    desk.act(0, |e, c, now| e.choose(c, now, contested.id, beside_id));
    desk.sync();
    assert_eq!(seen(&desk, 0), ["Payment is due within 14 30 days."]);

    // Row 6: Both accept Keep::After concurrently -> single space "14 30".
    let mut desk = Desk::with(3, &[SENTENCE]);
    let p = passage(&desk, 0, "14");
    let pid = desk.act(0, |e, c, now| {
        e.suggest(c, now, &[Edit::Rewrite { passage: p, text: "30".into() }])
    });
    desk.sync();
    let sid2 = desk.people[2].sid;
    desk.hub.partition(sid2);
    desk.act(1, |e, c, now| e.accept(c, now, &[pid], Keep::After));
    desk.act(2, |e, c, now| e.accept(c, now, &[pid], Keep::After));
    desk.hub.heal(sid2);
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 0), ["Payment is due within 14 30 days."]);

    // P20: P7 for two accepted suggestions -> {30 (A) | 7 working (B)}, NO "14".
    let mut desk = Desk::with(3, &[SENTENCE]);
    let p = passage(&desk, 0, "14");
    let s1 = desk.act(0, |e, c, now| {
        e.suggest(c, now, &[Edit::Rewrite { passage: p.clone(), text: "30".into() }])
    });
    let s2 = desk.act(0, |e, c, now| {
        e.suggest(c, now, &[Edit::Rewrite { passage: p, text: "7 working".into() }])
    });
    desk.sync();
    desk.act(1, |e, c, now| e.accept(c, now, &[s1, s2], Keep::New));
    desk.sync();
    let open = desk.blocks(0)[0].open[0].clone();
    let sid2 = desk.people[2].sid;
    desk.hub.partition(sid2);
    desk.act(1, |e, c, now| e.choose(c, now, open.id, Some(s1)));
    desk.act(2, |e, c, now| e.choose(c, now, open.id, Some(s2)));
    desk.hub.heal(sid2);
    desk.sync();
    desk.check();
    assert_eq!(desk.blocks(0)[0].open[0].versions.len(), 2);
    assert_eq!(seen(&desk, 0), ["Payment is due within {30|7 working} days."]);
}

/// P8: B rewrites "long" in A's new text "30 long days", A undoes A's ->
/// {30 working days | 14 days} (no standalone locked block).
#[test]
fn p8_undoing_outer_rewrite_with_inner_rewrite_keeps_nested_version_in_place() {
    let mut desk = Desk::with(2, &[SENTENCE]);
    rewrite(&mut desk, 0, "14 days", "30 long days");
    desk.sync();
    rewrite(&mut desk, 1, "long", "working");
    desk.sync();
    assert_eq!(seen(&desk, 0), ["Payment is due within 30 working days."]);

    undo(&mut desk, 0);
    desk.sync();
    desk.check();
    assert_eq!(desk.blocks(0).len(), 1, "rewrite must never become a standalone block");
    assert_eq!(
        seen(&desk, 0),
        ["Payment is due within {14 days|30 working days}."]
    );

    // Choosing outer ("30 working days") works and undo restores the open passage.
    let open = desk.blocks(0)[0].open[0].clone();
    let v_outer = open.versions.iter().find(|v| v.id.is_some()).expect("outer").id;
    desk.act(1, |e, c, now| e.choose(c, now, open.id, v_outer));
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 0), ["Payment is due within 30 working days."]);
    undo(&mut desk, 1);
    desk.sync();
    assert_eq!(
        seen(&desk, 0),
        ["Payment is due within {14 days|30 working days}."]
    );

    // Choosing None ("14 days") drops both outer and inner cleanly.
    desk.act(1, |e, c, now| e.choose(c, now, open.id, None));
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 0), [SENTENCE]);
}

/// P9: A: "14" -> "30", B: " days" -> " weeks", C types "0" between them -> {30 | 140} weeks.
#[test]
fn p9_text_typed_between_neighboring_rewrites_belongs_to_front_place() {
    let mut desk = Desk::with(3, &[SENTENCE]);
    let p_a = passage(&desk, 0, "14");
    let p_b = passage(&desk, 1, " days");
    let sid1 = desk.people[1].sid;
    let sid2 = desk.people[2].sid;
    desk.hub.partition(sid1);
    desk.hub.partition(sid2);
    desk.act(0, |e, c, now| e.rewrite(c, now, &p_a, "30"));
    desk.act(1, |e, c, now| e.rewrite(c, now, &p_b, " weeks"));
    type_behind(&mut desk, 2, "14", "0");
    desk.hub.heal(sid1);
    desk.hub.heal(sid2);
    desk.sync();
    desk.check();
    assert_eq!(
        seen(&desk, 0),
        ["Payment is due within {140|30} weeks."]
    );
}

mod proposals;
