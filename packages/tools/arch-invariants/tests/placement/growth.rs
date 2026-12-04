//! Shrink-only tables, compared with their source at the base commit.

use std::path::Path;
use std::process::Command;

use nativeview_arch_invariants::placement::growth::{
    check_growth, growth_violations, parse_table, scan_growth, table_growth, table_rows,
    trailer_justifications, GrowthInputs, GrowthScan, RATCHET_TABLES,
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
    for t in RATCHET_TABLES {
        let src = std::fs::read_to_string(repo_index().root.join(t.file)).expect("table file");
        let parsed = parse_table(&src, t).unwrap_or_else(|| panic!("{} not found in {}", t.constant, t.file));
        assert!(
            parsed.unparsed_indices.is_empty() && parsed.parsed_elems == parsed.total_elems,
            "{} in {} has {} array elements but only parsed {} (unparsed indices: {:?})",
            t.constant,
            t.file,
            parsed.total_elems,
            parsed.parsed_elems,
            parsed.unparsed_indices
        );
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

    let dup = |rows: &str| format!("pub const BASELINE: &[BaselineEntry] = &[{rows}];");
    let wake = r#"&[("packages/framework/query-dioxus/src/bridge.rs", "WakeNotifier::notify"), ("packages/framework/sync-dioxus/src/bridge.rs", "WakeNotifier::notify")]"#;
    let extra = r#"&[("a/a.rs", "foo"), ("b/b.rs", "foo")]"#;
    let dup_base = dup(&format!("{wake}, {wake}"));
    let dup_added = dup(&format!("{extra}, {wake}, {wake}"));
    let dup_multi = dup(&format!("{wake}, {wake}, {wake}"));
    let dup_shrunk = dup(wake);
    assert_eq!(growth_keys("BASELINE", &dup_base, &dup_added), ["BASELINE a/a.rs(foo), b/b.rs(foo) (new row)"]);
    assert_eq!(
        growth_keys("BASELINE", &dup_base, &dup_multi),
        ["BASELINE packages/framework/query-dioxus/src/bridge.rs(WakeNotifier::notify), packages/framework/sync-dioxus/src/bridge.rs(WakeNotifier::notify) (raised 2 → 3)"]
    );
    assert!(growth_keys("BASELINE", &dup_base, &dup_shrunk).is_empty(), "lowering multiset cardinality is shrinking");
    let rule_a = |rows: &str| format!("pub const RULE_A_LEGACY_FILES: &[&str] = &[{rows}];");
    assert_eq!(
        growth_keys("RULE_A_LEGACY_FILES", &rule_a(r#""a.h""#), &rule_a(r#""a.h", "b.h""#)),
        ["RULE_A_LEGACY_FILES b.h (new row)"]
    );
    assert!(growth_keys("RULE_A_LEGACY_FILES", &rule_a(r#""a.h", "b.h""#), &rule_a(r#""a.h""#)).is_empty());

    let rule_b = |rows: &str| format!("pub const RULE_B_LEGACY_MIRRORS: &[(&str, &str)] = &[{rows}];");
    assert_eq!(
        growth_keys("RULE_B_LEGACY_MIRRORS", &rule_b(r#"("a.h", "NvA")"#), &rule_b(r#"("a.h", "NvA"), ("b.h", "NvB")"#)),
        ["RULE_B_LEGACY_MIRRORS b.h NvB (new row)"]
    );
    assert!(growth_keys("RULE_B_LEGACY_MIRRORS", &rule_b(r#"("a.h", "NvA"), ("b.h", "NvB")"#), &rule_b(r#"("a.h", "NvA")"#)).is_empty());

    let rule_c = |rows: &str| format!("pub const RULE_C_ALLOWED_OFFSET_OF: &[(&str, &str)] = &[{rows}];");
    assert_eq!(
        growth_keys("RULE_C_ALLOWED_OFFSET_OF", &rule_c(r#"("a.rs", "Foo")"#), &rule_c(r#"("a.rs", "Foo"), ("b.rs", "Bar")"#)),
        ["RULE_C_ALLOWED_OFFSET_OF b.rs Bar (new row)"]
    );
    assert!(growth_keys("RULE_C_ALLOWED_OFFSET_OF", &rule_c(r#"("a.rs", "Foo"), ("b.rs", "Bar")"#), &rule_c(r#"("a.rs", "Foo")"#)).is_empty());

    let p2h = |rows: &str| format!("pub const PACKAGES_TO_HOSTS_BASELINE: &[BoundaryBaselineRow] = &[{rows}];");
    assert_eq!(
        growth_keys(
            "PACKAGES_TO_HOSTS_BASELINE",
            &p2h(r#"row("packages/a/CMakeLists.txt", "hosts/apple-common", BoundarySlice::M3b1, "why")"#),
            &p2h(r#"row("packages/a/CMakeLists.txt", "hosts/apple-common", BoundarySlice::M3b1, "why"), row("packages/b/Package.swift", "hosts/swiftui-kit", BoundarySlice::M3b1, "why")"#),
        ),
        ["PACKAGES_TO_HOSTS_BASELINE packages/b/Package.swift hosts/swiftui-kit (new row)"]
    );
    let hsdk = |rows: &str| format!("pub const HOST_SDK_TARGETS_BASELINE: &[BoundaryBaselineRow] = &[{rows}];");
    assert_eq!(
        growth_keys(
            "HOST_SDK_TARGETS_BASELINE",
            &hsdk(r#"row("hosts/apple-common/Package.swift", "NativeViewAppleCore", BoundarySlice::M3b1, "why")"#),
            &hsdk(r#"row("hosts/apple-common/Package.swift", "NativeViewAppleCore", BoundarySlice::M3b1, "why"), row("hosts/new-kit/Package.swift", "NewKit", BoundarySlice::M3b1, "why")"#),
        ),
        ["HOST_SDK_TARGETS_BASELINE hosts/new-kit/Package.swift NewKit (new row)"]
    );
    let trans = |rows: &str| format!("pub const TRANSITIONAL_BACKEND_MODULE_DEPS: &[BoundaryBaselineRow] = &[{rows}];");
    assert_eq!(
        growth_keys(
            "TRANSITIONAL_BACKEND_MODULE_DEPS",
            &trans(""),
            &trans(r#"row("packages/backends/apple/CMakeLists.txt", "nv::svg_cxx", BoundarySlice::M4_1, "why")"#),
        ),
        ["TRANSITIONAL_BACKEND_MODULE_DEPS packages/backends/apple/CMakeLists.txt nv::svg_cxx (new row)"]
    );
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
    let trans_allowed = |rows: &str| format!("pub const TRANSITIONAL_ALLOWED_TARGETS: &[&str] = &[{rows}];");
    assert_eq!(
        growth_keys("TRANSITIONAL_ALLOWED_TARGETS", &trans_allowed(r#""nv::svg_cxx""#), &trans_allowed(r#""nv::svg_cxx", "nv::camera_apple""#)),
        ["TRANSITIONAL_ALLOWED_TARGETS nv::camera_apple (new row)"]
    );

    // An unparseable element inside a ratcheted table is reported instead of silently skipped.
    let p2h_table = RATCHET_TABLES.iter().find(|t| t.constant == "PACKAGES_TO_HOSTS_BASELINE").expect("table");
    let broken = p2h(r#"row("packages/a/CMakeLists.txt", "hosts/apple-common", BoundarySlice::M3b1, "why"), obfuscated_const_row"#);
    let parsed = parse_table(&broken, p2h_table).expect("array exists");
    assert_eq!(parsed.total_elems, 2);
    assert_eq!(parsed.parsed_elems, 1);
    assert_eq!(parsed.unparsed_indices, [1]);

    let dup_table = RATCHET_TABLES.iter().find(|t| t.constant == "BASELINE").expect("BASELINE table");
    let dup_growths = table_growth(dup_table, &table_rows(&dup_base, dup_table).expect("base"), &table_rows(&dup_added, dup_table).expect("head"));
    let dup_v = check_growth(&dup_growths, &[]);
    assert!(dup_v.iter().any(|v| v.reason.contains("Placement-Growth: BASELINE a/a.rs(foo), b/b.rs(foo): <reason>")), "{:?}", reasons(&dup_v));

    let t = RATCHET_TABLES.iter().find(|t| t.constant == "BACKEND_PROD_LOC").expect("table");
    let growths = table_growth(t, &table_rows(&loc("1"), t).expect("rows"), &table_rows(&loc("2"), t).expect("rows"));
    let v = check_growth(&growths, &[]);
    assert!(v.iter().any(|v| v.reason.contains("Placement-Growth: BACKEND_PROD_LOC packages/backends/skia: <reason>")), "{:?}", reasons(&v));
    let j = |s: &str| vec![s.to_string()];
    assert!(check_growth(&growths, &j("BACKEND_PROD_LOC packages/backends/skia: the GPU presenter gains Vulkan video import")).is_empty(), "a justification naming the row");
    assert!(!check_growth(&growths, &j("BACKEND_PROD_LOC packages/backends/skia: short")).is_empty(), "a reason needs >= 24 characters");
    assert!(!check_growth(&growths, &j("BACKEND_PROD_LOC packages/backends/web: the GPU presenter gains video import")).is_empty(), "the key must match");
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

    let dup_file = "packages/tools/arch-invariants/src/dup_functions/baseline.rs";
    let dup_base_src = "pub const BASELINE: &[BaselineEntry] = &[&[(\"a.rs\", \"f\"), (\"b.rs\", \"f\")]];\n";
    let dup_grown_src = "pub const BASELINE: &[BaselineEntry] = &[&[(\"a.rs\", \"f\"), (\"b.rs\", \"f\")], &[(\"c.rs\", \"g\"), (\"d.rs\", \"g\")]];\n";
    let dup_base_commit = commit(root, &[(dup_file, dup_base_src)], "dup base");
    let dup_grown_commit = commit(root, &[(dup_file, dup_grown_src)], "dup grown");
    let (keys, just, _) = growth_keys_of(scan_growth(root, inputs(&dup_base_commit, Some(&dup_grown_commit))));
    assert_eq!(keys, ["BASELINE c.rs(g), d.rs(g)"]);
    assert!(just.is_empty());

    let missing = scan_growth(root, inputs("0123456789012345678901234567890123456789", None));
    assert!(matches!(missing, GrowthScan::Skipped { required: true, .. }), "{missing:?}");
}
