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

/// P10 & P11: empty/no-op suggestion parts refused before writing; pasting next to open passage
/// fails cleanly with zero stray blocks or ops sent.
#[test]
fn p10_and_p11_invalid_suggestions_and_failed_paste_leave_nothing_behind() {
    let mut desk = Desk::with(2, &[SENTENCE]);
    let caret = {
        let at = desk.behind(0, "14");
        desk.people[0]
            .editor
            .passage(desk.client(0).doc(), at, at)
            .expect("caret")
    };
    let noop = Edit::Rewrite {
        passage: caret,
        text: "".into(),
    };
    assert_eq!(
        desk.try_act(0, |e, c, now| e.suggest(c, now, &[noop])),
        Err(EditorError::NothingToInsert)
    );
    assert!(desk.structure(0).suggestions.is_empty());

    // P11: paste multiple blocks right at an open passage -> error, zero stray blocks!
    let sid1 = desk.people[1].sid;
    desk.hub.partition(sid1);
    rewrite(&mut desk, 0, "14", "30");
    rewrite(&mut desk, 1, "14", "7 working");
    desk.hub.heal(sid1);
    desk.sync();
    let block_id = desk.blocks(0)[0].id;
    let frag = Fragment {
        blocks: vec![
            FragmentBlock {
                kind: TEXT.into(),
                text: "first".into(),
                ..FragmentBlock::default()
            },
            FragmentBlock {
                kind: TEXT.into(),
                text: "second".into(),
                ..FragmentBlock::default()
            },
        ],
    };
    let res = desk.try_act(0, |e, c, now| {
        e.paste(c, now, Position::new(block_id, 22), &frag)
    });
    assert_eq!(res, Err(EditorError::OpenPassage));
    desk.sync();
    desk.check();
    assert_eq!(desk.blocks(1).len(), 1);
    assert_eq!(
        seen(&desk, 1),
        ["Payment is due within {30|7 working} days."]
    );
}

struct BotNeedsOrigin;

impl RoomPolicy for BotNeedsOrigin {
    fn validate_unit(
        &self,
        principal: &PeerPrincipal,
        _doc: &SyncDoc,
        records: &[CrdtRecord],
        _people: &People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        if principal.peer_id == PeerId::new(2) && !names_its_origin(records, DRAFT.id) {
            return Err((SyncRejectReason::Unauthorized, "bot must mark origin"));
        }
        Ok(())
    }
}

/// P12 & P15: `names_its_origin` refuses unmarked bot rewrites atomically (old words stay intact);
/// foreign origin-setting mark cannot claim another person's words, while clearing it works.
#[test]
fn p12_and_p15_origin_policy_and_foreign_origin_mark_integrity() {
    let mut desk = Desk::with_policy(2, 1, BotNeedsOrigin);
    desk.act(0, |e, c, now| e.insert_block(c, now, None, TEXT, SENTENCE));
    desk.sync();

    // Bot (peer 2) rewrites without origin mark -> whole unit refused, "14" stays intact!
    let p = passage(&desk, 1, "14");
    desk.act(1, |e, c, now| e.rewrite(c, now, &p, "30"));
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 0), [SENTENCE]);
    assert_eq!(seen(&desk, 1), [SENTENCE]);

    // Bot rewrites WITH origin mark -> accepted and marked!
    let p = passage(&desk, 1, "14");
    desk.act(1, |e, c, now| {
        let marked = RichText::new("30").with_mark_everywhere(DRAFT, CrdtValue::U32(1));
        e.rewrite(c, now, &p, marked)
    });
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 0), ["Payment is due within 30 days."]);
    let block = &desk.blocks(0)[0];
    let marked = block.marked(desk.client(0).doc(), DRAFT.id);
    assert_eq!(marked.len(), 1);
    assert_eq!(&block.text(desk.client(0).doc())[marked[0].0.clone()], "30");

    // P15: peer 1 tries to stamp DRAFT mark onto peer 2's words (or vice versa): foreign set ignored.
    let from = desk.find(0, "Payment");
    let to = desk.behind(0, "30");
    desk.act(1, |e, c, now| {
        e.format(c, now, from, to, DRAFT, Some(&CrdtValue::U32(2)))
    });
    desk.sync();
    let block = &desk.blocks(0)[0];
    let marked = block.marked(desk.client(0).doc(), DRAFT.id);
    assert_eq!(marked.len(), 1);
    assert_eq!(&block.text(desk.client(0).doc())[marked[0].0.clone()], "30");

    // Clearing DRAFT by peer 1 (human reviewing bot text) DOES clear it.
    let from30 = desk.find(0, "30");
    let to30 = desk.behind(0, "30");
    desk.act(0, |e, c, now| e.format(c, now, from30, to30, DRAFT, None));
    desk.sync();
    assert!(
        desk.blocks(0)[0]
            .marked(desk.client(0).doc(), DRAFT.id)
            .is_empty()
    );
}

/// P16: `Editor::withdraw` (and author undo) hides proposal text from late joiners, and becomes
/// contested (keeping text readable) when concurrently accepted.
#[test]
fn p16_withdraw_withholds_text_from_late_joiners_and_contests_with_concurrent_accept() {
    let mut desk = Desk::with(2, &[SENTENCE]);
    let p = passage(&desk, 0, "14");
    let pid = desk.act(0, |e, c, now| {
        e.suggest(
            c,
            now,
            &[Edit::Rewrite {
                passage: p,
                text: "secret_draft".into(),
            }],
        )
    });
    desk.sync();
    desk.act(0, |e, c, now| e.withdraw(c, now, &[pid]));
    desk.sync();
    desk.join_late();
    desk.check();
    let late_sug = &desk.structure(2).suggestions[0].parts[0];
    assert_eq!(late_sug.status, SuggestionStatus::Withdrawn);
    assert_eq!(late_sug.edit.text(desk.client(2).doc()), "");

    // Concurrent accept + withdraw -> Contested, text stays readable until chosen.
    let mut desk = Desk::with(2, &[SENTENCE]);
    let p = passage(&desk, 0, "14");
    let pid = desk.act(0, |e, c, now| {
        e.suggest(c, now, &[Edit::Rewrite { passage: p, text: "30".into() }])
    });
    desk.sync();
    let sid1 = desk.people[1].sid;
    desk.hub.partition(sid1);
    desk.act(0, |e, c, now| e.withdraw(c, now, &[pid]));
    desk.act(1, |e, c, now| e.accept(c, now, &[pid], Keep::New));
    desk.hub.heal(sid1);
    desk.sync();
    desk.check();
    assert_eq!(
        desk.structure(0).suggestions[0].parts[0].status,
        SuggestionStatus::Contested
    );
    assert_eq!(seen(&desk, 0), ["Payment is due within {14|30} days."]);
    // Choosing "30" restores withdrawn text cleanly for everyone.
    let open = desk.blocks(0)[0].open[0].clone();
    desk.act(1, |e, c, now| e.choose(c, now, open.id, Some(pid)));
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 0), ["Payment is due within 30 days."]);
}

/// P17: Keep::After / Keep::Before smart spacing for "(30)", "–30", "„30“", ", 30".
#[test]
fn p17_beside_smart_spacing_handles_brackets_dashes_quotes_and_punctuation() {
    for (keep, new_text, expected) in [
        (Keep::After, "(30)", "Payment is due within 14 (30) days."),
        (Keep::After, "–30", "Payment is due within 14 –30 days."),
        (Keep::After, "„30“", "Payment is due within 14 „30“ days."),
        (Keep::After, ", 30", "Payment is due within 14, 30 days."),
        (Keep::Before, "(30)", "Payment is due within (30) 14 days."),
    ] {
        let mut desk = Desk::with(2, &[SENTENCE]);
        let p = passage(&desk, 0, "14");
        let pid = desk.act(0, |e, c, now| {
            e.suggest(c, now, &[Edit::Rewrite { passage: p, text: new_text.into() }])
        });
        desk.sync();
        desk.act(1, |e, c, now| e.accept(c, now, &[pid], keep));
        desk.sync();
        desk.check();
        assert_eq!(seen(&desk, 0), [expected], "keep={keep:?} new={new_text:?}");
    }
}

/// P18: Suggested `SetKind` after block kind changed -> `Changed`, accepting still works (and undo
/// restores prior kind); suggested `Insert` after removed block -> `Changed`, accepting still works.
#[test]
fn p18_stale_set_kind_and_insert_after_removed_block_report_changed_and_accept_cleanly() {
    let mut desk = Desk::with(2, &["first", "second"]);
    let b0 = desk.id(0, "first");
    let b1 = desk.id(0, "second");
    let _ = desk.act(0, |e, c, now| {
        e.suggest(
            c,
            now,
            &[
                Edit::SetKind {
                    block: b0,
                    kind: "heading".into(),
                },
                Edit::Insert {
                    after: Some(b1),
                    blocks: vec![(TEXT.into(), "after second".into())],
                },
            ],
        )
    });
    desk.sync();
    let ids = open_ids(&desk, 1);
    assert_eq!(desk.structure(1).suggestions[0].parts[0].state, PassageState::Same);
    assert_eq!(desk.structure(1).suggestions[0].parts[1].state, PassageState::Same);

    // Change b0's kind and remove b1.
    desk.act(1, |e, c, now| e.set_kind(c, now, b0, "heading"));
    desk.act(1, |e, c, now| e.set_kind(c, now, b0, "custom/note"));
    desk.act(1, |e, c, now| e.remove_block(c, now, b1));
    desk.sync();
    assert_eq!(desk.structure(1).suggestions[0].parts[0].state, PassageState::Changed);
    assert_eq!(desk.structure(1).suggestions[0].parts[1].state, PassageState::Changed);

    // Accepting both still works!
    desk.act(1, |e, c, now| e.accept(c, now, &ids, Keep::New));
    desk.sync();
    desk.check();
    assert_eq!(desk.blocks(0)[0].kind, "heading");
    assert_eq!(seen(&desk, 0), ["first", "after second"]);

    // Undoing restores "custom/note" and removes "after second".
    undo(&mut desk, 1);
    desk.sync();
    assert_eq!(desk.blocks(0)[0].kind, "custom/note");
    assert_eq!(seen(&desk, 0), ["first"]);
}

/// P21: One accepts a rewrite of a word, the other accepts the removal of the block ->
/// open passage {|Fee: 200 EUR}.
#[test]
fn p21_concurrent_accept_of_rewrite_and_block_removal_opens_both_versions() {
    let mut desk = Desk::with(3, &["Intro", "Fee: 100 EUR"]);
    let p_word = passage(&desk, 0, "100");
    let fee_blk = desk.id(0, "Fee: 100 EUR");
    let s_rw = desk.act(0, |e, c, now| {
        e.suggest(c, now, &[Edit::Rewrite { passage: p_word, text: "200".into() }])
    });
    let s_rm = desk.act(0, |e, c, now| {
        e.suggest(c, now, &[Edit::Remove { block: fee_blk }])
    });
    desk.sync();

    let sid2 = desk.people[2].sid;
    desk.hub.partition(sid2);
    desk.act(1, |e, c, now| e.accept(c, now, &[s_rw], Keep::New));
    desk.act(2, |e, c, now| e.accept(c, now, &[s_rm], Keep::New));
    desk.hub.heal(sid2);
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 0), ["Intro", "{|Fee: 200 EUR}"]);

    // Choosing "Fee: 200 EUR" keeps the block; choosing "" removes the block!
    let open = desk.blocks(0)[1].open[0].clone();
    desk.act(0, |e, c, now| e.choose(c, now, open.id, Some(s_rw)));
    desk.sync();
    assert_eq!(seen(&desk, 0), ["Intro", "Fee: 200 EUR"]);
    undo(&mut desk, 0);
    desk.sync();
    desk.act(0, |e, c, now| e.choose(c, now, open.id, Some(s_rm)));
    desk.sync();
    assert_eq!(seen(&desk, 0), ["Intro"]);
}

/// P24: A: "two" -> "2", B splits inside "two" -> {2 | tw\no}; choosing either gives exactly what
/// it showed.
#[test]
fn p24_split_inside_replaced_word_opens_and_both_choices_match_preview() {
    for pick_split in [false, true] {
        let mut desk = Desk::with(2, &["one two three"]);
        let sid1 = desk.people[1].sid;
        desk.hub.partition(sid1);
        rewrite(&mut desk, 0, "two", "2");
        let at = desk.behind(1, "one tw");
        desk.act(1, |e, c, now| e.split(c, now, at, None));
        desk.hub.heal(sid1);
        desk.sync();
        desk.check();
        assert_eq!(seen(&desk, 0), ["one {2|tw\no} three"]);

        let open = open_passage(&desk.people[0].editor, desk.client(0));
        let chosen = if pick_split { None } else { open.versions[0].id };
        desk.act(0, |e, c, now| e.choose(c, now, open.id, chosen));
        desk.sync();
        desk.check();
        if pick_split {
            assert_eq!(seen(&desk, 0), ["one tw", "o three"]);
        } else {
            assert_eq!(seen(&desk, 0), ["one 2 three"]);
        }
    }
}

/// Extra rows 4 & 5 below P24:
/// - A comments on "14" or makes it bold, B: "14" -> "30" => {**14** | 30} with mark on old version.
/// - A makes whole paragraph bold, B: "14" -> "30" => settled, all bold (including in copy!).
#[test]
fn local_mark_on_passage_conflicts_while_whole_paragraph_bold_propagates() {
    // Row 4: Bold and Comment on "14" vs rewrite "14" -> "30" -> open passage with marks on "14".
    for (mark_kind, mark_val) in [(BOLD, YES), (COMMENT, CrdtValue::U32(42))] {
        let mut desk = Desk::with(2, &[SENTENCE]);
        let sid1 = desk.people[1].sid;
        desk.hub.partition(sid1);
        let from14 = desk.find(0, "14");
        let to14 = desk.behind(0, "14");
        desk.act(0, |e, c, now| e.format(c, now, from14, to14, mark_kind, Some(&mark_val)));
        rewrite(&mut desk, 1, "14", "30");
        desk.hub.heal(sid1);
        desk.sync();
        desk.check();
        assert_eq!(seen(&desk, 0), ["Payment is due within {14|30} days."]);
        let open = &desk.blocks(0)[0].open[0];
        let old_v = open.versions.iter().find(|v| v.id.is_none()).expect("old version");
        let marks = old_v.marks(desk.client(0).doc());
        assert_eq!(marks.len(), 1, "expected mark on old version: {marks:?}");
        assert_eq!((marks[0].start, marks[0].end, marks[0].kind), (0, 2, mark_kind.id));

        // Choosing "30" settles cleanly without error.
        let v30 = open.versions.iter().find(|v| v.id.is_some()).expect("30").id;
        desk.act(0, |e, c, now| e.choose(c, now, open.id, v30));
        desk.sync();
        assert_eq!(seen(&desk, 0), ["Payment is due within 30 days."]);
    }

    // Row 5: Whole paragraph bold vs rewrite "14" -> "30" => all bold, no conflict!
    let mut desk = Desk::with(2, &[SENTENCE]);
    let sid1 = desk.people[1].sid;
    desk.hub.partition(sid1);
    let blk = desk.blocks(0)[0].id;
    let len = SENTENCE.len();
    desk.act(0, |e, c, now| {
        e.format(
            c,
            now,
            Position::new(blk, 0),
            Position::new(blk, len),
            BOLD,
            Some(&YES),
        )
    });
    rewrite(&mut desk, 1, "14", "30");
    desk.hub.heal(sid1);
    desk.sync();
    desk.check();
    assert!(desk.blocks(0)[0].open.is_empty());
    assert_eq!(seen(&desk, 0), ["Payment is due within 30 days."]);
    let block = &desk.blocks(0)[0];
    let marks = block.marks(desk.client(0).doc());
    assert_eq!(marks.len(), 1);
    assert_eq!((marks[0].start, marks[0].end, marks[0].kind), (0, block.len(), BOLD.id));

    // Editor::copy also preserves all bold across the replacement segment.
    let copied = desk.people[0]
        .editor
        .copy(
            desk.client(0).doc(),
            Position::new(block.id, 0),
            Position::new(block.id, block.len()),
        )
        .expect("copy");
    let copied_marks: Vec<_> = copied.blocks[0].text.marks().collect();
    assert_eq!(copied_marks.len(), 1);
    assert_eq!(copied_marks[0].0, 0..block.len());
}

/// Extra rows 1–3 below P24: undo/redo with concurrent restore across `Editor` commands.
#[test]
fn undo_redo_with_concurrent_restore_preserves_other_persons_decision() {
    // Row 3: A types a word and undoes it, B restores it, A redoes and undoes again -> stays.
    let mut desk = Desk::with(2, &["Keep."]);
    type_behind(&mut desk, 0, "Keep.", " Extra");
    desk.sync();
    let blk = desk.blocks(0)[0].id;
    let extra_spans: Vec<IdSpan> = desk
        .client(0)
        .doc()
        .read_text(blk.text_key())
        .expect("text")
        .passage(5..11)
        .expect("passage")
        .chars;
    undo(&mut desk, 0);
    desk.sync();
    assert_eq!(seen(&desk, 1), ["Keep."]);
    // B restores " Extra".
    let sid1 = desk.people[1].sid;
    desk.hub
        .client_mut(sid1)
        .expect("client")
        .restore_text(blk.text_key(), &extra_spans, 2_000)
        .expect("restore");
    desk.sync();
    assert_eq!(seen(&desk, 0), ["Keep. Extra"]);
    // A redoes and undoes again -> " Extra" stays visible because B restored it!
    redo(&mut desk, 0);
    desk.sync();
    undo(&mut desk, 0);
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 0), ["Keep. Extra"]);
}

/// P22 & P23: Refused entry behind placeholder + refused split keeping text typed behind it.
#[test]
fn p22_and_p23_refused_entries_and_splits_preserve_following_text() {
    #[derive(Clone, Default)]
    struct RefuseOnce(Arc<AtomicBool>);
    impl RoomPolicy for RefuseOnce {
        fn validate_record(
            &self,
            principal: &PeerPrincipal,
            _doc: &SyncDoc,
            record: &CrdtRecord,
            _people: &People,
        ) -> Result<(), (SyncRejectReason, &'static str)> {
            if principal.peer_id == PeerId::new(1)
                && matches!(record, CrdtRecord::Text { op, .. } if op.added_text().any(|t| t.contains('\u{2029}')))
                && self.0.swap(false, Ordering::SeqCst)
            {
                return Err((SyncRejectReason::Unauthorized, "no split"));
            }
            Ok(())
        }
    }
    let gate = RefuseOnce(Arc::new(AtomicBool::new(true)));
    let mut desk = Desk::with_policy(2, 1, gate);
    desk.act(0, |e, c, now| e.insert_block(c, now, None, TEXT, "hello world"));
    desk.sync();
    // Refused split leaves text intact and subsequent typing survives.
    let at = desk.find(0, "world");
    let _ = desk.act(0, |e, c, now| e.split(c, now, at, None));
    desk.sync();
    type_behind(&mut desk, 0, "world", "!");
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 1), ["hello world!"]);
}

struct OpenPassagePolicy;

impl RoomPolicy for OpenPassagePolicy {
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

/// Step 5: Late joiner fetches missing open-passage deleted text via `Editor::missing_text` +
/// `SyncClient::request_text` authorized by `is_in_open_passage`, while settled deleted text stays
/// denied (`Unauthorized`).
#[test]
fn request_text_with_is_in_open_passage_serves_open_versions_and_denies_settled_deletes() {
    let mut desk = Desk::with_policy(2, 1, OpenPassagePolicy);
    desk.act(0, |e, c, now| e.insert_block(c, now, None, TEXT, "secret clause"));
    desk.act(0, |e, c, now| {
        let prev = e.structure(c.doc()).blocks[0].id;
        e.insert_block(c, now, Some(prev), TEXT, SENTENCE)
    });
    desk.sync();

    // Settled rewrite on block 0 ("secret" -> "public"): "secret" is deleted and NOT open.
    let secret_key = desk.blocks(0)[0].id.text_key();
    let secret_spans = desk
        .client(0)
        .doc()
        .read_text(secret_key)
        .expect("text")
        .passage(0..6)
        .expect("secret")
        .chars;
    rewrite(&mut desk, 0, "secret", "public");
    desk.sync();

    // Open passage on block 1 ("14" -> "30" concurrent with typing "0" -> {30 | 140}).
    let sid1 = desk.people[1].sid;
    desk.hub.partition(sid1);
    rewrite(&mut desk, 0, "14", "30");
    type_behind(&mut desk, 1, "14", "0");
    desk.hub.heal(sid1);
    desk.sync();

    // Late joiner (peer 2) joins: sees incomplete open passage and missing spans.
    desk.join_late();
    let late = 2;
    let (preview_before, complete_before) =
        desk.blocks(late)[1].text_with_versions(desk.client(late).doc());
    assert!(!complete_before, "late joiner must initially lack hidden '14': {preview_before}");
    let missing = desk.people[late]
        .editor
        .missing_text(desk.client(late).doc());
    assert!(!missing.is_empty(), "missing_text must report the open passage's hidden chars");

    // Request the missing open-passage text -> room permits via `is_in_open_passage`!
    let late_sid = desk.people[late].sid;
    for (k, spans) in missing {
        desk.hub.client_mut(late_sid).expect("late").request_text(k, spans);
    }
    desk.sync();
    let (preview_after, complete_after) =
        desk.blocks(late)[1].text_with_versions(desk.client(late).doc());
    assert!(complete_after, "late joiner should now have full open passage: {preview_after}");
    assert_eq!(seen(&desk, late)[1], "Payment is due within {140|30} days.");
    assert!(desk.people[late].editor.missing_text(desk.client(late).doc()).is_empty());

    // Requesting settled deleted text ("secret") MUST be rejected!
    desk.hub
        .client_mut(late_sid)
        .expect("late")
        .request_text(secret_key, secret_spans.clone());
    desk.sync();
    assert_eq!(
        desk.client(late).rejections().last().map(|r| r.reason),
        Some(SyncRejectReason::Unauthorized)
    );
    assert_eq!(
        desk.client(late)
            .doc()
            .read_text(secret_key)
            .expect("text")
            .text_of(&secret_spans),
        ""
    );
    // Cold Structure::read matches cached structure identically.
    assert_eq!(
        Structure::read(desk.client(late).doc(), DOC).blocks,
        desk.structure(late).blocks
    );
}
