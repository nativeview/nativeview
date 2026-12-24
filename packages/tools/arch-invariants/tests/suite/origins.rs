//! `[INV:origins-reach-the-app]`: what is on screen leads to the app's source, not into the engine.

use nativeview_arch_invariants::{assert_no_violations, guards, repo_index};

/// Enforces [INV:origins-reach-the-app]: every builder on an element or a style passes its caller
/// on, and every app around another app answers DevTools.
#[test]
fn builders_pass_their_caller_on_and_apps_answer_devtools() {
    assert_no_violations(
        "Places lead to the app ([INV:origins-reach-the-app])",
        &guards::origins::check_origins_reach_the_app(repo_index()),
    );
}
