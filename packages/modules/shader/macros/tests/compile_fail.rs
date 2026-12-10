//! Snapshot-verified compile-fail UI tests (`trybuild`) for `shader!` and `include_shader!`.

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn shader_macro_compile_fail_diagnostics() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/ui/*.rs");
}
