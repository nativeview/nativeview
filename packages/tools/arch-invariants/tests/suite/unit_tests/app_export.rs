//! `dag::app_export`: which `export_nv_app!` invocations export `nv_get_interface`.

use nativeview_arch_invariants::dag::app_export::default_nv_get_interface_exports;

#[test]
fn unit_default_exports_count_only_the_nv_get_interface_form() {
    let src = r#"
nativeview_engine::export_nv_app!(App);
crate::export_nv_app!(Other, symbol = nv_other_get_interface);
mod native_export {
    #[cfg(not(target_arch = "wasm32"))]
    export_nv_app!(super::Generic<Inner>);
}
fn f() { let _ = "export_nv_app!(InString)"; }
// export_nv_app!(InComment);
"#;
    assert_eq!(default_nv_get_interface_exports(src), vec![2, 6]);
    assert!(default_nv_get_interface_exports("export_nv_app!(App, symbol = s);").is_empty());
    assert!(default_nv_get_interface_exports("not rust {").is_empty());
}
