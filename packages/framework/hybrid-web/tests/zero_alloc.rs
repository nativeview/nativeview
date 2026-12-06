//! Allocation guard for the shared async token table (`TokenTable`): once its map has room, a
//! request round trip (id, insert, take, run) allocates nothing beyond the boxed completion itself.

#![cfg(not(target_arch = "wasm32"))]

use std::cell::Cell;
use std::hint::black_box;
use std::rc::Rc;

use nativeview_hybrid_web::table::TokenTable;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

const ROUNDS: usize = 1_000;

#[test]
fn warm_round_trip_allocates_only_the_capturing_completion() {
    let mut table: TokenTable<u64, ()> = TokenTable::default();
    // Warm-up: the first insert sizes the map.
    let id = table.next_id();
    table.insert(id, (0, 0), Box::new(|_| {}));
    table.take(id).expect("pending")(Ok(0));

    // A non-capturing completion is a zero-sized box: the round trip allocates nothing.
    let ((), allocs) = count_allocs(|| {
        for _ in 0..ROUNDS {
            let id = table.next_id();
            table.insert(id, (0, 0), Box::new(|r| {
                black_box(r.ok());
            }));
            table.take(black_box(id)).expect("pending")(Ok(id));
        }
    });
    assert_eq!(allocs, 0, "warm round trips with a zero-sized completion");
    assert!(table.is_empty());

    // A capturing completion costs exactly its box; the table itself adds nothing.
    let seen = Rc::new(Cell::new(0u64));
    let ((), allocs) = count_allocs(|| {
        for _ in 0..ROUNDS {
            let id = table.next_id();
            let s = Rc::clone(&seen);
            table.insert(id, (0, 0), Box::new(move |r| s.set(s.get() + r.unwrap_or(0))));
            table.take(id).expect("pending")(Ok(1));
        }
    });
    assert_eq!(allocs, ROUNDS, "one box per capturing completion");
    assert_eq!(seen.get(), ROUNDS as u64);
}