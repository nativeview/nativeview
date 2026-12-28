//! Zero-allocation steady-state proofs (`CountingAlloc`) for `nativeview-icons-lucide`.

use std::hint::black_box;

use nativeview_icons::IconRegistry;
use nativeview_icons_lucide::{
    get, lookup, mount, IconId, ALL, ARROW_RIGHT, CHECK, CHEVRON_DOWN, EDIT, HOUSE, PACK, SEARCH,
    SQUARE_PEN,
};
use nativeview_store::ResourceStore;
use nativeview_test_support::{install_counting_allocator, measure_allocs};

install_counting_allocator!();

#[test]
fn all_steady_state_lookups_and_warm_intern_are_zero_alloc() {
    // Positive probe verifying CountingAlloc observes real allocations.
    let (_, probe) = measure_allocs(|| black_box(vec![1u8; 32]));
    assert!(probe.allocs >= 1, "CountingAlloc must be active");

    // Warm registry and ResourceStore outside the measured region.
    let registry = IconRegistry::new();
    mount(&registry);

    let mut resources = ResourceStore::default();
    let check_pic = CHECK.resolve().expect("check icon").picture;
    let first_id = resources.intern(&check_pic);
    assert!(!first_id.is_none());
    let dup = resources.intern(&check_pic);
    resources.release(dup);

    // 1. Typed IconId resolution across EVERY canonical icon in the pack = 0 allocs.
    let (_, all_stats) = measure_allocs(|| {
        for &id in ALL {
            let resolved = id.resolve().expect("bundled icon");
            assert!(resolved.picture.as_static_words().is_some());
            black_box(resolved);
        }
    });
    assert_eq!(
        (all_stats.allocs, all_stats.bytes),
        (0, 0),
        "resolving every bundled IconId must perform 0 heap allocations"
    );

    // 2. Module helpers `get`, `lookup` (canonical + alias), `IconId::by_name`, and `PACK.get_words`.
    let (_, lookup_stats) = measure_allocs(|| {
        let a = get(ARROW_RIGHT).expect("arrow-right");
        assert!(a.mirror_rtl());
        let b = lookup("chevron-down").expect("short canonical lookup");
        let c = lookup("lucide:search").expect("full canonical lookup");
        let d = lookup("edit").expect("short alias lookup");
        let e = lookup("lucide:home").expect("full alias lookup");
        let f = IconId::by_name("check").expect("by_name canonical");
        let g = IconId::by_name("lucide:chevron-down").expect("by_name full");
        let h = IconId::by_name("edit").expect("by_name alias");
        let i = IconId::by_name("lucide:home").expect("by_name full alias");
        let w = PACK.get_words(SEARCH.key()).expect("static words");
        assert_eq!(f, CHECK);
        assert_eq!(g, CHEVRON_DOWN);
        assert_eq!(h, SQUARE_PEN);
        assert_eq!(h, EDIT);
        assert_eq!(i, HOUSE);
        black_box((a, b, c, d, e, f, g, h, i, w));
    });
    assert_eq!(
        (lookup_stats.allocs, lookup_stats.bytes),
        (0, 0),
        "get/lookup/by_name/get_words (canonical & alias) must perform 0 heap allocations"
    );

    // 3. Mounted StaticIconPack resolution through IconRegistry + warm ResourceStore::intern = 0 allocs.
    let (_, reg_stats) = measure_allocs(|| {
        let resolved = registry.resolve(CHECK.id()).expect("registry hit");
        let interned = resources.intern(&resolved.picture);
        assert_eq!(interned, first_id);
        resources.release(interned);
        black_box(resolved);
    });
    assert_eq!(
        (reg_stats.allocs, reg_stats.bytes),
        (0, 0),
        "IconRegistry::resolve on mounted Lucide StaticIconPack + warm intern must perform 0 heap allocations"
    );
}
