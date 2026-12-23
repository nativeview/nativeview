//! Shrink-only tables, compared with their source at the base commit.

use std::path::Path;
use std::process::Command;

use nativeview_arch_invariants::placement::growth::{
    check_growth, check_ratchet_tables_parse, growth_violations, parse_table, scan_growth,
    table_growth, table_rows, trailer_justifications, GrowthInputs, GrowthScan, Row, RATCHET_TABLES,
};
use nativeview_arch_invariants::{assert_no_violations, repo_index};

use super::fixture::Fixture;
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
    let (title, v) = growth_violations(&repo_index().root, GrowthInputs::from_env());
    assert_no_violations(&title, &v);
}

/// Every ratcheted table exists in today's source (a renamed constant would silently skip), and
/// EVERY array element parses into a row (zero silent skips if a row parser breaks or an element
/// uses an unsupported expression shape).
#[test]
fn every_ratcheted_table_parses() {
    assert_no_violations(
        "ratcheted placement tables parse completely",
        &check_ratchet_tables_parse(&repo_index().root),
    );
}

/// Mutation: a new row, a reclassified row, a raised LOC ceiling, a grown exception count,
/// a new allowlist row and a removed ban token are growth; deletions, lowered numbers and
/// reworded reasons are not.
#[test]
fn growth_is_detected_and_needs_a_justification() {
    let allow = |rows: &str| format!("const BACKEND_SUBMODULES: &[BackendSubmodule] = &[{rows}];");
    let base = allow(r#"glue(SKIA, "a.rs", "why one"), infra(SKIA, "b/", "why two"), render(WEB, "c.rs", "why")"#);
    let head = allow(
        r#"glue(SKIA, "a.rs", "reworded why"), infra(SKIA, "b/", "why two"), glue(WEB, "c.rs", "why"), render(WEB, "d.rs", "why")"#,
    );
    assert_eq!(
        growth_keys("BACKEND_SUBMODULES", &base, &head),
        [
            "BACKEND_SUBMODULES web/c.rs (grade `render` → `glue`)",
            "BACKEND_SUBMODULES web/d.rs (new row)",
        ]
    );
    let shrunk = allow(r#"infra(SKIA, "b/", "why two")"#);
    assert!(growth_keys("BACKEND_SUBMODULES", &base, &shrunk).is_empty(), "deleting rows is shrinking");

    let loc = |n: &str| format!("pub const BACKEND_PROD_LOC: &[LocCeiling] = &[(\"packages/backends/skia\", {n})];");
    assert_eq!(growth_keys("BACKEND_PROD_LOC", &loc("26_911"), &loc("26_912")), ["BACKEND_PROD_LOC packages/backends/skia (raised 26911 → 26912)"]);
    assert!(growth_keys("BACKEND_PROD_LOC", &loc("26_911"), &loc("20_000")).is_empty());

    let exc_rows = |rows: &str| format!("pub const CAPABILITY_NAME_EXCEPTIONS: &[CapabilityException] = &[{rows}];");
    let exc_base = exc_rows(r#"shares_word("a.rs", "blur", 1, "why")"#);
    let exc_head = exc_rows(r#"shares_word("a.rs", "blur", 2, "why"), shares_word("b.rs", "canvas", 1, "why")"#);
    assert_eq!(growth_keys("CAPABILITY_NAME_EXCEPTIONS", &exc_base, &exc_head).len(), 2);

    let exc = |retired: &str| {
        format!("pub const CAPABILITY_NAME_EXCEPTIONS: &[CapabilityException] = &[CapabilityException {{ path: \"p.rs\", name: \"N\", count: 1, retired_by: {retired}, why: \"w\" }}];")
    };
    assert_eq!(growth_keys("CAPABILITY_NAME_EXCEPTIONS", &exc("Some(Slice::S10)"), &exc("None")), ["CAPABILITY_NAME_EXCEPTIONS p.rs N (grade `retiring` → `permanent`)"]);

    let tokens = |t: &str| format!("pub const STATIC_TOKENS: &[&str] = &[{t}];");
    assert_eq!(growth_keys("STATIC_TOKENS", &tokens(r#""golden", "tv""#), &tokens(r#""golden""#)), ["STATIC_TOKENS tv (removed from a grow-only table)"]);
    assert!(growth_keys("STATIC_TOKENS", &tokens(r#""golden""#), &tokens(r#""golden", "lru""#)).is_empty());

    let rule_c = |rows: &str| format!("pub const RULE_C_ALLOWED_OFFSET_OF: &[(&str, &str)] = &[{rows}];");
    assert_eq!(
        growth_keys("RULE_C_ALLOWED_OFFSET_OF", &rule_c(r#"("a.rs", "Foo")"#), &rule_c(r#"("a.rs", "Foo"), ("b.rs", "Bar")"#)),
        ["RULE_C_ALLOWED_OFFSET_OF b.rs Bar (new row)"]
    );
    assert!(growth_keys("RULE_C_ALLOWED_OFFSET_OF", &rule_c(r#"("a.rs", "Foo"), ("b.rs", "Bar")"#), &rule_c(r#"("a.rs", "Foo")"#)).is_empty());

    let approved_cmake = |rows: &str| format!("pub const APPROVED_HOST_CMAKE_TARGETS: &[(&str, &str)] = &[{rows}];");
    assert_eq!(
        growth_keys(
            "APPROVED_HOST_CMAKE_TARGETS",
            &approved_cmake(r#"("hosts/android-shell/CMakeLists.txt", "nv_android_shell")"#),
            &approved_cmake(r#"("hosts/android-shell/CMakeLists.txt", "nv_android_shell"), ("hosts/qt-shell/CMakeLists.txt", "nv_qt_lib")"#),
        ),
        ["APPROVED_HOST_CMAKE_TARGETS hosts/qt-shell/CMakeLists.txt nv_qt_lib (new row)"]
    );
    let core_cmake = |rows: &str| format!("pub const CORE_CMAKE_NV_TARGETS: &[&str] = &[{rows}];");
    assert_eq!(
        growth_keys("CORE_CMAKE_NV_TARGETS", &core_cmake(r#""nv::host_cxx""#), &core_cmake(r#""nv::host_cxx", "nv::camera_apple""#)),
        ["CORE_CMAKE_NV_TARGETS nv::camera_apple (new row)"]
    );

    let mod_leaf = |rows: &str| format!("pub const MODULE_FOREIGN_LEAF_LOC_CEILINGS: &[ModuleForeignLeafCeiling] = &[{rows}];");
    assert_eq!(
        growth_keys("MODULE_FOREIGN_LEAF_LOC_CEILINGS", &mod_leaf(r#"("camera", "apple", 400)"#), &mod_leaf(r#"("camera", "apple", 401), ("audio", "android", 300)"#)),
        [
            "MODULE_FOREIGN_LEAF_LOC_CEILINGS audio android (new row)",
            "MODULE_FOREIGN_LEAF_LOC_CEILINGS camera apple (raised 400 → 401)",
        ]
    );
    assert!(growth_keys("MODULE_FOREIGN_LEAF_LOC_CEILINGS", &mod_leaf(r#"("camera", "apple", 400)"#), &mod_leaf(r#"("camera", "apple", 350)"#)).is_empty());

    let ui_prim = |rows: &str| format!("pub const UI_BYPASSES_PRIMITIVES_ALLOWLIST: &[(&str, &str)] = &[{rows}];");
    assert_eq!(
        growth_keys("UI_BYPASSES_PRIMITIVES_ALLOWLIST", &ui_prim(r#"("a.rs", "tabs")"#), &ui_prim(r#"("a.rs", "tabs"), ("a.rs", "switch")"#)),
        ["UI_BYPASSES_PRIMITIVES_ALLOWLIST a.rs switch (new row)"]
    );
    let docs_prim = |rows: &str| format!("pub const DOCS_SHADOW_PRIMITIVES_ALLOWLIST: &[&str] = &[{rows}];");
    assert_eq!(
        growth_keys("DOCS_SHADOW_PRIMITIVES_ALLOWLIST", &docs_prim(r#""a.rs""#), &docs_prim(r#""a.rs", "b.rs""#)),
        ["DOCS_SHADOW_PRIMITIVES_ALLOWLIST b.rs (new row)"]
    );
    let dup_host = |rows: &str| format!("pub const DUPLICATE_HOST_RUNTIME_ALLOWLIST: &[(&str, &str)] = &[{rows}];");
    assert_eq!(
        growth_keys("DUPLICATE_HOST_RUNTIME_ALLOWLIST", &dup_host(r#"("a.swift", "Foo")"#), &dup_host(r#"("a.swift", "Foo"), ("b.swift", "Bar")"#)),
        ["DUPLICATE_HOST_RUNTIME_ALLOWLIST b.swift Bar (new row)"]
    );
    let near_dup = |rows: &str| format!("pub const NEAR_DUP_C_FAMILY_ALLOWLIST: &[(&str, &str)] = &[{rows}];");
    assert_eq!(
        growth_keys("NEAR_DUP_C_FAMILY_ALLOWLIST", &near_dup(r#"("a::f", "b::g")"#), &near_dup(r#"("a::f", "b::g"), ("c::h", "d::k")"#)),
        ["NEAR_DUP_C_FAMILY_ALLOWLIST c::h d::k (new row)"]
    );

    // An unparseable element inside a ratcheted table is reported instead of silently skipped.
    let cmake_table = RATCHET_TABLES.iter().find(|t| t.constant == "APPROVED_HOST_CMAKE_TARGETS").expect("table");
    let broken = approved_cmake(r#"("hosts/android-shell/CMakeLists.txt", "nv_android_shell"), obfuscated_const_row"#);
    let parsed = parse_table(&broken, cmake_table).expect("array exists");
    assert_eq!(parsed.total_elems, 2);
    assert_eq!(parsed.parsed_elems, 1);
    assert_eq!(parsed.unparsed_indices, [1]);

    let t = RATCHET_TABLES.iter().find(|t| t.constant == "BACKEND_PROD_LOC").expect("table");
    let growths = table_growth(t, &table_rows(&loc("1"), t).expect("rows"), &table_rows(&loc("2"), t).expect("rows"));
    let v = check_growth(&growths, &[]);
    assert!(v.iter().any(|v| v.reason.contains("Placement-Growth: BACKEND_PROD_LOC packages/backends/skia: <reason>")), "{:?}", reasons(&v));
    let j = |s: &str| vec![s.to_string()];
    assert!(check_growth(&growths, &j("BACKEND_PROD_LOC packages/backends/skia: the GPU presenter gains Vulkan video import")).is_empty(), "a justification naming the row");
    assert!(!check_growth(&growths, &j("BACKEND_PROD_LOC packages/backends/skia: short")).is_empty(), "a reason needs >= 24 characters");
    assert!(!check_growth(&growths, &j("BACKEND_PROD_LOC packages/backends/web: the GPU presenter gains video import")).is_empty(), "the key must match");
}

/// Mutation: a size the parser cannot read never passes as "no size". It fails to parse in every
/// table with sizes, and a size that disappears from a row is growth.
#[test]
fn a_size_hidden_in_an_expression_is_growth() {
    let row_of = |constant: &str, size: &str| match constant {
        "MODULE_FOREIGN_LEAF_LOC_CEILINGS" => format!(r#"("camera", "apple", {size})"#),
        "CAPABILITY_NAME_EXCEPTIONS" => format!(r#"shares_word("a.rs", "blur", {size}, "why")"#),
        _ => format!(r#"("packages/backends/skia", {size})"#),
    };
    for constant in ["MODULE_FOREIGN_LEAF_LOC_CEILINGS", "BACKEND_PROD_LOC", "HOST_PROD_LOC", "CAPABILITY_NAME_EXCEPTIONS"] {
        let t = RATCHET_TABLES.iter().find(|t| t.constant == constant).expect("ratcheted table");
        let parse = |size: &str| parse_table(&format!("pub const {constant}: &[T] = &[{}];", row_of(constant, size)), t).expect("array");
        for literal in ["8962", "8_962", "8962usize", "(8962)", "8962 as usize"] {
            assert_eq!(parse(literal).rows.values().map(|r| r.size).collect::<Vec<_>>(), [Some(8962)], "{constant} {literal}");
        }
        for hidden in ["8962 + 5000", "BIG", "limits::BIG", "max(1, BIG)", "{ 9999 }", "u32::MAX as usize", "size!()", "BIG.pow(2)", "-1", "\"1\""] {
            let parsed = parse(hidden);
            assert_eq!((parsed.unparsed_indices.as_slice(), parsed.rows.len()), (&[0][..], 0), "{constant} `{hidden}` must fail to parse");
        }
    }
    let sized = |size| std::collections::BTreeMap::from([("k".to_string(), Row { key: "k".into(), grade: String::new(), size })]);
    let t = &RATCHET_TABLES[0];
    assert_eq!(table_growth(t, &sized(Some(7)), &sized(None))[0].what, "size 7 removed");
    assert!(table_growth(t, &sized(None), &sized(Some(7))).is_empty(), "a column added after the base is not compared");

    let near = RATCHET_TABLES.iter().find(|t| t.constant == "NEAR_DUP_C_FAMILY_ALLOWLIST").expect("table");
    let parsed = parse_table(r#"const NEAR_DUP_C_FAMILY_ALLOWLIST: &[P] = &[("a::f", "b::g"), ("a::f", concat!("b", "::h")), ("a::f", "b::g", "c::h")];"#, near).expect("array");
    assert_eq!(parsed.unparsed_indices, [1, 2]);
}

/// An Objective-C selector key holds `: ` itself: the trailer still names exactly that row.
#[test]
fn a_justification_matches_a_key_with_colons() {
    let near = RATCHET_TABLES.iter().find(|t| t.constant == "NEAR_DUP_C_FAMILY_ALLOWLIST").expect("table");
    let rows = |src: &str| table_rows(&format!("const NEAR_DUP_C_FAMILY_ALLOWLIST: &[P] = &[{src}];"), near).expect("rows");
    let growths = table_growth(near, &rows(""), &rows(r#"("a.mm::Target::handleAction:", "b.mm::Target::apply:animated:")"#));
    let key = "NEAR_DUP_C_FAMILY_ALLOWLIST a.mm::Target::handleAction: b.mm::Target::apply:animated:";
    assert_eq!(growths[0].key, key);
    let justified = |j: String| check_growth(&growths, &[j]).is_empty();
    assert!(justified(format!("{key}: the shared target lands with the next slice")));
    assert!(!justified(format!("{key}: too short")));
    assert!(!justified(format!("{key}")));
    assert!(!justified("NEAR_DUP_C_FAMILY_ALLOWLIST a.mm::Target::handleAction: b.mm::Target::other: the shared target lands later".into()));
}

const PLACEMENT: &str = "packages/tools/arch-invariants/src/placement";

fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(root)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn commit(root: &Path, files: &[(&str, &str)], message: &str) -> String {
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, text).expect("write");
    }
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", message]);
    git(root, &["rev-parse", "HEAD"])
}

fn loc(n: u32) -> String {
    format!("pub const BACKEND_PROD_LOC: &[LocCeiling] = &[(\"packages/backends/skia\", {n})];\n")
}

fn inputs(base: &str, head: Option<&str>) -> GrowthInputs {
    GrowthInputs { base: Some(base.into()), head: head.map(String::from), required: true, extra_justifications: Vec::new() }
}

fn growth_keys_of(scan: GrowthScan) -> (Vec<String>, Vec<String>, Option<String>) {
    let checked = match scan {
        GrowthScan::Checked { growths, justifications, note, .. } => Some((growths.into_iter().map(|g| g.key).collect(), justifications, note)),
        GrowthScan::Skipped { .. } => None,
    };
    checked.expect("expected a comparison, not a skip")
}

/// Mutation through git: a table moved to another file is still compared; only real trailers of
/// the range justify (a body line does not); an explicit head commit ignores the working tree;
/// base == head says so; a missing base is a required skip.
#[test]
fn growth_scan_reads_git_history() {
    let fx = Fixture::new("growth-git", &[]);
    let root = fx.root();
    git(root, &["init", "-q", "-b", "main"]);
    let base = commit(root, &[(&format!("{PLACEMENT}/old_place.rs"), &loc(10))], "base");

    let ratchet = format!("{PLACEMENT}/loc_ratchet.rs");
    std::fs::remove_file(root.join(PLACEMENT).join("old_place.rs")).expect("move");
    let body_only = "move and raise\n\nPlacement-Growth: BACKEND_PROD_LOC packages/backends/skia: quoted in a body, not a trailer\n\nmore body";
    let raised = commit(root, &[(&ratchet, &loc(11))], body_only);
    let (keys, just, note) = growth_keys_of(scan_growth(root, inputs(&base, Some(&raised))));
    assert_eq!(keys, ["BACKEND_PROD_LOC packages/backends/skia"], "a moved table is compared by constant name");
    assert!(just.is_empty(), "a body line is no trailer: {just:?}");
    assert!(note.is_none());

    let trailer = "justify\n\nPlacement-Growth: BACKEND_PROD_LOC packages/backends/skia: the presenter gains Vulkan video import";
    let justified = commit(root, &[("README", "x")], trailer);
    assert_eq!(
        trailer_justifications(root, &format!("{base}..{justified}")),
        ["BACKEND_PROD_LOC packages/backends/skia: the presenter gains Vulkan video import"]
    );
    let GrowthScan::Checked { growths, justifications, .. } = scan_growth(root, inputs(&base, Some(&justified))) else { panic!("compared") };
    assert!(check_growth(&growths, &justifications).is_empty(), "{:?}", reasons(&check_growth(&growths, &justifications)));

    std::fs::write(root.join(&ratchet), loc(99)).expect("dirty");
    let (keys, ..) = growth_keys_of(scan_growth(root, inputs(&base, Some(&raised))));
    assert!(keys.iter().all(|k| !k.contains("99")), "an explicit head ignores the working tree");
    let (keys, _, note) = growth_keys_of(scan_growth(root, inputs(&justified, None)));
    assert_eq!(keys, ["BACKEND_PROD_LOC packages/backends/skia"], "uncommitted growth against base == HEAD");
    assert!(note.is_some_and(|n| n.contains("only uncommitted edits")));

    let host = format!("{PLACEMENT}/host_loc.rs");
    let renamed = commit(root, &[(&ratchet, &loc(11)), (&host, "pub const HOST_PROD_LOC: &[LocCeiling] = &[(\"hosts/qt-shell\", 5)];\n")], "rename");
    let (keys, ..) = growth_keys_of(scan_growth(root, inputs(&justified, Some(&renamed))));
    assert_eq!(keys, ["HOST_PROD_LOC (new table)"], "a table absent at the base (new or renamed) is growth");

    let rule_c_file = "packages/tools/arch-invariants/src/single_source_abi_guard/baseline.rs";
    let rule_c_base_src = "pub const RULE_C_ALLOWED_OFFSET_OF: &[(&str, &str)] = &[(\"a.rs\", \"Foo\")];\n";
    let rule_c_grown_src = "pub const RULE_C_ALLOWED_OFFSET_OF: &[(&str, &str)] = &[(\"a.rs\", \"Foo\"), (\"b.rs\", \"Bar\")];\n";
    let rule_c_base_commit = commit(root, &[(rule_c_file, rule_c_base_src)], "rule c base");
    let rule_c_grown_commit = commit(root, &[(rule_c_file, rule_c_grown_src)], "rule c grown");
    let (keys, just, _) = growth_keys_of(scan_growth(root, inputs(&rule_c_base_commit, Some(&rule_c_grown_commit))));
    assert_eq!(keys, ["RULE_C_ALLOWED_OFFSET_OF b.rs Bar"]);
    assert!(just.is_empty());

    // Retiring an empty (0-row) ShrinkOnly table produces zero growth.
    let empty_base = commit(root, &[(rule_c_file, "pub const RULE_C_ALLOWED_OFFSET_OF: &[(&str, &str)] = &[];\n")], "rule c empty");
    let retired_head = commit(root, &[(rule_c_file, "// retired\n")], "rule c retired");
    let (keys, _, _) = growth_keys_of(scan_growth(root, inputs(&empty_base, Some(&retired_head))));
    assert!(keys.is_empty(), "retiring an empty ShrinkOnly table must be zero growth: {keys:?}");

    let missing = scan_growth(root, inputs("0123456789012345678901234567890123456789", None));
    assert!(matches!(missing, GrowthScan::Skipped { required: true, .. }), "{missing:?}");
}
