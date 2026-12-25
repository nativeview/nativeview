//! `CountingAlloc` zero-allocation proof for `nativeview-style-live`:
//! proves scalar `Expr::value` evaluation performs **0 heap allocations** in steady state.

nativeview_test_support::install_counting_allocator!();

use nativeview_style_live::Expr;
use nativeview_test_support::measure_allocs;

#[test]
fn scalar_expr_value_is_zero_alloc() {
    let float_expr = Expr::Float(0.75);
    let int_expr = Expr::Int(42);
    let bool_expr = Expr::Bool(true);

    // Warm the one-time `LazyLock` default theme/env inside `Expr::value`.
    assert_eq!(float_expr.value::<f32>().expect("float"), 0.75);

    let ((f, i, b), stats) = measure_allocs(|| {
        let mut lf = 0.0f32;
        let mut li = 0i32;
        let mut lb = false;
        for _ in 0..64 {
            lf = float_expr.value::<f32>().expect("float");
            li = int_expr.value::<i32>().expect("int");
            lb = bool_expr.value::<bool>().expect("bool");
        }
        (lf, li, lb)
    });

    assert_eq!((f, i, b), (0.75, 42, true));
    assert_eq!(
        stats.allocs, 0,
        "steady-state scalar Expr::value must perform 0 heap allocations, got {stats:?}"
    );
}
