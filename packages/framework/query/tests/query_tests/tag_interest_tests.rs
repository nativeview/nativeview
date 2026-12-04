//! Tests for active tag refcount tracking (`0 -> 1` / `1 -> 0`), coalesced `drain_tag_deltas`,
//! `snapshot_active_tags_into`, `set_tag_interest_callback` token semantics, and zero-alloc
//! steady-state guarantees on `QueryClient`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_query::{QueryClient, QueryOptions};
use nativeview_rpc::Tag64;

use crate::{GetItem, ListItems, ManyTagQuery, ScriptedTransport};

#[test]
fn active_tag_refcounts_deltas_coalescing_and_callback_tokens() {
    let client = QueryClient::new(ScriptedTransport::default());
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_cb = Arc::clone(&hits);
    let tok1 = client.set_tag_interest_callback(Arc::new(move || {
        hits_cb.fetch_add(1, Ordering::AcqRel);
    }));

    let mut snap = Vec::with_capacity(16);
    let mut added = Vec::with_capacity(16);
    let mut removed = Vec::with_capacity(16);

    assert!(!client.snapshot_active_tags_into(&mut snap));
    assert!(snap.is_empty());

    // Subscribe two observers to the same query slot: only 0 -> 1 notifies & adds delta.
    let h1a = client
        .subscribe::<GetItem>(&1, QueryOptions::default())
        .expect("sub 1a");
    assert_eq!(hits.load(Ordering::Acquire), 1);
    let h1b = client
        .subscribe::<GetItem>(&1, QueryOptions::default())
        .expect("sub 1b");
    assert_eq!(hits.load(Ordering::Acquire), 1);

    // Subscribe a different query sharing its own tag.
    let h_list = client
        .subscribe::<ListItems>(&0, QueryOptions::default())
        .expect("sub list");
    assert_eq!(hits.load(Ordering::Acquire), 2);

    assert!(!client.snapshot_active_tags_into(&mut snap));
    assert_eq!(snap.len(), 2);
    assert!(snap.contains(&Tag64::keyed("item", 1)));
    assert!(snap.contains(&Tag64::of("items.list")));

    client.drain_tag_deltas(&mut added, &mut removed);
    assert_eq!(added.len(), 2);
    assert!(removed.is_empty());

    // Unsubscribing 1 of 2 observers on h1 does NOT remove its tag.
    client.unsubscribe(h1a);
    assert_eq!(hits.load(Ordering::Acquire), 2);
    client.drain_tag_deltas(&mut added, &mut removed);
    assert!(added.is_empty() && removed.is_empty());

    // Unsubscribing the 2nd observer transitions 1 -> 0.
    client.unsubscribe(h1b);
    assert_eq!(hits.load(Ordering::Acquire), 3);
    client.drain_tag_deltas(&mut added, &mut removed);
    assert!(added.is_empty());
    assert_eq!(removed, vec![Tag64::keyed("item", 1)]);

    // Coalescing: 0 -> 1 -> 0 before drain cancels out cleanly.
    let h2 = client
        .subscribe::<GetItem>(&2, QueryOptions::default())
        .expect("sub 2");
    client.unsubscribe(h2);
    client.drain_tag_deltas(&mut added, &mut removed);
    assert!(added.is_empty() && removed.is_empty());

    // Coalescing: 1 -> 0 -> 1 before drain cancels out cleanly.
    client.unsubscribe(h_list);
    let h_list2 = client
        .subscribe::<ListItems>(&0, QueryOptions::default())
        .expect("resub list");
    client.drain_tag_deltas(&mut added, &mut removed);
    assert!(added.is_empty() && removed.is_empty());

    // FLAG_SUBSCRIBED_ALL (`ManyTagQuery` has > 128 tags -> overflow_all).
    let h_many = client
        .subscribe::<ManyTagQuery>(&1, QueryOptions::default())
        .expect("sub many");
    assert!(client.snapshot_active_tags_into(&mut snap));
    assert!(client.has_active_subscribed_all());
    client.unsubscribe(h_many);
    assert!(!client.snapshot_active_tags_into(&mut snap));
    assert!(!client.has_active_subscribed_all());

    // Replacing callback invalidates stale token (clear(tok1) is a no-op).
    let hits2 = Arc::new(AtomicUsize::new(0));
    let hits2_cb = Arc::clone(&hits2);
    let tok2 = client.set_tag_interest_callback(Arc::new(move || {
        hits2_cb.fetch_add(1, Ordering::AcqRel);
    }));
    client.clear_tag_interest_callback(tok1);
    client.unsubscribe(h_list2);
    assert_eq!(hits2.load(Ordering::Acquire), 1);
    client.clear_tag_interest_callback(tok2);
    let h3 = client
        .subscribe::<GetItem>(&3, QueryOptions::default())
        .expect("sub 3");
    assert_eq!(hits2.load(Ordering::Acquire), 1);

    // Zero-alloc steady-state guard on snapshot_active_tags_into & drain_tag_deltas.
    #[cfg(not(target_arch = "wasm32"))]
    {
        let (_, allocs) = nativeview_test_support::count_allocs(|| {
            let _ = client.snapshot_active_tags_into(&mut snap);
            client.drain_tag_deltas(&mut added, &mut removed);
        });
        assert_eq!(
            allocs, 0,
            "snapshot_active_tags_into + drain_tag_deltas with pre-sized buffers must do 0 allocs"
        );
    }

    client.unsubscribe(h3);
}
