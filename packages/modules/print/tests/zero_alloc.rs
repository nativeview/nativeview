use std::sync::Arc;

use nativeview_print::{box_print_host_ops, DirectPrintClient, MemoryPrint};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn capabilities_query_is_zero_alloc_steady_state() {
    let backend = Arc::new(MemoryPrint::default());
    let ops = box_print_host_ops(backend);
    let client =
        DirectPrintClient::from_owned_ops(&ops, nativeview_abi::SurfaceToken::NULL).expect("client");
    // Warm up once
    let _ = client.capabilities().expect("caps");
    let (caps, allocs) = count_allocs(|| client.capabilities().expect("caps"));
    assert!(caps.can_print);
    assert_eq!(allocs, 0, "capabilities() must allocate nothing in steady state");
}
