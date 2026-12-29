use super::*;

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
