//! [INV:host-effective-display]: native hosts and UI-toolkit backends hide nodes on the runtime's
//! `box_kinds` scene fact (the full style cascade: `show_on`, `@media`, `@container`, state rules),
//! never on the raw `nv.layout.display` base row, which misses every responsive and state-driven
//! `display` (2026-11-30: the kitchen sink's `show_on`-hidden mobile nav stayed visible as a 0x0
//! subtree on GTK, Qt and Windows). No production source under `hosts/`, `packages/core/host-*`,
//! `packages/backends/*`, or `packages/packs/*` (outside the explicit web CSS-emitter files in
//! [`CSS_EMITTER_EXEMPT_FILES`]) reads the column; tests and fixtures may write it.

use crate::close_request_guard::{
    is_comment, is_host_test_or_generated, is_host_test_path, HOST_SOURCE_EXTS,
};
use crate::source_files::{line_in_ranges, rust_cfg_test_ranges};
use crate::{RepoIndex, Violation};

/// CSS emitters (a file, or a directory ending in `/`) that serialize the base `Layout::DISPLAY`
/// into CSS, where the browser's own cascade (`@media`, `@container`, state rules) resolves the
/// effective display, rather than hiding/showing native host views. Every other Rust and native
/// backend under `packages/backends/*` (including `skia-desktop`) is scanned.
pub const CSS_EMITTER_EXEMPT_FILES: &[&str] = &["packages/backends/web/src/css/patch/"];

fn is_css_emitter(rel: &str) -> bool {
    CSS_EMITTER_EXEMPT_FILES.iter().any(|&p| rel == p || (p.ends_with('/') && rel.starts_with(p)))
}

/// Every spelling of the raw `nv.layout.display` column in the host languages (Rust:
/// `Layout::DISPLAY`, the column's typed id).
pub const RAW_DISPLAY_READS: [&str; 5] = [
    "NV_TABLE_LAYOUT_DISPLAY",
    "Layout.display",
    "Layout.DISPLAY",
    "LayoutTable.display",
    "Layout::DISPLAY",
];

/// A Rust host's typed `Layout` row read (`store.try_row::<Layout>(id)`, `node.row::<Layout>()`)
/// whose `.display()` getter returns the raw column.
const RUST_LAYOUT_ROW: &str = "::<Layout>";
const RUST_DISPLAY_GETTER: &str = ".display()";

/// The raw-display spelling `line` contains, if any.
fn raw_display_read(line: &str) -> Option<&'static str> {
    let named = RAW_DISPLAY_READS.into_iter().find(|token| {
        line.match_indices(token).any(|(at, _)| {
            !line[at + token.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        })
    });
    named.or_else(|| {
        let row = line.find(RUST_LAYOUT_ROW)?;
        line[row..].contains(RUST_DISPLAY_GETTER).then_some("row::<Layout>(..).display()")
    })
}

/// Flags each non-comment, non-`#[cfg(test)]` line of `raw` naming the raw display column.
pub fn scan_raw_display_reads(rel: &str, raw: &str, out: &mut Vec<Violation>) {
    let test_ranges = rust_cfg_test_ranges(rel, raw);
    for (i, line) in raw.lines().enumerate() {
        if line_in_ranges(i + 1, &test_ranges) || is_comment(line) {
            continue;
        }
        if let Some(token) = raw_display_read(line) {
            out.push(Violation::new(
                rel,
                i + 1,
                line,
                format!(
                    "Host reads the raw `{token}` column ([INV:host-effective-display]): use the \
                     `box_kinds` scene fact (C++ `SceneReader::box_kind`, Swift `facts.boxKindsAt`, \
                     Java `facts().boxKindsAt`, Dart `facts.boxKindsAt`) or, in Rust, \
                     `LaidOutScene::style_cascade().effective_box`"
                ),
            ));
        }
    }
}

fn is_effective_display_tree(rel: &str) -> bool {
    (rel.starts_with("hosts/")
        || rel.starts_with("packages/core/host-")
        || rel.starts_with("packages/backends/")
        || rel.starts_with("packages/packs/"))
        && HOST_SOURCE_EXTS.iter().any(|e| rel.ends_with(e))
        && !is_css_emitter(rel)
}

/// Pure scanner over `files` using path-only test filtering, for unit and mutation tests covering
/// `hosts/`, `packages/core/host-*`, and `packages/backends/*`.
pub fn scan_effective_display_in<'a>(
    files: impl IntoIterator<Item = &'a str>,
    read: impl Fn(&str) -> Option<String>,
) -> Vec<Violation> {
    let mut out = Vec::new();
    for rel in files
        .into_iter()
        .filter(|p| is_effective_display_tree(p) && !is_host_test_path(p))
    {
        if let Some(raw) = read(rel) {
            scan_raw_display_reads(rel, &raw, &mut out);
        }
    }
    out
}

/// Every tracked production host and backend source under `hosts/`, `packages/core/host-*`, and
/// `packages/backends/*` (excluding [`CSS_EMITTER_EXEMPT_FILES`]).
pub fn check_host_raw_display_reads(idx: &RepoIndex) -> Vec<Violation> {
    let mut out = Vec::new();
    let mut scanned = 0usize;
    for rel in idx.tracked.iter().filter(|p| {
        is_effective_display_tree(p) && !is_host_test_or_generated(idx, p)
    }) {
        if let Some(raw) = idx.read_text(rel) {
            scanned += 1;
            scan_raw_display_reads(rel, &raw, &mut out);
        }
    }
    assert!(scanned > 100, "host sources missing: {scanned}");
    for &p in CSS_EMITTER_EXEMPT_FILES {
        if !idx.tracked.iter().any(|r| r == p || (p.ends_with('/') && r.starts_with(p))) {
            out.push(Violation::new(p, 0, "", "stale CSS_EMITTER_EXEMPT_FILES entry: the path is gone"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(src: &str) -> Vec<Violation> {
        let mut out = Vec::new();
        scan_raw_display_reads("fake.cpp", src, &mut out);
        out
    }

    #[test]
    fn flags_raw_display_reads_in_every_language_and_skips_comments_and_longer_names() {
        let bad = scan(
            "t.layout.at(i).bits(NV_TABLE_LAYOUT_DISPLAY) == NV_DISPLAY_NONE\n\
             layout.enumValue(r, NvTables.Layout.display)\n\
             t.layout.u32(lr, NvTables.Layout.DISPLAY)\n\
             layout!.enumValue(row, LayoutTable.display)\n\
             let hidden = store.try_row::<Layout>(id).is_some_and(|l| l.display() == Display::None);\n\
             node.row::<Layout>().display()\n\
             row.get(Layout::DISPLAY)\n",
        );
        assert_eq!(bad.len(), 7, "{bad:?}");
        let ok = scan(
            "// NV_TABLE_LAYOUT_DISPLAY is the base row only\n\
             scene.box_kind(index) == NV_BOX_KIND_NONE\n\
             NvTables.Layout.displayMode\n\
             let w = store.try_row::<Layout>(id).map(|l| l.width());\n\
             println!(\"{}\", frame0_path.display());\n\
             Layout::DISPLAY_MODE\n",
        );
        assert!(ok.is_empty(), "{ok:?}");
    }

    #[test]
    fn scans_rust_and_native_backends_while_exempting_css_emitters_and_cfg_test() {
        let sources = [
            (
                "packages/backends/skia-desktop/src/window.rs",
                "fn hide(n: Node) -> bool { n.row::<Layout>().display() == Display::None }\n\
                 #[cfg(test)]\nmod tests { fn t() { let _ = Layout::DISPLAY; } }\n",
            ),
            (
                "packages/backends/apple/NativeViewAppleHost.mm",
                "bool hidden = t.layout.at(i).bits(NV_TABLE_LAYOUT_DISPLAY) == 0;\n",
            ),
            (
                "packages/backends/web/src/css/patch/layout.rs",
                "if prop_written(lm, Layout::DISPLAY) {}\n",
            ),
            (
                "packages/backends/web/src/css/rules.rs",
                "if prop_written(lm, Layout::DISPLAY) {}\n",
            ),
            (
                "packages/backends/skia/src/hit_test.rs",
                "fn prod() { let _ = Layout::DISPLAY; }\n",
            ),
            (
                "packages/packs/standard-swift/Sources/NativeViewStandardSwift/BadPack.swift",
                "let hidden = layout.enumValue(r, NvTables.Layout.display) == 0\n",
            ),
        ];
        let paths: Vec<&str> = sources.iter().map(|(p, _)| *p).collect();
        let read = |rel: &str| sources.iter().find(|(p, _)| *p == rel).map(|(_, s)| (*s).to_owned());
        let v = scan_effective_display_in(paths, read);
        let flagged: Vec<&str> = v.iter().map(|x| x.path.as_str()).collect();
        assert_eq!(
            flagged,
            [
                "packages/backends/skia-desktop/src/window.rs",
                "packages/backends/apple/NativeViewAppleHost.mm",
                "packages/backends/web/src/css/rules.rs",
                "packages/backends/skia/src/hit_test.rs",
                "packages/packs/standard-swift/Sources/NativeViewStandardSwift/BadPack.swift",
            ],
            "Rust, native backends (including hit_test.rs), packs and web files outside css/patch/ must be scanned while css/patch/ and #[cfg(test)] are exempt: {v:?}"
        );
    }
}
