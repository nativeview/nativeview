//! `[INV:scroll-snap-conformance]`: which nodes a scroll container snaps to, and where a gesture comes to rest,
//! has one Rust reference (`nativeview_layout::for_each_snap_item` and `AxisSnapSolver`). Every native host has
//! a port of its own over the published scene and runs the vectors `nv codegen abi` computes from the reference.

use nativeview_arch_invariants::repo_index;
use nativeview_layout::scene::scroll_snap_conformance::snap_cases;

/// [INV:scroll-snap-conformance] the cases cover what the ports got wrong before.
#[test]
fn conformance_cases_cover_the_drift_prone_scenarios() {
    let cases = snap_cases();
    for topic in [
        "below the nodes of a virtual list",
        "right to left",
        "40 boxes down",
        "document order is not visual order",
        "hidden, fixed and top-layer nodes, and items in items",
        "display: contents",
        "nested scroll containers",
        "every alignment",
        "both axes",
        "no items",
    ] {
        assert!(
            cases.iter().any(|case| case.name.contains(topic)),
            "[INV:scroll-snap-conformance] no conformance case covers `{topic}`"
        );
    }
}

/// [INV:scroll-snap-conformance] every port's suite runs the generated vectors, against its shared walk.
#[test]
fn every_port_runs_the_generated_vectors() {
    let idx = repo_index();
    let ports = [
        ("packages/core/host-cxx/tests/scene/scroll_snap.cpp", "vectors::kVectors"),
        ("packages/core/host-cxx/include/nv/host/scroll_snap.hpp", "for_each_snap_item("),
        ("packages/core/host-swift/Tests/NativeViewHostTests/ScrollSnap.swift", "scrollSnapVectors"),
        ("packages/core/host-swift/Sources/NativeViewHost/scene/ScrollSnap.swift", "func nvForEachSnapItem"),
        ("packages/core/host-java/src/test/java/io/github/nativeview/host/ScrollSnapTest.java", "ScrollSnapVectors.all()"),
        ("packages/core/host-java/src/main/java/io/github/nativeview/host/ScrollSnap.java", "void addItems("),
        ("packages/core/host-dart/test/src/scroll_snap_suite.dart", "scrollSnapVectors"),
        ("packages/core/host-dart/lib/src/scene/scroll_geometry.dart", "void nvForEachSnapItem("),
    ];
    let missing: Vec<String> = ports
        .iter()
        .filter(|(path, needle)| !idx.read_text(path).is_some_and(|text| text.contains(needle)))
        .map(|(path, needle)| format!("{path}: `{needle}`"))
        .collect();
    assert!(
        missing.is_empty(),
        "[INV:scroll-snap-conformance] ports without the reference vectors: {missing:?}"
    );
}

/// [INV:scroll-snap-conformance] a backend asks the walk of its core host for the items, and has none of its own: it would
/// read `scroll_snap_align` for one.
#[test]
fn no_backend_collects_snap_items_itself() {
    let idx = repo_index();
    let fields = ["SCROLL_SNAP_ALIGN", "Layout.scrollSnapAlign", "LayoutTable.scrollSnapAlign"];
    let walks: Vec<&String> = idx
        .tracked
        .iter()
        .filter(|path| path.starts_with("packages/backends/") || path.starts_with("hosts/"))
        .filter(|path| !path.to_lowercase().contains("test") && !path.contains(".generated."))
        .filter(|path| [".java", ".kt", ".swift", ".dart", ".cpp", ".hpp", ".h", ".mm"].iter().any(|end| path.ends_with(end)))
        .filter(|path| idx.read_text(path).is_some_and(|text| fields.iter().any(|field| text.contains(field))))
        .collect();
    assert!(walks.is_empty(), "[INV:scroll-snap-conformance] snap items collected outside `packages/core`: {walks:?}");
}
