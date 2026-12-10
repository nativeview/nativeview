//! `register_motion_style_hook` apply/clear delivery of `MotionStyleSpec::animation`.
//!
//! Standalone test binary: the hook is a process-global `OnceLock`, so registering it inside the
//! shared `suite` binary would route every other test's style application through this recorder.

use std::sync::Mutex;

use nativeview_store::{ChangeSet, NodeId, NodeStore, Transaction};
use nativeview_style::{AnimationPreset, MotionStyleSpec, TypedStyle, register_motion_style_hook};
use nativeview_tables::tables::register_core_tables;

/// One hook call: `(node, "apply" | "clear", spec animation, previous spec animation)`.
type HookEntry = (
    NodeId,
    &'static str,
    Option<AnimationPreset>,
    Option<Option<AnimationPreset>>,
);

static HOOK_LOG: Mutex<Vec<HookEntry>> = Mutex::new(Vec::new());

fn record_apply(
    spec: &MotionStyleSpec,
    prev: Option<&MotionStyleSpec>,
    _tx: &mut Transaction<'_>,
    node: NodeId,
) {
    HOOK_LOG
        .lock()
        .expect("log")
        .push((node, "apply", spec.animation, prev.map(|p| p.animation)));
}

fn record_clear(spec: &MotionStyleSpec, _tx: &mut Transaction<'_>, node: NodeId) {
    HOOK_LOG
        .lock()
        .expect("log")
        .push((node, "clear", spec.animation, None));
}

#[test]
fn motion_hook_receives_animation_preset_on_apply_and_clear() {
    register_core_tables();
    register_motion_style_hook(record_apply, record_clear);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    let spin = TypedStyle::new().animate_spin();
    let none = TypedStyle::new().animate_none();
    {
        let mut tx = store.tx();
        spin.apply_to_tx_with_prev(None, &mut tx, node, None);
        none.apply_to_tx_with_prev(Some(&spin), &mut tx, node, None);
        none.clear_diff_from(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    }

    let log: Vec<_> = HOOK_LOG
        .lock()
        .expect("log")
        .iter()
        .filter(|(n, ..)| *n == node)
        .map(|&(_, kind, anim, prev)| (kind, anim, prev))
        .collect();
    assert_eq!(
        log,
        [
            ("apply", Some(AnimationPreset::Spin), None),
            (
                "apply",
                Some(AnimationPreset::None),
                Some(Some(AnimationPreset::Spin))
            ),
            ("clear", Some(AnimationPreset::None), None),
        ]
    );
}
