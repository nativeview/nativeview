//! Heap-allocation guard verifying bounded allocation budgets on `nativeview-ssr` hot helpers
//! (`generate_csp_nonce` and `SsrLocalPool` metadata accessors) and on streamed slot deltas
//! (`SsrStyleTracker` cost independent of how many rules were already sent).


use nativeview_backend_web::WebBackend;
use nativeview_tables::tables::Visual;
use nativeview_ssr::{generate_csp_nonce, SsrPageOptions, StreamPlan};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

fn rgb(i: u32) -> Rgba {
    Rgba::rgb((i % 251) as u8, (i / 251 % 251) as u8, 7)
}

/// Heap allocations of one `render_ssr_subtree_delta` that streams a 2-node slot with ONE new
/// rule after a shell that already sent `prior` distinct rules.
fn delta_allocations_after(prior: u32) -> usize {
    let web = WebBackend::new();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let parent = {
        let mut tx = store.tx();
        let mut kids: Vec<NodeId> = (0..prior)
            .map(|i| {
                let n = tx.create();
                tx.edit::<Visual>(n).background(rgb(i));
                n
            })
            .collect();
        let parent = tx.create();
        let sent = tx.create();
        tx.edit::<Visual>(sent).background(rgb(0));
        tx.set_children(parent, &[sent]);
        kids.push(parent);
        tx.set_children(NodeId::ROOT, &kids);
        tx.commit_into(&mut changes);
        parent
    };
    let mut shell = web.render_ssr_streaming_shell(&store).expect("shell renders");
    assert_eq!(shell.ssr.rule_hashes.len(), prior as usize, "one rule per prior node");
    {
        let mut tx = store.tx();
        let fresh = tx.create();
        tx.edit::<Visual>(fresh).background(Rgba::rgb(1, 2, 250));
        tx.append_child(parent, fresh);
        tx.commit_into(&mut changes);
    }
    let (delta, allocs) =
        count_allocs(|| web.render_ssr_subtree_delta(&store, parent, &mut shell.style_tracker));
    assert_eq!(delta.rule_hashes.len(), 1, "only the new rule is streamed: {delta:?}");
    allocs
}

#[test]
fn counting_alloc_isolates_current_thread_and_observes_allocations() {
    nativeview_test_support::assert_counts_only_this_thread();
}

#[test]
fn slot_delta_allocations_do_not_scale_with_previously_sent_rules() {
    let small = delta_allocations_after(10);
    let large = delta_allocations_after(1_000);
    // Equal up to amortized container growth (`Vec` / hash-set doubling).
    assert!(
        large <= small + 3,
        "delta after 1000 sent rules allocated {large}, after 10 allocated {small}: \
         per-chunk cost must not re-seed every sent hash"
    );
}

#[test]
fn csp_nonce_and_options_have_strictly_bounded_allocations() {
    // Warm up OS RNG once before measuring.
    let _ = generate_csp_nonce().unwrap();

    let (nonce, nonce_allocs) = count_allocs(|| generate_csp_nonce().unwrap());
    assert_eq!(nonce.len(), 24);
    assert!(
        nonce_allocs <= 1,
        "generate_csp_nonce should perform at most 1 String allocation, did {nonce_allocs}"
    );

    let ((_plan, _page), plan_allocs) =
        count_allocs(|| (StreamPlan::default(), SsrPageOptions::new("", WebBackend::new)));
    assert_eq!(
        plan_allocs,
        0,
        "StreamPlan::default() and SsrPageOptions::new(\"\", WebBackend::new) must perform 0 heap allocations"
    );
}
