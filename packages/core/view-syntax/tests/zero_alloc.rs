//! `CountingAlloc` zero-allocation proof for `nativeview-view-syntax`:
//! proves `compute_anchor_key` / `AnchorKey::compute` (including Windows `\` separator and
//! leading `./` normalization) performs **0 heap allocations**.

nativeview_test_support::install_counting_allocator!();

use nativeview_test_support::measure_allocs;
use nativeview_view_syntax::{compute_anchor_key, is_direct_root_patchable, AnchorKey};

#[test]
fn compute_anchor_key_and_allowlist_are_zero_alloc() {
    let ((a, b, patchable), stats) = measure_allocs(|| {
        let mut last_a = AnchorKey::NONE;
        let mut last_b = AnchorKey::NONE;
        let mut ok = true;
        for ord in 0..100u32 {
            last_a = compute_anchor_key("./examples/embed-card/src/lib.rs", ord, &[0, 2, 1, 5]);
            last_b = AnchorKey::compute(r".\examples\embed-card\src\lib.rs", ord, &[0, 2, 1, 5]);
            ok &= is_direct_root_patchable("Column") && !is_direct_root_patchable("Button");
        }
        (last_a, last_b, ok)
    });

    assert_eq!(a, b);
    assert_ne!(a, AnchorKey::NONE);
    assert!(patchable);
    assert_eq!(
        stats.allocs, 0,
        "compute_anchor_key must perform 0 heap allocations, got {stats:?}"
    );
}
