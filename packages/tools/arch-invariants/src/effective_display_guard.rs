//! [INV:host-effective-display]: native hosts hide nodes on the runtime's `box_kinds` scene fact
//! (the full style cascade: `show_on`, `@media`, `@container`, state rules), never on the raw
//! `nve.layout.display` base row, which misses every responsive and state-driven `display`
//! (2026-11-30: the kitchen sink's `show_on`-hidden mobile nav stayed visible as a 0x0 subtree on
//! GTK, Qt and Windows). No production source under `hosts/` or `packages/core/host-*` reads the
//! column; tests and fixtures may write it.

use crate::close_request_guard::{is_comment, is_host_test_path, HOST_SOURCE_EXTS};
use crate::{RepoIndex, Violation};

/// Every spelling of the raw `nve.layout.display` column in the host languages (Rust:
/// `Layout::DISPLAY`, the column's typed id).
pub const RAW_DISPLAY_READS: [&str; 5] = [
    "NVE_TABLE_LAYOUT_DISPLAY",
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

/// Flags each non-comment line of `raw` naming the raw display column.
pub fn scan_raw_display_reads(rel: &str, raw: &str, out: &mut Vec<Violation>) {
    for (i, line) in raw.lines().enumerate() {
        if is_comment(line) {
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

/// Every tracked production host source under `hosts/`, `packages/core/host-*`, and non-Rust
/// `packages/backends/*` (Rust web/skia CSS emitters read `Layout::DISPLAY` to emit styles).
pub fn check_host_raw_display_reads(idx: &RepoIndex) -> Vec<Violation> {
    let mut out = Vec::new();
    let mut scanned = 0usize;
    for rel in idx.tracked.iter().filter(|p| {
        (p.starts_with("hosts/")
            || p.starts_with("packages/core/host-")
            || (p.starts_with("packages/backends/") && !p.ends_with(".rs")))
            && HOST_SOURCE_EXTS.iter().any(|e| p.ends_with(e))
            && !is_host_test_path(p)
            && !p.contains("/generated/")
    }) {
        if let Some(raw) = idx.read_text(rel) {
            scanned += 1;
            scan_raw_display_reads(rel, &raw, &mut out);
        }
    }
    assert!(scanned > 100, "host sources missing: {scanned}");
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
            "t.layout.at(i).bits(NVE_TABLE_LAYOUT_DISPLAY) == NVE_DISPLAY_NONE\n\
             layout.enumValue(r, NveTables.Layout.display)\n\
             t.layout.u32(lr, NveTables.Layout.DISPLAY)\n\
             layout!.enumValue(row, LayoutTable.display)\n\
             let hidden = store.try_row::<Layout>(id).is_some_and(|l| l.display() == Display::None);\n\
             node.row::<Layout>().display()\n\
             row.get(Layout::DISPLAY)\n",
        );
        assert_eq!(bad.len(), 7, "{bad:?}");
        let ok = scan(
            "// NVE_TABLE_LAYOUT_DISPLAY is the base row only\n\
             scene.box_kind(index) == NVE_BOX_KIND_NONE\n\
             NveTables.Layout.displayMode\n\
             let w = store.try_row::<Layout>(id).map(|l| l.width());\n\
             println!(\"{}\", frame0_path.display());\n\
             Layout::DISPLAY_MODE\n",
        );
        assert!(ok.is_empty(), "{ok:?}");
    }
}
