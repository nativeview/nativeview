//! Architectural invariant tests for native `nve.svg` rendering on every host.

use nve_arch_invariants::{assert_no_violations, repo_index, svg_native_guard};

/// Enforces [INV:svg-native-every-host].
#[test]
fn every_native_host_draws_svg_with_its_platform_path_api() {
    let violations = svg_native_guard::check_svg_native_every_host(repo_index());
    assert_no_violations(
        "every native host renders nve.svg through its own vector path API ([INV:svg-native-every-host])",
        &violations,
    );
}
