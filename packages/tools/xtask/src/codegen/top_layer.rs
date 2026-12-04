//! Evaluates the top-layer policy reference over its conformance cases
//! (`nativeview_layout::scene::top_layer_conformance`, [INV:top-layer-policy-conformance]) into the plain
//! data `nativeview-codegen` renders for every host suite. Nothing here decides a verdict.

use nativeview_codegen::{PressVector, TopLayerVectors};
use nativeview_layout::scene::top_layer_conformance::{CLOSE_KEY_PROBES, press_cases};

pub(crate) fn top_layer_vectors() -> TopLayerVectors {
    let mut out = TopLayerVectors {
        close_keys: CLOSE_KEY_PROBES.iter().map(|&k| (k, nativeview_abi::is_close_request_key(k))).collect(),
        ..TopLayerVectors::default()
    };
    for case in press_cases() {
        let tree = case.tree.to_vec();
        let tree_index = out.trees.iter().position(|t| *t == tree).unwrap_or_else(|| {
            out.trees.push(tree);
            out.trees.len() - 1
        });
        let v = case.evaluate();
        out.press.push(PressVector {
            name: case.name,
            tree: tree_index,
            overlays: case.overlays.iter().map(|ro| ro.overlay_item()).collect(),
            x: case.x,
            y: case.y,
            hit: case.hit,
            topmost_modal: case.topmost_modal,
            outcome: format!("{:?}", v.press.outcome),
            modal_barrier: v.press.modal_barrier,
            until: v.until,
            dismissed: v.dismissed,
        });
    }
    out
}
