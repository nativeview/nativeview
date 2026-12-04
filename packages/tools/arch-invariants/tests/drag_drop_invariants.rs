//! Architectural invariant tests for drag-and-drop lazy listener discipline.

use nativeview_arch_invariants::{assert_no_violations, drag_drop_guard, repo_index};

/// Enforces [INV:drag-drop-zero-idle-listeners].
#[test]
fn web_backend_attaches_zero_idle_drag_listeners() {
    let idx = repo_index();
    let violations = drag_drop_guard::check_drag_drop_zero_idle_listeners(idx);
    assert_no_violations(
        "WebBackend attaches zero DOM drag listeners when no draggable/drop-zone nodes exist ([INV:drag-drop-zero-idle-listeners])",
        &violations,
    );
}
