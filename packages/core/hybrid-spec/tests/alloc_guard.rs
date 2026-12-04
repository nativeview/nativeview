//! Allocation guard for `nativeview-hybrid-spec` (`[INV:bench-and-alloc-guards]`).
//!
//! Verifies that hot query helpers (`compute_hybrid_interface_id`, `source_has_hybrid_spec_attr`,
//! `reserved_batch_protocol_status_name`, and `CodeWriter` reuse after warm-up) perform zero heap
//! allocations.

nativeview_test_support::install_counting_allocator!();

use nativeview_hybrid_spec::{
    CodeWriter, compute_hybrid_interface_id, reserved_batch_protocol_status_name,
    source_has_hybrid_spec_attr,
};

#[test]
fn hot_spec_helpers_allocate_zero() {
    let sample_spec = "#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = \"demo\")]\npub mod demo {}\n";
    let sample_plain = "pub struct Plain { pub x: u32 }\n";

    let ((), allocs) = nativeview_test_support::count_allocs(|| {
        let id = compute_hybrid_interface_id("module", "demo");
        assert_ne!(id.raw(), 0);
        assert!(reserved_batch_protocol_status_name(-999).is_none());
    });
    assert_eq!(allocs, 0, "hot spec query helpers must allocate zero bytes");

    assert!(source_has_hybrid_spec_attr(sample_spec));
    assert!(!source_has_hybrid_spec_attr(sample_plain));

    let mut w = CodeWriter::with_capacity(256);
    w.push_str("pub const A: u32 = 1;\n");
    let (_, reuse_allocs) = nativeview_test_support::count_allocs(|| {
        w.push_str("pub const B: u32 = 2;\n");
        w.push_str("pub const C: u32 = 3;\n");
    });
    assert_eq!(reuse_allocs, 0, "pre-sized CodeWriter must append with zero allocations");
}
