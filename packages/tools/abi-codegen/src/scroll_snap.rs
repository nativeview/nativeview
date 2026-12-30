//! Evaluates the scroll-snap reference over its conformance cases
//! (`nativeview_layout::scene::scroll_snap_conformance`, [INV:scroll-snap-conformance]) into the plain data
//! `nativeview-codegen` renders for the host suites. Nothing here decides where scrolling comes to rest.

use nativeview_abi::{NV_BOX_KIND_BOX, NV_BOX_KIND_CONTENTS, NV_BOX_KIND_NONE};
use nativeview_codegen::abi::top_layer_vectors::F;
use nativeview_codegen::{SnapVector, SnapVectorFling, SnapVectorNode};
use nativeview_layout::ScrollAxis;
use nativeview_layout::scene::scroll_snap_conformance::{CONTAINER, SnapCase, SnapNode, snap_cases};
use nativeview_tables::tables::Display;

pub(crate) fn scroll_snap_vectors() -> Vec<SnapVector> {
    snap_cases().iter().map(vector).collect()
}

fn vector(case: &SnapCase) -> SnapVector {
    let verdict = case.evaluate();
    let flings = case.flings.iter().zip(verdict.rests).map(|(fling, (offset, item))| SnapVectorFling {
        is_horizontal: fling.axis == ScrollAxis::X,
        current: F(fling.current),
        projected: F(fling.projected),
        offset: F(offset),
        item: item.map_or(-1, i64::from),
    });
    SnapVector {
        name: case.name,
        container: CONTAINER,
        axis: case.axis as u8,
        strictness: case.strictness as u8,
        padding: case.padding,
        is_rtl: case.is_rtl,
        content_width: F(case.content.0),
        content_height: F(case.content.1),
        nodes: case.nodes.iter().map(node).collect(),
        items: verdict.items,
        flings: flings.collect(),
    }
}

fn node(node: &SnapNode) -> SnapVectorNode {
    SnapVectorNode {
        parent: node.parent,
        x: F(node.rect.x),
        y: F(node.rect.y),
        width: F(node.rect.width),
        height: F(node.rect.height),
        box_kind: match node.display {
            Display::None => NV_BOX_KIND_NONE,
            Display::Contents => NV_BOX_KIND_CONTENTS,
            _ => NV_BOX_KIND_BOX,
        },
        is_top_layer: node.is_top_layer,
        position: node.position as u8,
        align: node.align as u8,
        stop: node.stop as u8,
        axes: node.axes.map_or(-1, |axes| axes as i16),
        overflow: node.overflow as u8,
    }
}
