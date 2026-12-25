//! `CountingAlloc` allocation-budget guard for `nativeview-style-lower`:
//! proves lowering utility classes has stable, bounded allocations per invocation.

nativeview_test_support::install_counting_allocator!();

use nativeview_style_lower::class_statements;
use nativeview_test_support::measure_allocs;

#[test]
fn class_statements_allocations_are_bounded_and_stable() {
    // Warm proc-macro2/syn thread-local state once.
    let _ = class_statements("opacity-50").expect("warm");

    let (first_code, first) = measure_allocs(|| class_statements("p-4 gap-2 opacity-50").expect("lower"));
    let (second_code, second) = measure_allocs(|| class_statements("p-4 gap-2 opacity-50").expect("lower"));

    assert_eq!(first_code.to_string(), second_code.to_string());
    assert_eq!(
        first.allocs, second.allocs,
        "repeated lowering of identical classes must have deterministic allocation count ({first:?} vs {second:?})"
    );
    assert!(
        first.allocs < 256,
        "lowering three simple classes unexpectedly allocated {} times",
        first.allocs
    );
}
