//! Incremental structural evaluation tests: exhaustive step-by-step equivalence against
//! full `Structure::read` (local, concurrent remote, out-of-order CRDT ops, compaction) and
//! O(delta) scaling verification across `insert_block`, `split`, `join`, `move`, `remove`,
//! `set_kind`, `set_attribute`, and `rewrite`.

use std::time::Instant;

use nativeview_editor::{BlockContent, Edit, Editor, Keep, Position, RichText, Schema, Structure};
use nativeview_sync::{NetworkFaults, PeerId, RoomId, SyncClient, SyncDoc};

use crate::harness::{DOC, Desk, TEXT};

fn assert_structure_eq(doc: &SyncDoc, actual: &Structure, expected: &Structure, label: &str) {
    assert_eq!(actual.blocks, expected.blocks, "{label}: blocks mismatch");
    assert_eq!(actual.removed, expected.removed, "{label}: removed mismatch");
    assert_eq!(
        actual.replaced, expected.replaced,
        "{label}: replaced mismatch"
    );
    assert_eq!(
        actual.suggestions, expected.suggestions,
        "{label}: suggestions mismatch"
    );
    assert_eq!(
        actual.unknown_entries, expected.unknown_entries,
        "{label}: unknown_entries mismatch"
    );
    for (ix, block) in expected.blocks.iter().enumerate() {
        assert_eq!(
            actual.block_of(block.id),
            Some(ix),
            "{label}: block_of(id) mismatch at {ix}"
        );
        for seg in &block.segments {
            assert_eq!(
                actual.block_of(seg.id),
                Some(ix),
                "{label}: block_of(seg) mismatch at {ix}"
            );
        }
        assert_eq!(
            actual.blocks[ix].text(doc),
            block.text(doc),
            "{label}: text mismatch at {ix}"
        );
    }
    for &rep in &expected.replaced {
        assert_eq!(
            actual.block_of(rep),
            expected.block_of(rep),
            "{label}: replaced block_of mismatch"
        );
    }
}

#[test]
fn all_structural_ops_update_incrementally_without_full_replay() {
    let mut client = SyncClient::with_peer_id(RoomId::of("inc-ops"), PeerId::new(1));
    let schema = Schema::new()
        .with(TEXT, BlockContent::Text)
        .with("heading", BlockContent::Text);
    let mut editor = Editor::new(DOC, schema);

    let b0 = editor
        .insert_block(&mut client, 1, None, TEXT, "Alpha beta gamma")
        .expect("b0");
    let b1 = editor
        .insert_block(&mut client, 2, Some(b0), TEXT, "Delta epsilon")
        .expect("b1");
    let b2 = editor
        .insert_block(&mut client, 3, Some(b1), TEXT, "Zeta eta")
        .expect("b2");

    let check = |editor: &Editor, client: &SyncClient, step: &str| {
        let cached = editor.structure(client.doc());
        let fresh = Structure::read(client.doc(), DOC);
        assert_structure_eq(client.doc(), &cached, &fresh, step);
        (cached.incremental_updates(), cached.full_rebuilds())
    };
    let (inc0, full0) = check(&editor, &client, "after inserts");
    assert_eq!(full0, 1, "inserts must not trigger full rebuilds");
    assert!(inc0 >= 3);

    let split_pos = editor
        .split(&mut client, 4, Position::new(b0, 6), Some("heading"))
        .expect("split b0");
    let (_, full1) = check(&editor, &client, "after split");
    assert_eq!(full1, 1, "split must update incrementally");

    editor
        .insert_text(&mut client, 5, Position::new(b0, 5), "!", true)
        .expect("type front");
    editor
        .insert_text(&mut client, 6, split_pos, ">> ", true)
        .expect("type rear");
    let (_, full2) = check(&editor, &client, "after typing in split text");
    assert_eq!(full2, 1, "typing in split text must update incrementally");

    let _split2 = editor
        .split(&mut client, 7, Position::new(b0, 3), Some(TEXT))
        .expect("second split b0");
    let (_, full3) = check(&editor, &client, "after second split");
    assert_eq!(full3, 1, "second split on same text must update incrementally");

    editor
        .set_kind(&mut client, 8, b1, "heading")
        .expect("set_kind");
    editor
        .set_attribute(&mut client, 9, b1, 7, Some("center"))
        .expect("set_attr");
    let (_, full4) = check(&editor, &client, "after kind+attr");
    assert_eq!(full4, 1);

    editor
        .move_block(&mut client, 10, b2, None)
        .expect("move_block");
    let (_, full5) = check(&editor, &client, "after move_block");
    assert_eq!(full5, 1);

    editor
        .join_with_previous(&mut client, 11, b1)
        .expect("join");
    let (_, full6) = check(&editor, &client, "after join");
    assert_eq!(full6, 1);

    let passage = editor
        .passage(client.doc(), Position::new(b2, 0), Position::new(b2, 4))
        .expect("passage");
    editor
        .rewrite(&mut client, 12, &passage, "Theta")
        .expect("rewrite");
    let (_, full7) = check(&editor, &client, "after rewrite");
    assert_eq!(full7, 1, "single-block rewrite must update incrementally");

    let b3 = editor
        .insert_block(&mut client, 13, Some(b2), TEXT, "Temp block")
        .expect("b3");
    editor.remove_block(&mut client, 14, b3).expect("remove b3");
    let (inc_final, full_final) = check(&editor, &client, "after remove_block");
    assert_eq!(full_final, 1, "remove_block must update incrementally");
    assert!(inc_final >= 12);
}

#[test]
fn join_then_split_inside_second_segment_preserves_segment_kind() {
    let mut client = SyncClient::with_peer_id(RoomId::of("join-split-kind"), PeerId::new(1));
    let schema = Schema::new()
        .with(TEXT, BlockContent::Text)
        .with("heading", BlockContent::Text);
    let mut editor = Editor::new(DOC, schema);

    let a = editor
        .insert_block(&mut client, 1, None, "heading", "AAA")
        .expect("insert A");
    let b = editor
        .insert_block(&mut client, 2, Some(a), TEXT, "BBB")
        .expect("insert B");
    editor
        .join_with_previous(&mut client, 3, b)
        .expect("join B into A");

    let mut tracked = Structure::read(client.doc(), DOC);
    let _rear_pos = editor
        .split(&mut client, 4, Position::new(a, 4), None)
        .expect("split inside joined second segment");

    tracked.update(client.doc(), DOC);
    let fresh = Structure::read(client.doc(), DOC);
    let via_editor = editor.structure(client.doc());
    assert_eq!(fresh.blocks.len(), 2);
    assert_eq!(fresh.blocks[0].kind, "heading");
    assert_eq!(fresh.blocks[1].kind, TEXT);
    assert_structure_eq(client.doc(), &tracked, &fresh, "tracked join+split");
    assert_structure_eq(client.doc(), &via_editor, &fresh, "editor join+split");
}

#[test]
fn compact_rga_entries_plus_concurrent_interior_inserts_forces_resync() {
    let mut desk = Desk::with(2, &["Block zero", "Block one", "Block two", "Block three"]);
    let blocks = desk.blocks(0);

    // Peer 0 supersedes block 1's kind twice and syncs so there is a stable removable RGA entry.
    desk.act(0, |e, c, now| e.set_kind(c, now, blocks[1].id, "heading"));
    desk.act(0, |e, c, now| e.set_kind(c, now, blocks[1].id, TEXT));
    desk.sync();

    let sid1 = desk.people[1].sid;
    desk.hub.partition(sid1);

    // Peer 1 concurrently inserts a new block at an earlier position (interior in the RGA log).
    let inserted = desk.act(1, |e, c, now| {
        e.insert_block(c, now, Some(blocks[0].id), TEXT, "Interior remote")
    });

    // Snapshot Peer 0's incremental Structure before compaction.
    let mut tracked = Structure::read(desk.client(0).doc(), DOC);
    let stable = desk.client(0).doc().version_vector().clone();
    // Directly compact one superseded RGA entry on Peer 0's doc, then merge Peer 1's concurrent
    // interior insert so the RGA entry count / tail could otherwise match!
    let sid0 = desk.people[0].sid;
    let visible_ids: Vec<_> = desk
        .client(0)
        .doc()
        .read_rga(DOC)
        .expect("rga log")
        .iter_visible()
        .map(|n| n.id)
        .collect();
    let superseded_id = *visible_ids
        .iter()
        .rev()
        .nth(1)
        .expect("superseded kind entry");
    let removed = desk
        .hub
        .client_mut(sid0)
        .expect("client 0")
        .doc_mut()
        .compact_rga_entries(DOC, &[superseded_id], &stable);
    assert_eq!(removed, 1, "expected 1 compacted RGA entry on DOC");

    desk.hub.heal(sid1);
    desk.sync();

    let was_inc = tracked.update(desk.client(0).doc(), DOC);
    assert!(
        !was_inc,
        "compact_rga_entries + concurrent interior insert must invalidate incremental watermark"
    );
    let fresh = Structure::read(desk.client(0).doc(), DOC);
    assert!(
        fresh.blocks.iter().any(|b| b.id == inserted),
        "remote interior block must appear in synced structure"
    );
    assert_structure_eq(
        desk.client(0).doc(),
        &tracked,
        &fresh,
        "post compact_rga_entries + interior insert",
    );
}

#[test]
fn failed_command_preserves_editor_structure_cache() {
    let mut client = SyncClient::with_peer_id(RoomId::of("err-cache"), PeerId::new(1));
    let schema = Schema::new().with(TEXT, BlockContent::Text);
    let mut editor = Editor::new(DOC, schema);
    let b0 = editor
        .insert_block(&mut client, 1, None, TEXT, "Only block")
        .expect("b0");
    let full_before = editor.with_structure(client.doc(), |s| s.full_rebuilds());
    assert_eq!(full_before, 1);

    // Invalid command (joining the first block has no previous block) returns Err.
    assert!(editor.join_with_previous(&mut client, 2, b0).is_err());
    let full_after = editor.with_structure(client.doc(), |s| s.full_rebuilds());
    assert_eq!(
        full_after, full_before,
        "failed command must restore cached Structure without triggering a full rebuild"
    );
}

#[test]
fn standalone_structure_update_handles_concurrent_remote_and_compaction() {
    let mut desk = Desk::with(2, &["Block zero", "Block one", "Block two"]);
    let mut tracked_a = Structure::read(desk.client(0).doc(), DOC);
    let mut tracked_b = Structure::read(desk.client(1).doc(), DOC);

    let blocks0 = tracked_a.blocks.clone();
    let sid1 = desk.people[1].sid;
    desk.hub.partition(sid1);

    let p0_new = desk.act(0, |e, c, now| {
        e.insert_block(c, now, Some(blocks0[2].id), TEXT, "From peer 0")
    });
    desk.act(0, |e, c, now| e.set_kind(c, now, blocks0[0].id, "heading"));
    desk.act(0, |e, c, now| {
        e.set_attribute(c, now, blocks0[0].id, 1, Some("left"))
    });

    desk.act(1, |e, c, now| {
        e.insert_block(c, now, Some(blocks0[1].id), TEXT, "From peer 1")
    });
    desk.act(1, |e, c, now| {
        e.split(c, now, Position::new(blocks0[1].id, 5), None)
    });
    desk.act(1, |e, c, now| {
        e.insert_text(c, now, Position::new(blocks0[2].id, 5), " edited", false)
    });

    tracked_a.update(desk.client(0).doc(), DOC);
    tracked_b.update(desk.client(1).doc(), DOC);
    assert_structure_eq(
        desk.client(0).doc(),
        &tracked_a,
        &Structure::read(desk.client(0).doc(), DOC),
        "peer0 pre-heal",
    );
    assert_structure_eq(
        desk.client(1).doc(),
        &tracked_b,
        &Structure::read(desk.client(1).doc(), DOC),
        "peer1 pre-heal",
    );

    desk.hub.heal(sid1);
    desk.sync();

    tracked_a.update(desk.client(0).doc(), DOC);
    tracked_b.update(desk.client(1).doc(), DOC);
    let fresh_a = Structure::read(desk.client(0).doc(), DOC);
    let fresh_b = Structure::read(desk.client(1).doc(), DOC);
    assert_structure_eq(desk.client(0).doc(), &tracked_a, &fresh_a, "peer0 post-sync");
    assert_structure_eq(desk.client(1).doc(), &tracked_b, &fresh_b, "peer1 post-sync");
    assert_eq!(tracked_a.blocks, tracked_b.blocks);

    desk.act(0, |e, c, now| e.set_kind(c, now, p0_new, "heading"));
    desk.act(0, |e, c, now| e.set_kind(c, now, p0_new, TEXT));
    desk.sync();
    tracked_a.update(desk.client(0).doc(), DOC);
    assert_structure_eq(
        desk.client(0).doc(),
        &tracked_a,
        &Structure::read(desk.client(0).doc(), DOC),
        "post-kind-churn",
    );

    let stable = desk.hub.room().doc().version_vector().clone();
    let mut room_tracked = Structure::read(desk.hub.room().doc(), DOC);
    desk.people[0].editor.clear_history();
    let stats = desk.people[0]
        .editor
        .compact(desk.hub.room_mut().doc_mut(), &stable);
    assert!(stats.pruned_log_entries > 0);
    let was_inc = room_tracked.update(desk.hub.room().doc(), DOC);
    assert!(!was_inc, "compaction must cleanly fall back to full resync");
    assert_structure_eq(
        desk.hub.room().doc(),
        &room_tracked,
        &Structure::read(desk.hub.room().doc(), DOC),
        "post-compact",
    );
}

struct Rng(u64);
impl Rng {
    fn next(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 20) as usize) % bound.max(1)
    }
}

#[test]
fn randomized_interleaved_local_and_remote_ops_match_full_read_every_step() {
    for seed in 1..=25u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut desk = Desk::with(3, &["Initial alpha", "Initial beta"]);
        if seed % 2 == 0 {
            desk.hub.set_faults(NetworkFaults {
                drop_sync_percent: 10,
                duplicate_sync_percent: 10,
                reorder_sync: true,
                drop_datagram_percent: 0,
            });
        }
        let mut tracked: Vec<Structure> = (0..3)
            .map(|who| Structure::read(desk.client(who).doc(), DOC))
            .collect();

        for step in 0..45usize {
            let who = rng.next(3);
            let blocks = desk.blocks(who);
            if blocks.is_empty() {
                desk.act(who, |e, c, now| e.insert_block(c, now, None, TEXT, "seed"));
            } else {
                let ix = rng.next(blocks.len());
                let blk = &blocks[ix];
                let off = rng.next(blk.len() + 1);
                let other = (rng.next(3) > 0).then(|| blocks[rng.next(blocks.len())].id);
                let _ = desk.try_act(who, |e, c, now| match rng.next(16) {
                    0 | 1 => e
                        .insert_text(c, now, Position::new(blk.id, off), "xy", false)
                        .map(drop),
                    2 => e.insert_block(c, now, other, TEXT, "added").map(drop),
                    3 => e
                        .split(
                            c,
                            now,
                            Position::new(blk.id, off),
                            (rng.next(2) == 0).then_some("heading"),
                        )
                        .map(drop),
                    4 if ix > 0 => e.join_with_previous(c, now, blk.id).map(drop),
                    5 => e.move_block(c, now, blk.id, other),
                    6 => e.set_kind(c, now, blk.id, ["heading", TEXT][rng.next(2)]),
                    7 => e.set_attribute(
                        c,
                        now,
                        blk.id,
                        (rng.next(3) as u16) + 1,
                        (rng.next(3) > 0).then_some("val"),
                    ),
                    8 => e.remove_block(c, now, blk.id),
                    9 => {
                        let end = off + rng.next(blk.len() - off + 1);
                        let p = e.passage(
                            c.doc(),
                            Position::new(blk.id, off),
                            Position::new(blk.id, end),
                        )?;
                        e.rewrite(c, now, &p, "rewritten").map(drop)
                    }
                    10 => {
                        let edit = match rng.next(4) {
                            0 => {
                                let end = off + rng.next(blk.len() - off + 1);
                                let p = e.passage(
                                    c.doc(),
                                    Position::new(blk.id, off),
                                    Position::new(blk.id, end),
                                )?;
                                Edit::Rewrite {
                                    passage: p,
                                    text: RichText::new("sug"),
                                }
                            }
                            1 => Edit::Insert {
                                after: other,
                                blocks: vec![(TEXT.to_owned(), RichText::new("ins"))],
                            },
                            2 => Edit::Remove { block: blk.id },
                            _ => Edit::SetKind {
                                block: blk.id,
                                kind: ["heading", TEXT][rng.next(2)].to_owned(),
                            },
                        };
                        e.suggest(c, now, &[edit]).map(drop)
                    }
                    11 => {
                        let s = e.structure(c.doc());
                        let parts: Vec<_> = s.suggestions.iter().flat_map(|sg| &sg.parts).collect();
                        if let Some(part) = parts.get(rng.next(parts.len().max(1))) {
                            let keep = [Keep::New, Keep::Before, Keep::After][rng.next(3)];
                            e.accept(c, now, &[part.id], keep)
                        } else {
                            Ok(())
                        }
                    }
                    12 => {
                        let s = e.structure(c.doc());
                        let parts: Vec<_> = s.suggestions.iter().flat_map(|sg| &sg.parts).collect();
                        if let Some(part) = parts.get(rng.next(parts.len().max(1))) {
                            e.decline(c, now, &[part.id])
                        } else {
                            Ok(())
                        }
                    }
                    13 => {
                        let s = e.structure(c.doc());
                        let parts: Vec<_> = s.suggestions.iter().flat_map(|sg| &sg.parts).collect();
                        if let Some(part) = parts.get(rng.next(parts.len().max(1))) {
                            e.withdraw(c, now, &[part.id])
                        } else {
                            Ok(())
                        }
                    }
                    14 => {
                        let s = e.structure(c.doc());
                        let opens: Vec<_> = s.blocks.iter().flat_map(|b| &b.open).collect();
                        if let Some(open) = opens.get(rng.next(opens.len().max(1))) {
                            let ver = open.versions[rng.next(open.versions.len())].id;
                            e.choose(c, now, open.id, ver)
                        } else {
                            Ok(())
                        }
                    }
                    _ => e.undo(c, now).map(drop),
                });
            }

            if rng.next(3) == 0 {
                desk.now += 1;
                let _ = desk.hub.pump_until_idle(desk.now, 2);
            }

            for p in 0..3 {
                let doc = desk.client(p).doc();
                let via_editor = desk.people[p].editor.structure(doc);
                tracked[p].update(doc, DOC);
                let oracle = Structure::read(doc, DOC);
                let tag = format!("seed={seed} step={step} peer={p}");
                assert_structure_eq(doc, &via_editor, &oracle, &format!("{tag} editor"));
                assert_structure_eq(doc, &tracked[p], &oracle, &format!("{tag} tracked"));
            }
        }

        desk.hub.set_faults(NetworkFaults::default());
        desk.sync();
        for p in 0..3 {
            let doc = desk.client(p).doc();
            tracked[p].update(doc, DOC);
            let oracle = Structure::read(doc, DOC);
            assert_structure_eq(
                doc,
                &desk.people[p].editor.structure(doc),
                &oracle,
                &format!("seed={seed} final editor peer={p}"),
            );
            assert_structure_eq(
                doc,
                &tracked[p],
                &oracle,
                &format!("seed={seed} final tracked peer={p}"),
            );
        }
    }
}

#[test]
fn incremental_structural_edits_scale_o_delta_on_2000_blocks() {
    let mut client = SyncClient::with_peer_id(RoomId::of("scale-2k"), PeerId::new(1));
    let schema = Schema::new()
        .with(TEXT, BlockContent::Text)
        .with("heading", BlockContent::Text);
    let mut editor = Editor::new(DOC, schema);

    let mut last = editor
        .insert_block(&mut client, 0, None, TEXT, "Block 0")
        .expect("b0");
    for i in 1..2_000usize {
        last = editor
            .insert_block(&mut client, i as u64, Some(last), TEXT, "Paragraph body text")
            .expect("insert");
    }

    let (inc_after_build, full_after_build) = editor.with_structure(client.doc(), |s| {
        assert_eq!(s.blocks.len(), 2_000);
        (s.incremental_updates(), s.full_rebuilds())
    });
    assert_eq!(full_after_build, 1);
    assert!(inc_after_build >= 1_999);

    let mid_id = editor.with_structure(client.doc(), |s| s.blocks[1_000].id);
    let started = Instant::now();
    let mut tail = last;
    for step in 0..25u64 {
        tail = editor
            .insert_block(&mut client, 10_000 + step * 4, Some(tail), TEXT, "Appended row")
            .expect("append");
        editor
            .set_kind(&mut client, 10_001 + step * 4, tail, "heading")
            .expect("kind");
        let split_pos = editor
            .split(&mut client, 10_002 + step * 4, Position::new(tail, 8), Some(TEXT))
            .expect("split");
        editor
            .join_with_previous(&mut client, 10_003 + step * 4, split_pos.block)
            .expect("join");
    }
    let passage = editor
        .passage(client.doc(), Position::new(mid_id, 0), Position::new(mid_id, 9))
        .expect("passage");
    editor
        .rewrite(&mut client, 20_000, &passage, "Updated")
        .expect("rewrite");
    let elapsed = started.elapsed();

    let (cached, inc_final, full_final) = editor.with_structure(client.doc(), |s| {
        (s.clone(), s.incremental_updates(), s.full_rebuilds())
    });
    assert_eq!(full_final, 1);
    assert!(inc_final >= inc_after_build + 100);

    let fresh = Structure::read(client.doc(), DOC);
    assert_structure_eq(client.doc(), &cached, &fresh, "2000-block scaling final");
    assert!(
        elapsed.as_millis() < 2_000,
        "100+ structural edits on 2,000 blocks took {elapsed:?} (expected O(delta))"
    );
}
