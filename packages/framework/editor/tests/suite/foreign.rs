//! Entries no editor would write: from a program with a bug, or from somebody who means harm.

use std::time::{Duration, Instant};

use nativeview_crdt::CrdtValue;
use nativeview_editor::{Change, Edge, Entry, Id, Ids, SegmentId, Stretch, Suggested};
use nativeview_sync::{CborSync, SyncValue};

use super::harness::{DOC, Desk, TEXT};

fn send(desk: &mut Desk, entry: Entry) {
    let sid = desk.people[1].sid;
    let client = desk.hub.client_mut(sid).expect("client");
    client.rga_push(DOC, &CborSync(entry)).expect("push");
    desk.sync();
}

fn replace(text: u64, spans: &[(u64, u32)]) -> Change {
    let ids = |&(seq, len): &(u64, u32)| Ids {
        first: Id { peer: 1, seq },
        len,
    };
    Change::Replace {
        stretches: vec![Stretch {
            text,
            from: Edge::Segment(SegmentId::start(text)),
            to: Edge::End,
            chars: spans.iter().map(ids).collect(),
        }],
        deletes: Vec::new(),
    }
}

/// Whoever claims to come after everything does not get the last word for good.
#[test]
fn an_entry_from_far_ahead_has_no_effect() {
    for rank in [u64::MAX, u64::MAX - 1, 1 << 40] {
        let mut desk = Desk::with(2, &["one", "two"]);
        let one = desk.id(0, "one");
        let kind = |kind: &str| Change::Kind {
            segment: one,
            kind: kind.into(),
        };
        let entry = |change| Entry {
            rank,
            change,
            suggested: None,
        };
        send(&mut desk, entry(kind("image")));
        desk.check();
        assert_eq!(desk.structure(0).unknown_entries, 1);
        assert_eq!(desk.blocks(0)[0].kind, TEXT);
        desk.act(0, |e, c, now| e.set_kind(c, now, one, "heading"));
        desk.sync();
        desk.check();
        assert_eq!(desk.blocks(1)[0].kind, "heading");
    }
}

/// How long a passage claims to be costs nothing. An entry can claim billions; this many are enough to
/// notice, without filling the memory when it goes wrong.
#[test]
fn a_passage_that_claims_millions_of_characters_is_read_at_once() {
    let mut desk = Desk::with(2, &["one", "two"]);
    let text = desk.id(0, "one").text;
    for suggested in [
        Some(Suggested {
            first: None,
            part: 0,
        }),
        None,
    ] {
        let change = replace(text, &[(1, 20_000_000)]);
        let entry = Entry {
            rank: 5,
            change,
            suggested,
        };
        send(&mut desk, entry);
    }
    let start = Instant::now();
    desk.check();
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn an_entry_that_makes_no_sense_is_not_read() {
    let value = |change| {
        let entry = Entry {
            rank: 1,
            change,
            suggested: None,
        };
        CborSync(entry).to_crdt_value().expect("value")
    };
    let read = |spans: &[(u64, u32)]| Entry::from_value(&value(replace(7, spans)));
    assert!(read(&[(1, 5), (9, 1)]).is_some());
    for spans in [
        &[(0, 1)][..],
        &[(1, 0)],
        &[(u64::MAX, 1)],
        &[(u64::MAX - 3, 9)],
    ] {
        assert_eq!(read(spans), None, "{spans:?}");
    }
    let many: Vec<(u64, u32)> = (0..100_000).map(|i| (1 + 2 * i, 1)).collect();
    assert_eq!(read(&many), None);
    assert_eq!(Entry::from_value(&CrdtValue::Bool(true)), None);
}
