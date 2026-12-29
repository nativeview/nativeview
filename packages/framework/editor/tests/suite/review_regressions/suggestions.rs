use super::*;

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
