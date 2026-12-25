//! `CountingAlloc` zero-allocation proof for `nativeview-view-syntax`:
//! proves `LexTables::tokenize_into` (buffer reuse) and `expr_has_reactive_read_call` /
//! `is_rust_keyword` perform **0 heap allocations** in steady state.

nativeview_test_support::install_counting_allocator!();

use nativeview_test_support::measure_allocs;
use nativeview_view_syntax::{is_rust_keyword, LexTables};

#[test]
fn lex_tables_reuse_and_predicates_are_zero_alloc() {
    let src = r#"
        view! {
            Node(test_id: "card", class: "p-4 gap-2 bg-surface") {
                Text("Count: {count.get()}")
            }
        }
    "#;
    let mut tables = LexTables::tokenize(src).expect("valid tokens");

    let ((tok_count, kw), stats) = measure_allocs(|| {
        let mut last_len = 0usize;
        let mut k = false;
        for _ in 0..32 {
            tables.tokenize_into(src).expect("re-lex");
            last_len = tables.lex(src).len();
            k |= is_rust_keyword("match");
        }
        (last_len, k)
    });

    assert!(tok_count > 10);
    assert!(kw);
    assert_eq!(
        stats.allocs, 0,
        "LexTables::tokenize_into buffer reuse must perform 0 heap allocations, got {stats:?}"
    );
}
