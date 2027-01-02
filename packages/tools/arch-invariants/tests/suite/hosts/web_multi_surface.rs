//! Architectural invariants for multi-surface browser coordination:
//! - `[INV:web-document-host]`
//! - `[INV:web-key-arbitration-child-first]`
//! - `[INV:web-surface-event-ownership]`
//! - `[INV:web-multi-surface-isolation]`

use nativeview_arch_invariants::{assert_no_violations, repo_index, Violation};

fn require_contains(
    idx: &nativeview_arch_invariants::RepoIndex,
    rel: &str,
    needles: &[&str],
    reason: &str,
    violations: &mut Vec<Violation>,
) {
    let Some(content) = idx.read_text(rel) else {
        violations.push(Violation::new(rel, 0, "", format!("missing required file: {reason}")));
        return;
    };
    for &needle in needles {
        if !content.contains(needle) {
            violations.push(Violation::new(
                rel,
                0,
                needle,
                format!("{reason} (missing `{needle}`)"),
            ));
        }
    }
}

fn forbid_contains(
    idx: &nativeview_arch_invariants::RepoIndex,
    rel: &str,
    needles: &[&str],
    reason: &str,
    violations: &mut Vec<Violation>,
) {
    let Some(content) = idx.read_text(rel) else {
        return;
    };
    for &needle in needles {
        if content.contains(needle) {
            violations.push(Violation::new(
                rel,
                0,
                needle,
                format!("{reason} (forbidden `{needle}`)"),
            ));
        }
    }
}

/// Enforces [INV:web-document-host]: multi-surface web documents coordinate through one
/// `document.__nvHost` rendezvous record (`DOCUMENT_HOST_PROTOCOL`, shared append-only cascade,
/// typed byte channels, zero JSON).
#[test]
fn web_document_host_is_single_sourced_versioned_and_json_free() {
    let idx = repo_index();
    let mut violations = Vec::new();
    require_contains(
        idx,
        "packages/backends/web/src/document_host/mod.rs",
        &[
            "pub const DOCUMENT_HOST_PROTOCOL: u32",
            "pub const MOUNT_ROOT_ATTR: &str = \"data-nv-root\"",
            "pub const MOUNT_ROOT_SELECTOR: &str = \"[data-nv-root]\"",
            "pub const MOUNT_ROOT_SCOPE_ATTR: &str = \"data-nv-scope\"",
            "pub mod scope;",
        ],
        "[INV:web-document-host] document_host/mod.rs must define the versioned rendezvous protocol",
        &mut violations,
    );
    require_contains(
        idx,
        "packages/backends/web/src/document_host/wasm.rs",
        &[
            "__nvHost",
            "nv_document_host",
            "nv_publish",
            "nv_subscribe",
            "fallbackStyles",
            "styleNonce",
        ],
        "[INV:web-document-host] document_host/wasm.rs must coordinate via document.__nvHost typed byte channels",
        &mut violations,
    );
    require_contains(
        idx,
        "packages/backends/web/src/document_host/cascade.rs",
        &["flush_document_styles", "fallback_styles", "style_nonce"],
        "[INV:web-document-host] document_host/cascade.rs must maintain one shared append-only stylesheet cascade",
        &mut violations,
    );
    for rel in [
        "packages/backends/web/src/document_host/mod.rs",
        "packages/backends/web/src/document_host/wasm.rs",
        "packages/backends/web/src/document_host/cascade.rs",
        "packages/backends/web/src/document_host/keys.rs",
        "packages/backends/web/src/document_host/scope.rs",
    ] {
        forbid_contains(
            idx,
            rel,
            &["JSON.parse", "JSON.stringify", "serde_json"],
            "[INV:web-document-host] document_host must never use JSON on the coordination protocol",
            &mut violations,
        );
    }
    assert_no_violations(
        "Multi-surface web documents coordinate via document.__nvHost ([INV:web-document-host])",
        &violations,
    );
}

/// Enforces [INV:web-key-arbitration-child-first]: child-first keydown arbitration driven by
/// `plan_key_route`, snapshotting route entries safely and checking `is_consumed() || default_prevented`.
#[test]
fn web_key_arbitration_is_child_first_and_reentrancy_safe() {
    let idx = repo_index();
    let mut violations = Vec::new();
    require_contains(
        idx,
        "packages/backends/web/src/document_host/mod.rs",
        &["pub fn plan_key_route("],
        "[INV:web-key-arbitration-child-first] plan_key_route must define the single key route algorithm",
        &mut violations,
    );
    require_contains(
        idx,
        "packages/backends/web/src/document_host/keys.rs",
        &[
            "plan_key_route(",
            "RunningGuard",
            "DEFERRED_KEY_CLOSURES",
        ],
        "[INV:web-key-arbitration-child-first] document_host/keys.rs must route via plan_key_route with re-entrancy guards",
        &mut violations,
    );
    require_contains(
        idx,
        "packages/backends/web/src/events/keys.rs",
        &[
            "routed_key_disposition",
            "KEY_CONSUMED",
            "KEY_UNCONSUMED",
        ],
        "[INV:web-key-arbitration-child-first] events/keys.rs must return KEY_CONSUMED / KEY_UNCONSUMED from routed_key_disposition",
        &mut violations,
    );
    for rel in [
        "packages/backends/web/src/document_host/mod.rs",
        "packages/backends/web/src/document_host/keys.rs",
        "packages/backends/web/src/events/keys.rs",
    ] {
        forbid_contains(
            idx,
            rel,
            &["KEY_UNCONSUMED_PREVENT_ESCAPE"],
            "[INV:web-key-arbitration-child-first] legacy KEY_UNCONSUMED_PREVENT_ESCAPE must stay deleted",
            &mut violations,
        );
    }
    assert_no_violations(
        "Child-first keydown arbitration bubbles up enclosing mount roots ([INV:web-key-arbitration-child-first])",
        &violations,
    );
}

/// Enforces [INV:web-surface-event-ownership]: every root listener and DOM lookup checks
/// `[data-nv-root]` ownership (`owned_target`, `find_owned_by_id`, `MOUNT_ROOT_SELECTOR`).
#[test]
fn web_surface_event_ownership_enforces_mount_root_boundaries() {
    let idx = repo_index();
    let mut violations = Vec::new();
    require_contains(
        idx,
        "packages/backends/web/src/document_host/wasm.rs",
        &["pub fn owned_target(", "pub fn find_owned_by_id("],
        "[INV:web-surface-event-ownership] document_host/wasm.rs must provide owned_target and find_owned_by_id",
        &mut violations,
    );
    for rel in [
        "packages/backends/web/src/wasm/focus_recovery/mod.rs",
        "packages/backends/web/src/events/pointer/mod.rs",
        "packages/backends/web/src/events/pointer/hover.rs",
        "packages/backends/web/src/events/drag/mod.rs",
        "packages/backends/web/src/events/drag/targets.rs",
        "packages/backends/web/src/events/dom.rs",
    ] {
        require_contains(
            idx,
            rel,
            &["owned_target("],
            "[INV:web-surface-event-ownership] root listeners and focus queries must guard with owned_target",
            &mut violations,
        );
    }
    require_contains(
        idx,
        "packages/modules/web-html/web/src/overlay.rs",
        &["owned_target", "find_owned_by_id"],
        "[INV:web-surface-event-ownership] overlay.rs must scope DOM lookups and close sweeps to its surface",
        &mut violations,
    );
    require_contains(
        idx,
        "packages/modules/inspector/web/src/shortcut.rs",
        &["MOUNT_ROOT_SELECTOR"],
        "[INV:web-surface-event-ownership] inspector/web shortcut.rs must match MOUNT_ROOT_SELECTOR",
        &mut violations,
    );
    assert_no_violations(
        "Every root listener and lookup enforces [data-nv-root] target ownership ([INV:web-surface-event-ownership])",
        &violations,
    );
}

/// Enforces [INV:web-multi-surface-isolation]: DOM ids, ARIA IDREFs, CSS anchor names, and
/// persistence/lifecycle state are isolated per surface instance.
#[test]
fn web_multi_surface_isolation_scopes_ids_anchors_and_persistence() {
    let idx = repo_index();
    let mut violations = Vec::new();
    require_contains(
        idx,
        "packages/backends/web/src/document_host/scope.rs",
        &[
            "pub fn scope_dom_id<",
            "pub fn scope_idref_list<",
            "pub fn write_scoped_anchor_ident(",
        ],
        "[INV:web-multi-surface-isolation] document_host/scope.rs must provide DOM id, IDREF, and anchor scoping",
        &mut violations,
    );
    require_contains(
        idx,
        "packages/backends/web/src/aria.rs",
        &["scope_idref_list"],
        "[INV:web-multi-surface-isolation] aria.rs must scope ARIA IDREF attributes",
        &mut violations,
    );
    require_contains(
        idx,
        "packages/backends/web/src/overlay_anchor/mod.rs",
        &["write_scoped_anchor_ident", "scope_dom_id(id_scope, anchor_id)"],
        "[INV:web-multi-surface-isolation] overlay_anchor.rs must scope CSS anchor identifiers per surface",
        &mut violations,
    );
    require_contains(
        idx,
        "packages/backends/web/src/wasm/dom.rs",
        &["MOUNT_ROOT_SCOPE_ATTR", "pub fn detach_dom("],
        "[INV:web-multi-surface-isolation] wasm/dom.rs must read MOUNT_ROOT_SCOPE_ATTR and detach DOM listeners cleanly",
        &mut violations,
    );
    require_contains(
        idx,
        "packages/backends/web/src/wasm/element.rs",
        &["scope_dom_id"],
        "[INV:web-multi-surface-isolation] the live element sync must scope DOM ids per surface",
        &mut violations,
    );
    require_contains(
        idx,
        "packages/backends/web/src/wasm/inline.rs",
        &["owns_children(store, id)"],
        "[INV:web-multi-surface-isolation] sync_own_text_node must skip owns_children nodes so host style updates never wipe nested islands",
        &mut violations,
    );
    require_contains(
        idx,
        "packages/modules/island/src/lib.rs",
        &["pub fn island_storage_key(", "pub enum IslandState"],
        "[INV:web-multi-surface-isolation] nativeview-island must isolate storage keys and lifecycle transitions",
        &mut violations,
    );
    require_contains(
        idx,
        "packages/modules/island/web/src/lib.rs",
        &["MOUNT_ROOT_SCOPE_ATTR", "write_island_attrs("],
        "[INV:web-multi-surface-isolation] nativeview-island-web must stamp MOUNT_ROOT_SCOPE_ATTR and the shared island attributes",
        &mut violations,
    );
    require_contains(
        idx,
        "hosts/web-shell/src/wasm/island.rs",
        &["IslandState", "island_storage_key", "schema_version_for_slug"],
        "[INV:web-multi-surface-isolation] hosts/web-shell wasm_island.rs must use IslandState, island_storage_key, and canonical schema versions",
        &mut violations,
    );
    assert_no_violations(
        "Multiple surfaces isolate DOM ids, IDREFs, anchor names, persistence, and lifecycle ([INV:web-multi-surface-isolation])",
        &violations,
    );
}
