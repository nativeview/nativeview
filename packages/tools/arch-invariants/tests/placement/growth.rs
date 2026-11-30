//! Shrink-only tables, compared with their source at the base commit.

use nve_arch_invariants::placement::growth::{
    check_growth, scan_growth, table_growth, table_rows, trailers, GrowthScan, RATCHET_TABLES,
};
use nve_arch_invariants::{assert_no_violations, repo_index};

use super::reasons;

fn growth_keys(constant: &str, base: &str, head: &str) -> Vec<String> {
    let t = RATCHET_TABLES.iter().find(|t| t.constant == constant).expect("ratcheted table");
    let rows = |src: &str| table_rows(src, t).expect("table parses");
    table_growth(t, &rows(base), &rows(head)).into_iter().map(|g| format!("{} ({})", g.key, g.what)).collect()
}

/// [INV:backend-submodule-allowlist] [INV:backend-prod-loc-ratchet] [INV:host-prod-loc-ratchet]
/// [INV:host-policy-single-source] no placement table grew against the base commit without a
/// `Placement-Growth` justification.
#[test]
fn placement_tables_only_shrink() {
    match scan_growth(&repo_index().root) {
        GrowthScan::Skipped(why) => eprintln!("placement growth check skipped: {why}"),
        GrowthScan::Checked { base, growths, justifications } => {
            let v = check_growth(&growths, &justifications);
            assert_no_violations(&format!("placement tables are shrink-only against {base}"), &v);
        }
    }
}

/// Every ratcheted table exists in today's source (a renamed constant would silently skip).
#[test]
fn every_ratcheted_table_parses() {
    for t in RATCHET_TABLES {
        let src = std::fs::read_to_string(repo_index().root.join(t.file)).expect("table file");
        let rows = table_rows(&src, t).unwrap_or_else(|| panic!("{} not found in {}", t.constant, t.file));
        assert!(!rows.is_empty(), "{} has rows", t.constant);
    }
}

/// Mutation: a new Pending row, a reclassified row, a raised Pending `loc`, a raised LOC ceiling,
/// a new or grown baseline row and a removed ban token are growth; deletions, lowered numbers and
/// reworded reasons are not.
#[test]
fn growth_is_detected_and_needs_a_justification() {
    let allow = |rows: &str| format!("const BACKEND_SUBMODULES: &[BackendSubmodule] = &[{rows}];");
    let base = allow(r#"glue(SKIA, "a.rs", "why one"), pending(SKIA, "b/", Slice::S7, "core", 100, "why two"), render(WEB, "c.rs", "why")"#);
    let head = allow(
        r#"glue(SKIA, "a.rs", "reworded why"), pending(SKIA, "b/", Slice::S7, "core", 101, "why two"), glue(WEB, "c.rs", "why"), pending(WEB, "d.rs", Slice::S1, "x", 5, "why")"#,
    );
    assert_eq!(
        growth_keys("BACKEND_SUBMODULES", &base, &head),
        [
            "BACKEND_SUBMODULES skia/b/ (raised 100 → 101)",
            "BACKEND_SUBMODULES web/c.rs (grade `render` → `glue`)",
            "BACKEND_SUBMODULES web/d.rs (new row)",
        ]
    );
    let shrunk = allow(r#"pending(SKIA, "b/", Slice::S7, "core", 90, "why two")"#);
    assert!(growth_keys("BACKEND_SUBMODULES", &base, &shrunk).is_empty(), "deleting rows and lowering loc is shrinking");

    let loc = |n: &str| format!("pub const BACKEND_PROD_LOC: &[LocCeiling] = &[(\"packages/backends/skia\", {n})];");
    assert_eq!(growth_keys("BACKEND_PROD_LOC", &loc("26_911"), &loc("26_912")), ["BACKEND_PROD_LOC packages/backends/skia (raised 26911 → 26912)"]);
    assert!(growth_keys("BACKEND_PROD_LOC", &loc("26_911"), &loc("20_000")).is_empty());

    let fam = |rows: &str| format!("pub const POLICY_FAMILY_BASELINE: &[FamilyCopy] = &[{rows}];");
    let base = fam(r#"copy("image-cache", "a.swift", 1, Slice::S7)"#);
    let head = fam(r#"copy("image-cache", "a.swift", 2, Slice::S7), copy("image-fit", "b.kt", 1, Slice::S7)"#);
    assert_eq!(growth_keys("POLICY_FAMILY_BASELINE", &base, &head).len(), 2);
    let old_shape = fam(r#"copy("image-cache", "a.swift", Slice::S7)"#);
    let counted = fam(r#"copy("image-cache", "a.swift", 2, Slice::S7)"#);
    assert!(growth_keys("POLICY_FAMILY_BASELINE", &old_shape, &counted).is_empty(), "a column added after the base is not compared");

    let exc = |retired: &str| {
        format!("pub const CAPABILITY_NAME_EXCEPTIONS: &[CapabilityException] = &[CapabilityException {{ path: \"p.rs\", name: \"N\", retired_by: {retired}, why: \"w\" }}];")
    };
    assert_eq!(growth_keys("CAPABILITY_NAME_EXCEPTIONS", &exc("Some(Slice::S10)"), &exc("None")), ["CAPABILITY_NAME_EXCEPTIONS p.rs N (grade `retiring` → `permanent`)"]);

    let tokens = |t: &str| format!("pub const STATIC_TOKENS: &[&str] = &[{t}];");
    assert_eq!(growth_keys("STATIC_TOKENS", &tokens(r#""golden", "tv""#), &tokens(r#""golden""#)), ["STATIC_TOKENS tv (removed from a grow-only table)"]);
    assert!(growth_keys("STATIC_TOKENS", &tokens(r#""golden""#), &tokens(r#""golden", "lru""#)).is_empty());

    let t = RATCHET_TABLES.iter().find(|t| t.constant == "BACKEND_PROD_LOC").expect("table");
    let growths = table_growth(t, &table_rows(&loc("1"), t).expect("rows"), &table_rows(&loc("2"), t).expect("rows"));
    let v = check_growth(&growths, &[]);
    assert!(v.iter().any(|v| v.reason.contains("Placement-Growth: BACKEND_PROD_LOC packages/backends/skia: <reason>")), "{:?}", reasons(&v));
    let msg = "fix: x\n\nbody\n\nPlacement-Growth: BACKEND_PROD_LOC packages/backends/skia: the GPU presenter gains Vulkan video import\n";
    assert!(check_growth(&growths, &trailers(msg)).is_empty(), "a trailer naming the row justifies it");
    assert!(!check_growth(&growths, &trailers("Placement-Growth: BACKEND_PROD_LOC packages/backends/skia: short")).is_empty(), "a reason needs >= 24 characters");
    assert!(!check_growth(&growths, &trailers("Placement-Growth: BACKEND_PROD_LOC packages/backends/web: the GPU presenter gains video import")).is_empty(), "the key must match");
}
