//! Allocation guards for `nativeview-search` hot read paths.

use nativeview_search::{DocumentSet, Facets, Index, IntentEntry, IntentMap, IntentScratch, Selection};

nativeview_test_support::install_counting_allocator!();

#[test]
fn document_set_queries_and_in_place_updates_allocate_zero() {
    let mut set = DocumentSet::none(512);
    for i in (0..512).step_by(3) {
        set.insert(i);
    }

    let (hits, allocs) = nativeview_test_support::count_allocs(|| {
        let mut present = 0usize;
        for i in 0..512 {
            if set.contains(i) {
                present += 1;
            }
        }
        set.insert(42);
        present + set.len() + usize::from(!set.is_empty())
    });

    assert_eq!(allocs, 0, "DocumentSet membership and in-capacity insert must allocate zero");
    assert!(hits > 0);
}

#[test]
fn search_and_facet_counting_stay_bounded() {
    let mut builder = Index::builder(&[4.0, 1.0]);
    for i in 0..64 {
        let title = format!("Component {i}");
        let body = format!("Virtual list and data table item number {i}");
        builder.add(&[title.as_str(), body.as_str()]);
    }
    let index = builder.build();
    let facets = Facets::builder(64)
        .group(4, |d| [d % 4])
        .build();
    let selection = Selection::default();

    // Warm up once before measuring.
    let _ = index.search("table");

    let (count, allocs) = nativeview_test_support::count_allocs(|| {
        let results = index.search("table");
        let counts = facets.count(&results.documents(), &selection);
        counts.of(0).iter().sum::<usize>()
    });

    assert_eq!(count, 64);
    assert!(allocs <= 24, "steady-state search + facet count allocated {allocs} times");
}

#[test]
fn intent_map_steady_state_query_into_allocates_zero() {
    let mut builder = IntentMap::builder()
        .synonym_group(["change", "update", "reset", "modify"])
        .synonym_group(["password", "passphrase", "credentials"])
        .synonym_group(["turn on", "enable", "activate"])
        .synonym("switch on", "turn on")
        .synonym("sign out", "logout");
    builder.add_entry(IntentEntry::new(0).phrases(["change my password", "reset credentials"]));
    builder.add_entry(IntentEntry::new(1).phrases(["turn on dark mode", "switch theme"]));
    builder.add_entry(IntentEntry::new(2).phrases(["logout", "end session"]));
    for i in 3..24 {
        builder.add_entry(IntentEntry::new(i).phrase("dark mode setting"));
    }
    let map = builder.build();

    let mut scratch = IntentScratch::new();
    let mut out = Vec::with_capacity(32);
    // Warm up reusable scratch buffers.
    map.query_into("how do I update my passphrase?", &mut scratch, &mut out);
    assert_eq!(out.first().map(|m| m.target), Some(0));

    let (hits, allocs) = nativeview_test_support::count_allocs(|| {
        let mut total = 0usize;
        for q in [
            "change my password",
            "update my credentials",
            "sign out",
            "switch on dark mode",
            "turn on turn on",
            "sign out sign out",
            "dark mode",
            "   ",
        ] {
            map.query_into(q, &mut scratch, &mut out);
            total += out.len();
        }
        total
    });

    assert!(hits >= 4);
    assert_eq!(allocs, 0, "IntentMap::query_into must allocate zero in steady state");
}
