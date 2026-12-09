//! `[INV:host-effective-display]`: native hosts hide nodes on the runtime's `box_kinds` scene fact,
//! never on the raw `nv.layout.display` base row.

use nativeview_arch_invariants::{assert_no_violations, effective_display_guard, repo_index};

/// Enforces [INV:host-effective-display]: no production source under `hosts/`,
/// `packages/core/host-*`, `packages/backends/*`, or `packages/packs/*` (outside
/// `CSS_EMITTER_EXEMPT_FILES`) reads the raw layout display column.
#[test]
fn hosts_never_read_the_raw_layout_display_column() {
    assert_no_violations(
        "Hosts hide on the `box_kinds` fact, not the raw layout display ([INV:host-effective-display])",
        &effective_display_guard::check_host_raw_display_reads(repo_index()),
    );
}
