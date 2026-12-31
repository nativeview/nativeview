//! Evaluates the reference of the press that moves the focus over its conformance cases
//! (`nativeview_engine::press_focus::conformance`, [INV:press-focus-conformance]) into the plain data `nativeview-codegen`
//! renders for the host suites. Nothing here decides which press it is or where the focus goes.

use nativeview_codegen::abi::top_layer_vectors::F;
use nativeview_codegen::{FocusPressStep, FocusPressVector, FocusTargetNode, FocusTargetPress, FocusTargetVector};
use nativeview_engine::press_focus::conformance::{focus_press_cases, focus_target_cases};

pub(crate) fn focus_target_vectors() -> Vec<FocusTargetVector> {
    focus_target_cases()
        .iter()
        .map(|case| {
            let verdict = case.evaluate();
            let nodes = case.nodes.iter().zip(verdict.focusable).map(|(node, is_focusable)| FocusTargetNode {
                parent: node.parent,
                keeps_focus: node.keeps_focus,
                is_focusable,
            });
            let presses = case.presses.iter().zip(verdict.targets);
            FocusTargetVector {
                name: case.name,
                nodes: nodes.collect(),
                presses: presses.map(|(&(hit, focused), target)| FocusTargetPress { hit, focused, target }).collect(),
            }
        })
        .collect()
}

pub(crate) fn focus_press_vectors() -> Vec<FocusPressVector> {
    focus_press_cases()
        .iter()
        .map(|case| FocusPressVector {
            name: case.name,
            slop: F(case.settings.touch_slop_dp),
            long_press_ms: case.settings.long_press_ms.0,
            samples: case
                .samples
                .iter()
                .zip(case.evaluate())
                .map(|((sample, outcome), (before, after))| FocusPressStep {
                    event: sample.event as u8,
                    id: sample.id,
                    pointer_type: sample.kind as u8,
                    button: sample.button,
                    x: F(sample.at[0]),
                    y: F(sample.at[1]),
                    timestamp_us: sample.timestamp.0,
                    outcome: outcome.bits(),
                    before,
                    after,
                })
                .collect(),
        })
        .collect()
}
