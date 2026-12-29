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
