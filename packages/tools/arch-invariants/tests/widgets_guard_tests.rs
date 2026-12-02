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
