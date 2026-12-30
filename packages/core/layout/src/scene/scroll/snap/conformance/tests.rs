//! The answers of the reference, written by hand: the vectors of the host suites are computed from it, so
//! they cannot tell when it is wrong itself.

use std::collections::BTreeSet;

use nativeview_store::NodeId;
use nativeview_tables::tables::{Display, ScrollSnapAxis};

use super::{CONTAINER, SnapCase, SnapNode, SnapVerdict, snap_cases};

#[test]
fn the_reference_finds_the_items_and_rests_where_css_does() {
    let free = |offset: f32| (offset, None);
    let at = |offset: f32, index: u32| (offset, Some(index));
    let stages = |sign: f32| {
        let at = |offset: f32, index| at(sign * offset, index);
        vec![at(0.0, 0), at(0.0, 0), at(300.0, 1), at(300.0, 1), at(300.0, 1), at(600.0, 2), at(300.0, 1), at(300.0, 1)]
    };
    let expected = [
        ("items below the nodes of a virtual list", vec![6, 11, 16, 21], stages(1.0)),
        ("items below the nodes of a virtual list, right to left", vec![6, 11, 16, 21], stages(-1.0)),
        ("items 40 boxes down", vec![42, 82, 122, 162], vec![at(300.0, 1), at(450.0, 3), at(600.0, 2)]),
        (
            "document order is not visual order",
            vec![5, 7, 9],
            vec![at(0.0, 1), at(300.0, 2), at(600.0, 0), at(300.0, 2)],
        ),
        (
            "hidden, fixed and top-layer nodes, and items in items",
            vec![13, 16, 19],
            vec![at(0.0, 0), at(600.0, 2), at(0.0, 0)],
        ),
        ("display: contents on the way", vec![5, 8, 9], vec![at(0.0, 0), at(300.0, 1), at(600.0, 2)]),
        (
            "nested scroll containers",
            vec![14, 17, 19],
            vec![at(0.0, 0), at(300.0, 1), at(600.0, 2), at(600.0, 2)],
        ),
        (
            "nested items of every alignment near the padded port",
            vec![5, 7, 9],
            vec![at(90.0, 0), free(120.0), at(195.0, 1), at(290.0, 2), free(380.0)],
        ),
        ("both axes", vec![5, 7, 9, 11], vec![at(300.0, 1), at(0.0, 0), at(100.0, 2)]),
        ("no items", vec![], vec![free(130.0), free(600.0)]),
    ];
    let cases = snap_cases();
    assert_eq!(cases.len(), expected.len(), "every case has an answer here");
    for (case, (name, items, rests)) in cases.iter().zip(expected) {
        assert_eq!(case.name, name);
        let rests = rests.into_iter().map(|(offset, item)| (offset + 0.0, item)).collect();
        let items = items.into_iter().map(|slot| NodeId::new(slot, 0)).collect();
        assert_eq!(case.evaluate(), SnapVerdict { items, rests }, "{name}");
    }
}

/// It is not in the top layer, so a host sees no more than a node with `display: contents`.
#[test]
fn an_open_overlay_without_a_box_hides_no_items() {
    let mut case = SnapCase::new("overlay without a box", ScrollSnapAxis::X, 2.0);
    let overlay = SnapNode::page(CONTAINER, 0.0).display(Display::Contents);
    let overlay = case.add(SnapNode { is_top_layer: true, ..overlay });
    let item = case.add(SnapNode::page(overlay, 1.0).start());
    assert_eq!(case.evaluate().items, [item]);
}

#[test]
fn cases_are_well_formed() {
    let cases = snap_cases();
    let names: BTreeSet<_> = cases.iter().map(|case| case.name).collect();
    assert_eq!(names.len(), cases.len(), "case names are unique");
    for case in &cases {
        for (at, node) in case.nodes.iter().enumerate() {
            assert!(node.parent.index() <= at, "{}: a node comes after its parent", case.name);
        }
        assert!(!case.flings.is_empty(), "{}: nothing to resolve", case.name);
    }
}
