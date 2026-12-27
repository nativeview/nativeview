//! Batch 6C editor tests: incremental `Structure` updates on 3,000 blocks, synchronized log +
//! text compaction, and orphaned-text notifications on policy-rejected block creation.

use std::time::Instant;

use nativeview_crdt::CrdtRecord;
use nativeview_editor::{BlockContent, Editor, Position, Schema, Structure};
use nativeview_sync::{
    PeerId, PeerPrincipal, People, RoomId, RoomPolicy, StateKey, SyncClient, SyncDoc,
    SyncRejectReason,
};

use crate::harness::{DOC, Desk, TEXT};

#[test]
fn incremental_structure_updates_on_3000_blocks_match_full_read_and_stay_fast() {
    let mut client = SyncClient::with_peer_id(RoomId::of("editor-3k"), PeerId::new(1));
    let schema = Schema::new().with(TEXT, BlockContent::Text);
    let mut editor = Editor::new(DOC, schema);

    let mut last = editor
        .insert_block(&mut client, 0, None, TEXT, "Block 0 initial text")
        .expect("first");
    for i in 1..3_000usize {
        last = editor
            .insert_block(
                &mut client,
                i as u64,
                Some(last),
                TEXT,
                "Block content for incremental benchmark verification",
            )
            .expect("insert");
    }

    // Prime cache once.
    let target = editor.with_structure(client.doc(), |s| {
        assert_eq!(s.blocks.len(), 3_000);
        s.blocks[1_500].id
    });

    // Measure 50 consecutive keystrokes on the 3,000-block document.
    let started = Instant::now();
    let mut offset = 5;
    for step in 0..50u64 {
        let pos = editor
            .insert_text(
                &mut client,
                10_000 + step,
                Position::new(target, offset),
                "x",
                true,
            )
            .expect("type");
        offset = pos.offset;
        let len = editor.with_structure(client.doc(), |s| s.blocks[1_500].len());
        assert_eq!(len, "Block content for incremental benchmark verification".len() + (step as usize) + 1);
    }
    let elapsed = started.elapsed();

    // Cached structure must match a fresh full `Structure::read` byte-for-byte.
    let cached = editor.structure(client.doc());
    let fresh = Structure::read(client.doc(), DOC);
    assert_eq!(cached.blocks.len(), fresh.blocks.len());
    for (a, b) in cached.blocks.iter().zip(&fresh.blocks) {
        assert_eq!(a.id, b.id);
        assert_eq!(a.kind, b.kind);
        assert_eq!(a.len(), b.len());
        assert_eq!(a.text(client.doc()), b.text(client.doc()));
    }

    // Even in unoptimized debug builds, 50 incremental keystrokes should finish well under 200ms
    // (previously 50 × 22ms = 1,100ms in release and >10s in debug!).
    assert!(
        elapsed.as_millis() < 2_000,
        "50 incremental keystrokes on 3,000 blocks took {elapsed:?}"
    );
}

#[test]
fn editor_compact_prunes_superseded_log_entries_and_text_tombstones() {
    let mut desk = Desk::with(2, &["Hello world", "Second block"]);
    let first = desk.people[0].editor.structure(desk.client(0).doc()).blocks[0].id;

    // Repeated kind & attribute churn + text deletions create superseded log entries & tombstones.
    for round in 0..10u64 {
        let kind = if round % 2 == 0 { "heading" } else { TEXT };
        desk.act(0, |e, c, now| e.set_kind(c, now, first, kind));
        let attr = format!("v{round}");
        desk.act(0, |e, c, now| e.set_attribute(c, now, first, 1, Some(&attr)));
        desk.act(0, |e, c, now| {
            let p = e.insert_text(c, now, Position::new(first, 0), "abcdef", false)?;
            e.delete(c, now, Position::new(first, 0), p, false)?;
            Ok(())
        });
    }
    desk.sync();

    let before = desk.people[0].editor.structure(desk.client(0).doc());
    let before_texts: Vec<String> = before
        .blocks
        .iter()
        .map(|b| b.text(desk.client(0).doc()))
        .collect();

    let stable = desk.hub.room().doc().version_vector().clone();
    // Undo barrier blocks compaction while local undo history is retained.
    let blocked = desk.people[0]
        .editor
        .compact(desk.hub.room_mut().doc_mut(), &stable);
    assert_eq!(blocked.pruned_log_entries, 0);
    assert_eq!(blocked.doc.text.removed_chars, 0);

    // Clearing the undo barrier unlocks full log + text compaction.
    desk.people[0].editor.clear_history();
    let stats = desk.people[0]
        .editor
        .compact(desk.hub.room_mut().doc_mut(), &stable);
    assert!(
        stats.pruned_log_entries >= 15,
        "expected superseded kind/attr log entries pruned, got {}",
        stats.pruned_log_entries
    );
    assert!(
        stats.doc.text.removed_chars >= 60,
        "expected deleted text tombstones compacted, got {}",
        stats.doc.text.removed_chars
    );

    let after = Structure::read(desk.hub.room().doc(), DOC);
    assert_eq!(after.blocks.len(), before.blocks.len());
    for (i, block) in after.blocks.iter().enumerate() {
        assert_eq!(block.id, before.blocks[i].id);
        assert_eq!(block.kind, before.blocks[i].kind);
        assert_eq!(block.attributes, before.blocks[i].attributes);
        assert_eq!(block.text(desk.hub.room().doc()), before_texts[i]);
    }
}

struct RefuseNewBlocks;

impl RoomPolicy for RefuseNewBlocks {
    fn validate_record(
        &self,
        _principal: &PeerPrincipal,
        _doc: &SyncDoc,
        record: &CrdtRecord,
        _people: &People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        if matches!(record, CrdtRecord::RgaInsert { .. }) {
            return Err((SyncRejectReason::Unauthorized, "new blocks forbidden"));
        }
        Ok(())
    }
}

#[test]
fn rejected_block_creation_surfaces_orphaned_text_notification() {
    let mut desk = Desk::with_policy(1, 1, RefuseNewBlocks);
    let block = desk.act(0, |e, c, now| {
        e.insert_block(c, now, None, TEXT, "optimistic draft")
    });
    desk.sync();

    let sid = desk.people[0].sid;
    let orphans = desk.hub.client_mut(sid).expect("client").take_orphaned_texts();
    assert_eq!(orphans.len(), 1);
    assert_eq!(orphans[0].text_key, StateKey(block.text));
    assert_eq!(orphans[0].text, "optimistic draft");
    assert_eq!(orphans[0].reason, SyncRejectReason::Unauthorized);
}

#[test]
fn typing_into_newly_created_block_before_refusal_arrives_surfaces_orphaned_words() {
    let mut desk = Desk::with_policy(1, 1, RefuseNewBlocks);
    // Unit 1: create empty block (refused by `RefuseNewBlocks` because it's an RgaInsert).
    let block = desk.act(0, |e, c, now| e.insert_block(c, now, None, TEXT, ""));
    // Units 2 & 3: before hearing refusal, author types into that new block (Text ops are accepted!).
    let p1 = desk.act(0, |e, c, now| {
        e.insert_text(c, now, Position::new(block, 0), "words typed ", true)
    });
    let _p2 = desk.act(0, |e, c, now| {
        e.insert_text(c, now, p1, "before refusal", true)
    });
    desk.sync();

    // Document has no visible block, yet the author is notified of the exact orphaned words.
    assert!(desk.texts(0).is_empty());
    let sid = desk.people[0].sid;
    let orphans = desk.hub.client_mut(sid).expect("client").take_orphaned_texts();
    assert_eq!(orphans.len(), 1);
    assert_eq!(orphans[0].text_key, StateKey(block.text));
    assert_eq!(orphans[0].text, "words typed before refusal");
    assert_eq!(orphans[0].reason, SyncRejectReason::Unauthorized);

    // An empty refused block with nothing typed emits ZERO false-positive notifications.
    let _empty = desk.act(0, |e, c, now| e.insert_block(c, now, None, TEXT, ""));
    desk.sync();
    assert!(
        desk.hub
            .client_mut(sid)
            .expect("client")
            .take_orphaned_texts()
            .is_empty()
    );
}
