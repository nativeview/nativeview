use super::harness::*;
use nativeview_crdt::{CrdtValue, PeerId};
use nativeview_editor::{Edit, Keep, Position, SuggestionStatus};
use nativeview_sync::{ManualSyncRandom, RoomId};

#[test]
fn revisions_preserve_unit_boundaries_and_leave_the_cache_alone() {
    let mut d = Desk::with(1, &["Hello"]);
    let id = d.id(0, "Hello");
    let at = Position::new(id, 5);
    d.act(0, |e, c, n| e.insert_text(c, n, at, "世界", false));
    d.act(0, |e, c, n| {
        e.format(
            c,
            n,
            Position::new(id, 0),
            at,
            BOLD,
            Some(&CrdtValue::Bool(true)),
        )
    });
    let marked_at = d.now;
    d.act(0, |e, c, n| e.split(c, n, at, Some("heading")));
    let doc = d.client(0).doc();
    let before = d.structure(0);
    let digest = doc.canonical_digest();
    let h = d.people[0].editor.version_history(doc).unwrap();
    assert_eq!(h.len(), 4);
    assert_eq!(h.revisions()[0].ids.len, 6);
    assert_eq!(h.revisions()[2].timestamp.unwrap().physical_ms.0, marked_at);
    assert!(h.snapshot(0).unwrap().structure().blocks.is_empty());
    assert!(h.snapshot(usize::MAX).is_err());
    let last = h.snapshot(4).unwrap();
    assert_eq!(last.structure().blocks, before.blocks);
    let first = h.snapshot(1).unwrap();
    assert_eq!(first.structure().blocks[0].text(first.doc()), "Hello");
    let second = h.snapshot(2).unwrap();
    assert_eq!(second.structure().blocks[0].text(second.doc()), "Hello世界");
    assert!(second.structure().blocks[0].marks(second.doc()).is_empty());
    assert_eq!(doc.canonical_digest(), digest);
    assert_eq!(d.structure(0).full_rebuilds(), before.full_rebuilds());
    assert!(h.diff(2, 2).unwrap().blocks.is_empty());
    assert_eq!(h.diff(2, 3).unwrap().blocks.len(), 1);
    let split = h.diff(3, 4).unwrap();
    assert_eq!(split.blocks.len(), 2);
    assert_eq!(split.blocks[0].deleted[0].text, "世界");
    assert_eq!(split.blocks[1].inserted[0].text, "世界");
}

#[test]
fn replicas_order_concurrent_edits_identically_and_keep_separate_authored_hunks() {
    let mut d = Desk::with(3, &["abcd"]);
    let id = d.id(0, "abcd");
    for (peer, offset, word) in [(2, 1, "🍏"), (1, 3, "字")] {
        d.act(peer, |e, c, n| {
            e.insert_text(c, n, Position::new(id, offset), word, false)
        });
    }
    d.sync();
    let history = |i: usize| {
        d.people[i]
            .editor
            .version_history(d.client(i).doc())
            .unwrap()
    };
    let a = history(0);
    let b = history(2);
    assert_eq!(a.revisions(), b.revisions());
    assert_eq!(a.len(), 3);
    let diff = a.diff(1, 3).unwrap();
    assert_eq!(diff, b.diff(1, 3).unwrap());
    assert_eq!(diff.blocks[0].inserted.len(), 2);
    assert_eq!(diff.blocks[0].inserted[0].author, PeerId(3));
    assert_eq!(diff.blocks[0].inserted[1].author, PeerId(2));
    assert_eq!(
        diff.blocks[0].inserted,
        a.diff(3, 1).unwrap().blocks[0].deleted
    );
    assert_eq!(a.snapshot(3).unwrap().structure().blocks, d.blocks(0));
}

#[test]
fn branch_and_restore_preserve_identity_marks_and_undo() {
    let mut d = Desk::with(2, &["before"]);
    let id = d.id(0, "before");
    d.act(0, |e, c, n| {
        e.format(
            c,
            n,
            Position::new(id, 0),
            Position::new(id, 6),
            DRAFT,
            Some(&CrdtValue::Bool(true)),
        )
    });
    d.act(0, |e, c, n| e.set_attribute(c, n, id, 7, Some("left")));
    d.act(0, |e, c, n| {
        e.delete(c, n, Position::new(id, 0), Position::new(id, 6), false)
    });
    d.act(0, |e, c, n| {
        e.insert_text(c, n, Position::new(id, 0), "after", false)
    });
    d.sync();
    let h = d.people[0]
        .editor
        .version_history(d.client(0).doc())
        .unwrap();
    let (mut branch, mut client) = h
        .fork(3, RoomId::of("branch"), &ManualSyncRandom::new(73))
        .unwrap();
    assert_ne!(client.peer_id(), d.client(0).peer_id());
    let b = &branch.structure(client.doc()).blocks[0];
    assert_eq!(b.text(client.doc()), "before");
    assert_eq!(b.marked(client.doc(), DRAFT.id)[0].0, 0..6);
    assert_eq!(b.attributes[&7], "left");
    assert_eq!(branch.history(), (false, false));
    branch
        .insert_text(&mut client, 5000, Position::new(id, 6), "!", false)
        .unwrap();
    assert_eq!(d.texts(0), ["after"]);
    let version = d.client(0).doc().version_vector().clone();
    d.act(0, |e, c, n| h.restore(e, c, n, 3));
    assert!(d.client(0).doc().version_vector().dominates(&version));
    assert_ne!(d.client(0).doc().version_vector(), &version);
    d.sync();
    d.check();
    assert_eq!(d.texts(1), ["before"]);
    assert_eq!(d.blocks(1)[0].id, id);
    assert_eq!(
        d.blocks(1)[0].marked(d.client(1).doc(), DRAFT.id)[0].0,
        0..6
    );
    d.act(0, |e, c, n| e.undo(c, n));
    d.sync();
    assert_eq!(d.texts(1), ["after"]);
    assert!(d.try_act(0, |e, c, n| h.restore(e, c, n, 0)).is_err());
}

#[test]
fn a_proposal_and_its_decision_are_separate_revisions() {
    let mut d = Desk::with(2, &["draft"]);
    let block = d.id(0, "draft");
    let part = d.act(1, |e, c, n| {
        e.suggest(
            c,
            n,
            &[Edit::SetKind {
                block,
                kind: "heading".into(),
            }],
        )
    });
    d.sync();
    d.act(0, |e, c, n| e.accept(c, n, &[part], Keep::New));
    d.sync();
    let h = d.people[1]
        .editor
        .version_history(d.client(1).doc())
        .unwrap();
    assert!(h.revisions()[1].proposed && h.revisions()[1].is_unit);
    assert!(h.revisions()[2].has_statements);
    assert_eq!(h.revisions()[2].author(), PeerId(1));
    let proposed = h.snapshot(2).unwrap();
    assert_eq!(
        proposed.structure().suggestions[0].parts[0].status,
        SuggestionStatus::Open
    );
    assert_eq!(proposed.structure().blocks[0].kind, TEXT);
    assert_eq!(h.snapshot(3).unwrap().structure().blocks[0].kind, "heading");
    assert_eq!(h.diff(1, 2).unwrap().suggestions, [part]);
    assert_eq!(h.diff(2, 3).unwrap().authors, [PeerId(1)]);
}

#[test]
fn forward_and_reverse_seeks_match_cold_reads_through_moves_joins_and_undo() {
    let mut d = Desk::with(1, &["α", "β", "γ"]);
    let first = d.id(0, "α");
    let last = d.id(0, "γ");
    d.act(0, |e, c, n| e.move_block(c, n, last, None));
    d.act(0, |e, c, n| e.join_with_previous(c, n, first));
    d.act(0, |e, c, n| e.undo(c, n));
    d.act(0, |e, c, n| e.redo(c, n));
    let history = d.people[0]
        .editor
        .version_history(d.client(0).doc())
        .unwrap();
    let mut cursor = history.scrubber();
    let len = history.len();
    let moved = history.diff(3, 4).unwrap();
    assert!(
        moved
            .blocks
            .iter()
            .any(|b| b.id == last && b.before == Some(2) && b.after == Some(0))
    );
    assert!(
        moved
            .blocks
            .iter()
            .all(|b| b.inserted.is_empty() && b.deleted.is_empty())
    );
    assert!(
        history
            .diff(4, 5)
            .unwrap()
            .blocks
            .iter()
            .any(|b| b.id == first && b.after.is_none())
    );
    for index in (0..=len).chain([0, len, 1, len - 1, 2, 2, 4, 0, len]) {
        let seek = cursor.seek(index).unwrap();
        let cold = history.snapshot(index).unwrap();
        assert_eq!(
            seek.structure().blocks,
            cold.structure().blocks,
            "index {index}"
        );
        assert_eq!(seek.doc().canonical_digest(), cold.doc().canonical_digest());
    }
    assert!(cursor.seek(len + 1).is_err());
    let last = cursor.seek(len).unwrap();
    assert_eq!(last.structure().blocks, d.blocks(0));
    assert_eq!(
        last.doc().canonical_digest(),
        d.client(0).doc().canonical_digest()
    );
    d.act(0, |e, c, n| history.restore(e, c, n, 3));
    assert_eq!(d.texts(0), ["α", "β", "γ"]);
    d.act(0, |e, c, n| e.undo(c, n));
    assert_eq!(d.texts(0), ["γα", "β"]);
}

#[test]
fn contested_rewrites_replay_as_versions_and_are_preserved_by_branching() {
    use super::rewrites::rewrite;
    let mut d = Desk::with(2, &["14 days"]);
    rewrite(&mut d, 0, "14", "30");
    rewrite(&mut d, 1, "14", "7 working");
    d.sync();
    let history = d.people[0]
        .editor
        .version_history(d.client(0).doc())
        .unwrap();
    let len = history.len();
    assert_eq!(len, 3);
    let last = history.snapshot(len).unwrap();
    assert_eq!(last.structure().blocks, d.blocks(0));
    assert_eq!(last.structure().blocks[0].open[0].versions.len(), 2);
    let (editor, c) = history
        .fork(len, RoomId::of("disputed"), &ManualSyncRandom::new(1))
        .unwrap();
    assert_eq!(editor.structure(c.doc()).blocks, d.blocks(0));
    d.act(0, |e, c, n| history.restore(e, c, n, 1));
    d.sync();
    d.check();
    assert_eq!(d.texts(0), ["14 days"]);
    assert_eq!(editor.structure(c.doc()).blocks, last.structure().blocks);
}

#[test]
fn one_document_does_not_expose_or_restore_another_in_its_room() {
    use nativeview_editor::Editor;
    use nativeview_sync::{StateKey, SyncClient};
    let mut c = SyncClient::with_peer_id(ROOM, PeerId(9));
    let mut e = Editor::new(DOC, schema());
    let other_key = StateKey::of("unrelated");
    let mut other = Editor::new(other_key, schema());
    let empty = e.version_history(c.doc()).unwrap();
    assert!(empty.is_empty());
    assert!(empty.diff(0, 1).is_err());
    let foreign = other
        .insert_block(&mut c, 1, None, TEXT, "foreign")
        .unwrap();
    e.insert_block(&mut c, 2, None, TEXT, "ours").unwrap();
    other.set_kind(&mut c, 3, foreign, "heading").unwrap();
    let h = e.version_history(c.doc()).unwrap();
    assert_eq!(h.len(), 1);
    let snap = h.snapshot(1).unwrap();
    assert!(snap.doc().read_rga(other_key).is_none());
    assert!(snap.doc().read_text(foreign.text_key()).is_none());
    assert!(h.restore(&mut other, &mut c, 4, 0).is_err());
    let before = c.doc().version_vector().clone();
    h.restore(&mut e, &mut c, 5, 1).unwrap();
    assert_eq!(c.doc().version_vector(), &before);
    h.restore(&mut e, &mut c, 6, 0).unwrap();
    assert!(e.structure(c.doc()).blocks.is_empty());
    assert_eq!(other.structure(c.doc()).blocks[0].text(c.doc()), "foreign");
    assert_eq!(other.structure(c.doc()).blocks[0].kind, "heading");
}

#[test]
fn missing_words_never_become_a_successful_empty_restore() {
    let mut d = Desk::with(1, &["removed"]);
    let id = d.id(0, "removed");
    d.act(0, |e, c, n| e.remove_block(c, n, id));
    d.sync();
    d.join_late();
    let h = d.people[1]
        .editor
        .version_history(d.client(1).doc())
        .unwrap();
    assert!(h.snapshot(1).is_err());
    assert!(h.diff(1, 1).is_err());
    assert!(h.snapshot(h.len()).unwrap().structure().blocks.is_empty());
    assert!(d.try_act(1, |e, c, n| h.restore(e, c, n, 1)).is_err());
}

#[test]
fn branch_rejects_reuse_of_any_original_peer_even_before_their_first_revision() {
    use nativeview_sync::{SyncError, SyncRandom};
    struct Repeated;
    impl SyncRandom for Repeated {
        fn next_u64(&self) -> Result<u64, SyncError> {
            Ok(1)
        }
    }
    let d = Desk::with(2, &["text"]);
    let h = d.people[1]
        .editor
        .version_history(d.client(1).doc())
        .unwrap();
    assert!(h.fork(0, RoomId::of("branch"), &Repeated).is_err());
}

#[test]
fn partial_restore_of_a_delete_survives_time_travel_and_forward_restore() {
    use nativeview_crdt::text::IdSpan;
    let mut d = Desk::with(1, &["abc"]);
    let id = d.id(0, "abc");
    let first = d
        .client(0)
        .doc()
        .read_text(id.text_key())
        .unwrap()
        .visible_spans()
        .next()
        .unwrap();
    d.act(0, |e, c, n| {
        e.delete(c, n, Position::new(id, 0), Position::new(id, 3), false)
    });
    d.act(0, |_, c, n| {
        Ok(c.restore_text(id.text_key(), &[IdSpan::new(first.id, 1)], n)?)
    });
    assert_eq!(d.texts(0), ["a"]);
    let h = d.people[0]
        .editor
        .version_history(d.client(0).doc())
        .unwrap();
    let hidden = h.snapshot(2).unwrap();
    assert_eq!(hidden.structure().blocks[0].text(hidden.doc()), "");
    d.act(0, |e, c, n| h.restore(e, c, n, 1));
    assert_eq!(d.texts(0), ["abc"]);
    d.act(0, |e, c, n| e.undo(c, n));
    assert_eq!(d.texts(0), ["a"]);
}

#[test]
fn compacted_span_tail_preserves_causal_order() {
    let mut d = Desk::with(2, &["a"]);
    let b1 = d.id(0, "a");
    d.act(1, |e, c, n| e.insert_text(c, n, Position::new(b1, 1), "xyz", false));
    d.sync();
    d.act(0, |e, c, n| e.insert_block(c, n, Some(b1), TEXT, "b"));
    d.sync();
    d.act(1, |e, c, n| e.delete(c, n, Position::new(b1, 2), Position::new(b1, 4), false));
    d.sync();
    let stable = d.hub.room().doc().version_vector().clone();
    d.people[0].editor.clear_history();
    let stats = d.people[0].editor.compact(d.hub.room_mut().doc_mut(), &stable);
    assert!(stats.doc.text.removed_chars >= 2);
    let h = d.people[0].editor.version_history(d.hub.room().doc()).unwrap();
    let peer2_pos = h.revisions().iter().position(|r| r.author() == PeerId(2)).unwrap();
    let b2_pos = h.revisions().iter().rposition(|r| r.author() == PeerId(1)).unwrap();
    assert!(peer2_pos < b2_pos && h.revisions()[b2_pos].lamport > h.revisions()[peer2_pos].lamport);
}

#[test]
fn restore_clears_contested_and_proposed_rewrite_deletes() {
    use super::rewrites::passage;
    use nativeview_crdt::says::Stand;
    use nativeview_crdt::{CrdtRecord, TextOp, VersionVector};

    // Contested suggested rewrite: peer 0 accepts while partitioned peer 1 declines.
    let mut d = Desk::with(2, &["14 days"]);
    let p = passage(&d, 1, "14");
    let part = d.act(1, |e, c, n| {
        e.suggest(c, n, &[Edit::Rewrite { passage: p, text: "30".into() }])
    });
    d.sync();
    let sid1 = d.people[1].sid;
    d.hub.partition(sid1);
    d.act(0, |e, c, n| e.accept(c, n, &[part], Keep::New));
    d.act(1, |e, c, n| e.decline(c, n, &[part]));
    d.hub.heal(sid1);
    d.sync();
    assert_eq!(d.blocks(0)[0].open.len(), 1);
    let h = d.people[0].editor.version_history(d.client(0).doc()).unwrap();
    d.act(0, |e, c, n| h.restore(e, c, n, 1));
    d.sync();
    d.check();
    assert_eq!(d.texts(0), ["14 days"]);
    assert!(d.blocks(0)[0].open.is_empty());
    d.act(0, |e, c, n| e.undo(c, n));
    d.sync();
    assert_eq!(d.blocks(0)[0].open.len(), 1);

    // Proposed-Unsaid rewrite at i >= index also switches its TextOp::Delete off.
    let mut pd = Desk::with(2, &["14 days"]);
    let blk = pd.id(0, "14 days");
    let p2 = passage(&pd, 1, "14");
    pd.act(1, |e, c, n| {
        e.suggest(c, n, &[Edit::Rewrite { passage: p2, text: "30".into() }])
    });
    pd.sync();
    let del_op = pd.client(0).doc().full_delta_since(&VersionVector::new()).records.into_iter()
        .find_map(|r| match r {
            CrdtRecord::Text { op: TextOp::Delete { op, .. }, .. } => Some(op),
            _ => None,
        })
        .unwrap();
    assert_eq!(pd.client(0).doc().stand(blk.text_key(), del_op), Stand::Unsaid);
    let ph = pd.people[0].editor.version_history(pd.client(0).doc()).unwrap();
    pd.act(0, |e, c, n| ph.restore(e, c, n, 1));
    assert_eq!(pd.client(0).doc().stand(blk.text_key(), del_op), Stand::Off);
}

#[test]
fn join_onto_empty_block_with_higher_lamport_orders_after_target_birth() {
    let mut d = Desk::with(3, &["second"]);
    let b = d.id(0, "second");
    let sid1 = d.people[1].sid;
    d.hub.partition(sid1);
    d.act(1, |e, c, n| e.insert_text(c, n, Position::new(b, 6), "!", false));
    d.act(1, |e, c, n| {
        e.format(c, n, Position::new(b, 0), Position::new(b, 1), BOLD, Some(&CrdtValue::Bool(true)))
    });
    d.act(1, |e, c, n| e.insert_block(c, n, None, TEXT, ""));
    d.act(2, |e, c, n| e.insert_block(c, n, Some(b), TEXT, "third"));
    d.hub.heal(sid1);
    d.sync();
    d.act(0, |e, c, n| e.join_with_previous(c, n, b));
    d.sync();
    let h = d.people[0].editor.version_history(d.client(0).doc()).unwrap();
    let a_pos = h.revisions().iter().rposition(|r| r.author() == PeerId(2)).unwrap();
    let join_pos = h.revisions().iter().rposition(|r| r.author() == PeerId(1)).unwrap();
    assert!(join_pos > a_pos && h.revisions()[join_pos].lamport > h.revisions()[a_pos].lamport);
    assert_eq!(h.snapshot(h.len()).unwrap().structure().blocks, d.blocks(0));
}

#[test]
fn refused_and_compacted_rga_entries_never_emit_phantom_zero_peer() {
    use nativeview_crdt::{OpId, VersionVector};
    use nativeview_editor::Structure;
    use nativeview_sync::{CrdtRecord, PeerPrincipal, RoomPolicy, SyncRejectReason};

    struct RefusePeer2;
    impl RoomPolicy for RefusePeer2 {
        fn validate_record(
            &self,
            principal: &PeerPrincipal,
            _: &nativeview_sync::SyncDoc,
            _: &CrdtRecord,
            _: &nativeview_sync::People,
        ) -> Result<(), (SyncRejectReason, &'static str)> {
            if principal.peer_id == PeerId(2) {
                return Err((SyncRejectReason::Unauthorized, "no peer 2"));
            }
            Ok(())
        }
    }

    // Part A: refused RGA entry leaves RgaRefused + synthetic RgaDelete(OpId::ZERO).
    let mut rd = Desk::with_policy(2, 1, RefusePeer2);
    let blk = rd.act(0, |e, c, n| e.insert_block(c, n, None, TEXT, "ok"));
    rd.sync();
    rd.act(1, |e, c, n| e.set_kind(c, n, blk, "heading"));
    rd.sync();
    let rh = rd.people[0].editor.version_history(rd.client(0).doc()).unwrap();
    assert!(rh.revisions().iter().all(|r| r.author() != PeerId(0) && r.ids.id != OpId::ZERO));
    assert!(!rh.diff(0, rh.len()).unwrap().authors.contains(&PeerId(0)));
    assert_eq!(rh.snapshot(rh.len()).unwrap().structure().blocks, rd.blocks(0));

    // Part B: compacted RGA tombstone pinned by sibling ordering keeps RgaDelete(OpId::ZERO).
    let mut d = Desk::with(3, &["text"]);
    let b = d.id(0, "text");
    let sid2 = d.people[2].sid;
    d.hub.partition(sid2);
    d.act(0, |e, c, n| e.set_kind(c, n, b, "heading"));
    d.sync();
    d.act(1, |e, c, n| e.set_attribute(c, n, b, 7, Some("x")));
    d.act(2, |e, c, n| e.set_attribute(c, n, b, 8, Some("y")));
    d.hub.heal(sid2);
    d.sync();
    d.act(0, |e, c, n| e.set_kind(c, n, b, TEXT));
    d.sync();
    let stable = d.hub.room().doc().version_vector().clone();
    d.people[0].editor.clear_history();
    let stats = d.people[0].editor.compact(d.hub.room_mut().doc_mut(), &stable);
    assert!(stats.pruned_log_entries >= 1);
    let room_doc = d.hub.room().doc();
    let has_zero_del = room_doc.full_delta_since(&VersionVector::new()).records.iter().any(|r| {
        matches!(r, CrdtRecord::RgaDelete { remove_op, .. } if *remove_op == OpId::ZERO)
    });
    assert!(has_zero_del, "expected retained compacted RGA tombstone");
    let h = d.people[0].editor.version_history(room_doc).unwrap();
    assert!(h.revisions().iter().all(|r| r.author() != PeerId(0) && r.ids.id != OpId::ZERO));
    assert!(!h.diff(0, h.len()).unwrap().authors.contains(&PeerId(0)));
    let snap = h.snapshot(h.len()).unwrap();
    assert_eq!(snap.structure().blocks, Structure::read(room_doc, DOC).blocks);
    assert_eq!(snap.doc().canonical_digest(), room_doc.canonical_digest());
}

#[test]
fn restore_reenables_partially_off_once_delete_without_minting_fresh_delete() {
    use nativeview_crdt::text::IdSpan;
    use nativeview_crdt::{CrdtRecord, TextOp, VersionVector};
    let mut d = Desk::with(1, &["abc"]);
    let id = d.id(0, "abc");
    let first = d.client(0).doc().read_text(id.text_key()).unwrap().visible_spans().next().unwrap();
    d.act(0, |e, c, n| e.delete(c, n, Position::new(id, 0), Position::new(id, 3), false));
    d.act(0, |_, c, n| Ok(c.restore_text(id.text_key(), &[IdSpan::new(first.id, 1)], n)?));
    assert_eq!(d.texts(0), ["a"]);
    let count_deletes = |doc: &nativeview_sync::SyncDoc| {
        doc.full_delta_since(&VersionVector::new()).records.iter().filter(|r| {
            matches!(r, CrdtRecord::Text { op: TextOp::Delete { .. }, .. })
        }).count()
    };
    assert_eq!(count_deletes(d.client(0).doc()), 1);
    let h = d.people[0].editor.version_history(d.client(0).doc()).unwrap();
    d.act(0, |e, c, n| h.restore(e, c, n, 2));
    assert_eq!(d.texts(0), [""]);
    assert_eq!(count_deletes(d.client(0).doc()), 1);
    d.act(0, |e, c, n| e.undo(c, n));
    assert_eq!(d.texts(0), ["a"]);
}

#[test]
fn diff_reports_mark_only_edit_in_suggested_text_and_restore_checks_version_marks() {
    use super::rewrites::{passage, rewrite};
    use nativeview_editor::SuggestedEdit;
    use nativeview_sync::TextCommand;

    let mut d = Desk::with(2, &["hello"]);
    let id = d.id(0, "hello");
    let p = passage(&d, 1, "hello");
    let rw_sug = d.act(1, |e, c, n| {
        e.suggest(c, n, &[Edit::Rewrite { passage: p, text: "world".into() }])
    });
    let ins_sug = d.act(1, |e, c, n| {
        e.suggest(c, n, &[Edit::Insert { after: Some(id), blocks: vec![(TEXT.into(), "added".into())] }])
    });
    d.sync();
    let sugs = d.structure(1).suggestions;
    let rw_key = match &sugs.iter().find(|s| s.id == rw_sug).unwrap().parts[0].edit {
        SuggestedEdit::Rewrite { text, .. } => *text,
        _ => panic!("expected rewrite"),
    };
    let ins_key = match &sugs.iter().find(|s| s.id == ins_sug).unwrap().parts[0].edit {
        SuggestedEdit::Insert { blocks } => blocks[0].1,
        _ => panic!("expected insert"),
    };
    for key in [rw_key, ins_key] {
        d.act(1, |_, c, n| {
            c.edit_text(key, &TextCommand::Mark { range: 0..5, kind: BOLD, value: Some(CrdtValue::Bool(true)) }, n)?;
            Ok(())
        });
    }
    d.sync();
    let h = d.people[0].editor.version_history(d.client(0).doc()).unwrap();
    assert_eq!(h.diff(3, 4).unwrap().suggestions, [rw_sug]);
    assert_eq!(h.diff(4, 5).unwrap().suggestions, [ins_sug]);

    // Open passage version marks are restored and verified by post-check.
    let mut od = Desk::with(2, &["14 days"]);
    rewrite(&mut od, 0, "14", "30");
    rewrite(&mut od, 1, "14", "7 working");
    od.sync();
    let v_key = od.blocks(0)[0].open[0].versions[0].chars().next().unwrap().0;
    od.act(0, |_, c, n| {
        c.edit_text(v_key, &TextCommand::Mark { range: 0..2, kind: BOLD, value: Some(CrdtValue::Bool(true)) }, n)?;
        Ok(())
    });
    od.sync();
    let oh = od.people[0].editor.version_history(od.client(0).doc()).unwrap();
    od.act(0, |e, c, n| oh.restore(e, c, n, 3));
    od.sync();
    assert!(od.blocks(0)[0].open[0].versions[0].marks(od.client(0).doc()).is_empty());
}

#[test]
fn restore_reopens_concurrent_rewrite_passage_after_choose_and_undo() {
    use super::rewrites::{rewrite, seen};

    // After choose(): restoring to concurrent-rewrite checkpoint 3 must succeed despite chosen_by audit.
    let mut d = Desk::with(2, &["14 days"]);
    rewrite(&mut d, 0, "14", "30");
    rewrite(&mut d, 1, "14", "7 working");
    d.sync();
    let open = d.blocks(0)[0].open[0].clone();
    assert_eq!(seen(&d, 0), ["{30|7 working} days"]);
    d.act(0, |e, c, n| e.choose(c, n, open.id, open.versions[0].id));
    d.sync();
    assert!(d.blocks(0)[0].open.is_empty());
    let h = d.people[0].editor.version_history(d.client(0).doc()).unwrap();
    d.act(0, |e, c, n| h.restore(e, c, n, 3));
    d.sync();
    d.check();
    assert_eq!(seen(&d, 0), ["{30|7 working} days"]);

    // After undo(): restoring to concurrent-rewrite checkpoint 3 must also succeed.
    let mut ud = Desk::with(2, &["14 days"]);
    rewrite(&mut ud, 0, "14", "30");
    rewrite(&mut ud, 1, "14", "7 working");
    ud.sync();
    assert_eq!(seen(&ud, 0), ["{30|7 working} days"]);
    ud.act(0, |e, c, n| e.undo(c, n));
    ud.sync();
    assert!(ud.blocks(0)[0].open.is_empty());
    let uh = ud.people[0].editor.version_history(ud.client(0).doc()).unwrap();
    ud.act(0, |e, c, n| uh.restore(e, c, n, 3));
    ud.sync();
    ud.check();
    assert_eq!(seen(&ud, 0), ["{30|7 working} days"]);
}
