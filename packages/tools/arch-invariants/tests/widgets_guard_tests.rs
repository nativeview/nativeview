//! Integration guards for `packages/modules/widgets/**`.

use nve_arch_invariants::{assert_no_violations, repo_index, widgets_guard};

/// Enforces `widgets-no-static-init-registry`: zero `inventory`, `linkme`, `ctor`, or
/// `#[used]` / `#[link_section]` link-section registration in `packages/modules/widgets/**`.
#[test]
fn widgets_no_static_init_registry() {
    let idx = repo_index();
    let violations = widgets_guard::check_widgets_no_static_init_registry(idx);
    assert_no_violations("widgets-no-static-init-registry", &violations);
}

/// Enforces `widgets-appex-lean-dag`:
/// 1. `nve-widgets` and `nve-widgets-dioxus` (default features) pull zero `skia-safe`, `taffy`,
///    `subsecond`, `memmap2`, `libloading`, `tokio`, `hyper`, or `serde_json`.
/// 2. `nve-gauge`, `nve-progress`, `nve-date-text`, `nve-toggle` (and their `-web` / `-skia`
///    leaves) have zero dependency on `nve-widgets`, `nve-widgets-dioxus`, or `nve-widgets-web`.
#[test]
fn widgets_appex_lean_dag() {
    let idx = repo_index();
    let violations = widgets_guard::check_widgets_appex_lean_dag(&idx.graph);
    assert_no_violations("widgets-appex-lean-dag", &violations);
}
