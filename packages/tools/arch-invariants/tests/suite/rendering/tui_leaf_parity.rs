//! Mechanical `[INV:tui-leaf-parity]` guard and mutation tests: every module with a `skia/` leaf
//! also ships a `tui/` leaf or appears in the shrink-only `TUI_LEAF_EXEMPTIONS` allowlist.

use std::collections::{BTreeMap, BTreeSet};

use nativeview_arch_invariants::placement::growth::{
    parse_table, table_growth, Direction, RATCHET_TABLES,
};
use nativeview_arch_invariants::tui_guard::{
    check_tui_leaf_parity, check_tui_leaf_parity_with, discover_module_leaves, TuiLeafExemption,
    EXEMPTIONS_FILE, TUI_LEAF_EXEMPTIONS,
};
use nativeview_arch_invariants::{assert_no_violations, repo_index};

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// Enforces [INV:tui-leaf-parity]: every `packages/modules/<cap>/` with a `skia/` leaf also ships
/// a `tui/` leaf (`packages/modules/<cap>/tui/Cargo.toml`) or appears in the shrink-only
/// `TUI_LEAF_EXEMPTIONS` allowlist with a concrete reason, and no allowlist entry is stale.
#[test]
fn inv_tui_leaf_parity() {
    let idx = repo_index();
    let (skia, tui) = discover_module_leaves(idx);
    assert!(
        skia.len() >= 25,
        "expected >= 25 skia module leaves, found {}",
        skia.len()
    );
    assert!(
        tui.len() >= 20,
        "expected >= 20 tui module leaves, found {}",
        tui.len()
    );
    let violations = check_tui_leaf_parity(idx);
    assert_no_violations(
        "Every skia/ module leaf has a tui/ leaf or shrink-only exemption ([INV:tui-leaf-parity])",
        &violations,
    );
}

#[test]
fn tui_leaf_parity_catches_missing_tui_leaf_and_stale_or_invalid_exemptions() {
    let skia = set(&["button", "inspector", "slider", "splash"]);
    let tui = set(&["button", "slider"]);
    let valid_exemptions = [
        TuiLeafExemption {
            module: "inspector",
            why: "Visual GPU/DOM layout and recomposition overlay inspector; non-terminal host chrome.",
        },
        TuiLeafExemption {
            module: "splash",
            why: "Native OS app launch/boot screen hold and handoff overlay; no terminal boot screen.",
        },
    ];
    assert!(
        check_tui_leaf_parity_with(&skia, &tui, &valid_exemptions).is_empty(),
        "valid parity + exemptions must pass"
    );

    // 1. Adding a skia leaf without a tui leaf or exemption fails.
    let mut skia_plus = skia.clone();
    skia_plus.insert("new-widget".to_owned());
    let v = check_tui_leaf_parity_with(&skia_plus, &tui, &valid_exemptions);
    assert_eq!(v.len(), 1, "expected 1 missing-tui violation, got: {v:?}");
    assert_eq!(v[0].path, "packages/modules/new-widget/skia");
    assert!(v[0].reason.contains("no `tui/` leaf"));

    // 2. Allowlisted module gaining a tui leaf fails immediately as stale.
    let mut tui_gained = tui.clone();
    tui_gained.insert("inspector".to_owned());
    let v = check_tui_leaf_parity_with(&skia, &tui_gained, &valid_exemptions);
    assert_eq!(v.len(), 1, "expected 1 stale-gained-tui violation, got: {v:?}");
    assert_eq!(v[0].path, EXEMPTIONS_FILE);
    assert!(v[0].reason.contains("stale") && v[0].reason.contains("inspector"));

    // 3. Allowlisted module with no skia leaf fails as stale.
    let mut skia_removed = skia.clone();
    skia_removed.remove("splash");
    let v = check_tui_leaf_parity_with(&skia_removed, &tui, &valid_exemptions);
    assert_eq!(v.len(), 1, "expected 1 stale-no-skia violation, got: {v:?}");
    assert!(v[0].reason.contains("no `skia/` leaf") && v[0].reason.contains("splash"));

    // 4. Short `why`, duplicate entry, and unsorted order all fail.
    let bad_exemptions = [
        TuiLeafExemption { module: "splash", why: "too short" },
        TuiLeafExemption {
            module: "inspector",
            why: "Visual GPU/DOM layout and recomposition overlay inspector; non-terminal host chrome.",
        },
        TuiLeafExemption {
            module: "inspector",
            why: "Visual GPU/DOM layout and recomposition overlay inspector; non-terminal host chrome.",
        },
    ];
    let v = check_tui_leaf_parity_with(&skia, &tui, &bad_exemptions);
    assert!(
        v.iter().any(|x| x.reason.contains("sorted alphabetically")),
        "unsorted exemptions must fail: {v:?}"
    );
    assert!(
        v.iter().any(|x| x.reason.contains("duplicate")),
        "duplicate exemptions must fail: {v:?}"
    );
    assert!(
        v.iter().any(|x| x.reason.contains(">= 24 characters")),
        "short exemption reason must fail: {v:?}"
    );
}

#[test]
fn tui_leaf_parity_exemptions_table_is_shrink_only_ratcheted() {
    let entry = RATCHET_TABLES
        .iter()
        .find(|t| t.constant == "TUI_LEAF_EXEMPTIONS")
        .expect("TUI_LEAF_EXEMPTIONS must be registered in RATCHET_TABLES");
    assert_eq!(entry.file, EXEMPTIONS_FILE);
    assert_eq!(entry.direction, Direction::ShrinkOnly);

    let src = repo_index()
        .read_text(EXEMPTIONS_FILE)
        .expect("read native/tui.rs");
    let parsed = parse_table(&src, entry).expect("parse TUI_LEAF_EXEMPTIONS");
    assert!(
        parsed.unparsed_indices.is_empty(),
        "every TUI_LEAF_EXEMPTIONS element must parse: {parsed:?}"
    );
    assert_eq!(parsed.parsed_elems, TUI_LEAF_EXEMPTIONS.len());

    // Shrinking (removing an exemption) is zero growth.
    let mut shrunk = parsed.rows.clone();
    shrunk.remove("inspector");
    assert!(
        table_growth(entry, &parsed.rows, &shrunk).is_empty(),
        "removing a TUI_LEAF_EXEMPTIONS row must produce zero growth"
    );

    // Growing (adding a new exemption) is caught as growth.
    let mut grown: BTreeMap<_, _> = parsed.rows.clone();
    let sample = grown.values().next().expect("non-empty table").clone();
    let mut added = sample;
    added.key = "new-module".to_owned();
    grown.insert("new-module".to_owned(), added);
    let growths = table_growth(entry, &parsed.rows, &grown);
    assert_eq!(growths.len(), 1, "adding a row must be flagged as growth: {growths:?}");
    assert_eq!(growths[0].key, "TUI_LEAF_EXEMPTIONS new-module");
}
