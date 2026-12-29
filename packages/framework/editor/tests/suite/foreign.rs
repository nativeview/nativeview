//! Entries no editor would write: from a program with a bug, or from somebody who means harm.

use std::time::{Duration, Instant};

use nativeview_crdt::CrdtValue;
use nativeview_editor::{Change, Edge, Entry, Id, Ids, SegmentId, Stretch};
use nativeview_sync::{CborSync, SyncValue};

use super::harness::{DOC, Desk};

fn send(desk: &mut Desk, entry: Entry) {
    let sid = desk.people[1].sid;
    let client = desk.hub.client_mut(sid).expect("client");
    client.rga_push(DOC, &CborSync(entry)).expect("push");
    desk.sync();
}

fn choose_entry(spans: &[(u64, u32)]) -> Change {
    let ids = |&(seq, len): &(u64, u32)| Ids {
        first: Id { peer: 1, seq },
        len,
    };
    Change::Choose {
        place: Id { peer: 1, seq: 1 },
        version: Some(Id { peer: 1, seq: 1 }),
        seen: spans.iter().map(ids).collect(),
    }
}

/// P14: How long a passage or choice span claims to be costs nothing. An entry can claim billions;
/// reading it stays instant.
#[test]
fn a_passage_that_claims_millions_of_characters_is_read_at_once() {
    let mut desk = Desk::with(2, &["one", "two"]);
    let text = desk.id(0, "one").text;
    let replace = Change::Replace {
        stretches: vec![Stretch {
            text,
            from: Edge::Segment(SegmentId::start(text)),
            to: Edge::End,
        }],
        seen_marks: Vec::new(),
    };
    send(
        &mut desk,
        Entry {
            change: replace,
            group: None,
        },
    );
    send(
        &mut desk,
        Entry {
            change: choose_entry(&[(1, 2_000_000_000)]),
            group: None,
        },
    );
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
            change,
            group: None,
        };
        CborSync(entry).to_crdt_value().expect("value")
    };
    let read = |spans: &[(u64, u32)]| Entry::from_value(&value(choose_entry(spans)));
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
