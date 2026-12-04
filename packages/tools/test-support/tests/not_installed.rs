//! A binary that measures without installing the counting allocator fails loudly instead of
//! reporting a false zero.

#[test]
#[should_panic(expected = "install_counting_allocator!")]
fn measuring_without_the_allocator_panics() {
    let _ = nativeview_test_support::count_allocs(|| vec![1u8; 8]);
}
