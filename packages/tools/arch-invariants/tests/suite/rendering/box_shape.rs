//! Architectural invariant tests for single-source `BoxShape` geometry on every backend.

use nativeview_arch_invariants::{assert_no_violations, box_shape_guard, repo_index, svg_native_guard::Required};
use box_shape_guard::{
    check_sources, check_sources_with_tables, scan_file, BOX_SHAPE_KIND, EXEMPT_BACKENDS, KERNEL_BINDINGS, KERNEL_SITES,
};

/// Enforces [INV:shape-single-source-geometry].
#[test]
fn every_backend_resolves_box_shape_through_the_shared_kernel() {
    let violations = box_shape_guard::check_shape_single_source_geometry(repo_index());
    assert_no_violations(
        "every backend paints and hit-tests BoxShape through the single-source kernel ([INV:shape-single-source-geometry])",
        &violations,
    );
}

/// Synthetic code holding every required token of `file` (as string literals, so unbalanced call
/// tokens such as `emit_box_shape(` still lex as Rust).
fn all_tokens(file: &str) -> String {
    KERNEL_BINDINGS
        .iter()
        .chain(KERNEL_SITES)
        .filter(|r| r.file == file)
        .flat_map(|r| r.tokens.iter().map(|t| format!("x = \"{t}\";\n")))
        .collect()
}

fn reader(file: &'static str, doctored: String) -> impl Fn(&str) -> Option<String> {
    move |f| Some(if f == file { doctored.clone() } else { all_tokens(f) })
}

fn backends() -> Vec<String> {
    let mut dirs: Vec<String> = KERNEL_SITES
        .iter()
        .filter_map(|r| Some(r.file.strip_prefix("packages/backends/")?.split('/').next()?.to_owned()))
        .chain(EXEMPT_BACKENDS.iter().map(|(d, _)| (*d).to_owned()))
        .collect();
    dirs.sort();
    dirs.dedup();
    dirs
}

#[test]
fn every_live_backend_dir_is_listed() {
    let live = repo_index().dirs_in("packages/backends");
    assert_eq!(backends(), live, "KERNEL_SITES + EXEMPT_BACKENDS must name exactly the live backends");
}

#[test]
fn synthetic_sources_with_every_token_pass() {
    let v = check_sources(|f| Some(all_tokens(f)), &backends());
    assert!(v.is_empty(), "{v:?}");
}

#[test]
fn a_kernel_call_only_in_comments_fails() {
    let file = "packages/backends/gtk/ClipFade.cpp";
    for doctored in [
        "// host::resolve_box_shape(bytes, x, y, w, h, 0, sink);\n",
        "/* host::box_shape_contains_point(b, x, y, w, h); */ int x = 0;\n",
        "/// #include \"nv/host/box_shape.hpp\" documented, never included\n",
    ] {
        let v = check_sources(reader(file, doctored.to_owned()), &backends());
        assert!(v.iter().any(|v| v.path == file), "comment-only kernel use must fail: {doctored:?} -> {v:?}");
    }
    let swift = "packages/backends/swiftui/Sources/NativeViewSwiftUI/Scene/Store.swift";
    let v = check_sources(reader(swift, "// NvBoxShape.containsPoint(\n".to_owned()), &backends());
    assert!(v.iter().any(|v| v.path == swift && v.snippet == "NvBoxShape.containsPoint("), "{v:?}");
}

#[test]
fn a_missing_binding_or_site_fails() {
    let v = check_sources(
        |f| (f != "packages/core/host-cxx/include/nv/host/box_shape.hpp").then(|| all_tokens(f)),
        &backends(),
    );
    assert!(v.iter().any(|v| v.reason.contains("missing nv_box_shape_* kernel binding")), "{v:?}");
}

#[test]
fn every_backend_dir_is_covered_or_exempt() {
    let mut dirs = backends();
    dirs.push("tizen".to_owned());
    let v = check_sources(|f| Some(all_tokens(f)), &dirs);
    assert!(
        v.iter().any(|v| v.path == "packages/backends/tizen" && v.reason.contains("neither")),
        "an uncovered backend must fail: {v:?}"
    );

    let without_exempt: Vec<String> = backends().into_iter().filter(|d| d != EXEMPT_BACKENDS[0].0).collect();
    let v = check_sources(|f| Some(all_tokens(f)), &without_exempt);
    assert!(
        v.iter().any(|v| v.path == format!("packages/backends/{}", EXEMPT_BACKENDS[0].0) && v.reason.contains("stale")),
        "a stale exemption must fail: {v:?}"
    );

    let sites = &[Required { file: "packages/backends/qt/Paint.cpp", tokens: &["host::resolve_box_shape("] }];
    let v = check_sources_with_tables(
        |_| Some("host::resolve_box_shape(b);".into()),
        &[],
        sites,
        &["qt".to_owned()],
        &[("qt", "duplicate")],
    );
    assert!(v.iter().any(|v| v.path == "packages/backends/qt" && v.reason.contains("yet is in EXEMPT_BACKENDS")), "{v:?}");
}

#[test]
fn legacy_clip_shape_identifiers_fail() {
    for line in [
        "std::optional<host::ClipShape> clip_path;",
        "let r: Res<ClipShapeRes> = Res::NONE;",
        "#define NV_RES_CLIP_PATH 1",
        "inline constexpr Key64 kClipPathKind = Key64::of(\"x\");",
        "final kind = 'nv.res.clip_path';",
    ] {
        let v = scan_file("packages/backends/gtk/Reconciler.cpp", line);
        assert_eq!(v.len(), 1, "{line:?} -> {v:?}");
        assert_eq!(v[0].line, 1);
    }
}

#[test]
fn live_clip_path_vocabulary_passes() {
    for line in [
        ".clipShape(NvBoxShapeClip(bytes: b))",
        "std::optional<std::vector<uint8_t>> clip_path;",
        "final class NvClipShapes {}",
        "interface ClipShapeTarget { void setClipShape(byte[] shape); }",
        "Visual::clip_path: Res<BoxShapeRes>",
    ] {
        assert!(scan_file("packages/backends/android/X.java", line).is_empty(), "{line:?}");
    }
}

#[test]
fn hardcoded_box_shape_kind_hex_fails_in_every_spelling() {
    let full = BOX_SHAPE_KIND.0;
    let (hi, lo) = (BOX_SHAPE_KIND.hi(), BOX_SHAPE_KIND.lo());
    let upper = format!("0x{full:016X}");
    let split = format!("0x{}_{}", &format!("{full:016x}")[..8], &format!("{full:016x}")[8..]);
    let cxx_sep = format!("0x{}'{}", &format!("{full:016x}")[..8], &format!("{full:016x}")[8..]);
    for line in [
        format!("const kind = 0x{full:016x}ULL;"),
        format!("static const long KIND = {upper}L;"),
        format!("let k = Key64({split});"),
        format!("constexpr uint64_t k = {cxx_sep};"),
        format!("const lo = 0x{lo:08x}, other = 1;"),
        format!("hi: 0x{hi:08X},"),
    ] {
        let v = scan_file("hosts/qt-shell/main.cpp", &line);
        assert_eq!(v.len(), 1, "{line:?} -> {v:?}");
        assert!(v[0].reason.contains("nv.res.box_shape"), "{v:?}");
    }
}

#[test]
fn unrelated_hex_literals_pass() {
    let full = format!("{:016x}", BOX_SHAPE_KIND.0);
    for line in [
        format!("const other = 0x{full}0;"),
        format!("const longer = 0x{}12;", &full[..8]),
        format!("ident_0x{}", &full[8..]),
        "const mask = 0xffffffff;".to_owned(),
    ] {
        assert!(scan_file("packages/backends/web/src/lib.rs", &line).is_empty(), "{line:?}");
    }
}
