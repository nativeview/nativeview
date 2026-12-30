//! Mounted controls follow presentation changes after the first frame: a host environment that
//! arrives late, a reactive `PresentationPolicyProvider` policy, a reactive `presentation` prop.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId, NV_HOST_TOOLKIT_APPKIT, NV_HOST_TOOLKIT_SKIA};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{
    resolve_focus_recovery, snapshot_focus_anchor, FocusAnchor, FocusRecoveryResult,
};
use nativeview_reactive::LocalSignal;
use nativeview_store::{NodeId, NvTable, TableValue};
use nativeview_tables::interaction::FocusModality;
use nativeview_engine::semantics::StaticSemanticOracle;
use nativeview_tables::TestIdExt;
use nativeview_test_support::count_allocs;
use nativeview_ui::prelude::*;
use nativeview_ui::{ButtonValue, ListOption, SelectValue};
use nativeview_view::{Node, Prop};

use super::{all_leaf_keys, controls_view, deliver_host_environment, has_leaf, leaf_states};

/// The controls under a [`PresentationPolicyProvider`] whose policy is a signal the test flips,
/// with the environment not yet reported (a host that connects after the first frame).
fn mount_with_reactive_policy(
    initial: PresentationPolicy,
) -> (ReactiveRuntimeApp, HeadlessBackend, LocalSignal<PresentationPolicy>) {
    let slot: Rc<Cell<Option<LocalSignal<PresentationPolicy>>>> = Rc::default();
    let out = Rc::clone(&slot);
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let policy = LocalSignal::new(initial);
        out.set(Some(policy));
        controls_view(Some(Prop::Derived(Box::new(move || policy.get()))))
    });
    let mut headless = HeadlessBackend::new();
    app.commit_to(FrameId(1), &mut headless).expect("first frame");
    let policy = slot.get().expect("the view ran");
    (app, headless, policy)
}

fn assert_all(app: &ReactiveRuntimeApp, native: bool, why: &str) {
    for (id, is_native) in leaf_states(app) {
        assert_eq!(is_native, native, "{why}: {id}");
    }
}

#[test]
fn host_environment_after_the_first_frame_switches_mounted_controls() {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || controls_view(None));
    let mut headless = HeadlessBackend::new();
    app.commit_to(FrameId(1), &mut headless).unwrap();
    assert_all(&app, false, "first frame before the host reported");

    // The host reports a native toolkit that realizes every leaf: every control switches.
    deliver_host_environment(&mut app, NV_HOST_TOOLKIT_APPKIT, &all_leaf_keys());
    app.commit_to(FrameId(2), &mut headless).unwrap();
    assert_all(&app, true, "AppKit reported after the first frame");

    // The rich Button has no native counterpart and keeps its children through the switch.
    let store = app.surface().store();
    let rich = store.find_by_test_id("ctrl-button-rich").unwrap();
    assert!(!has_leaf::<ButtonValue>(store, rich));
    assert!(!store.children(rich).is_empty());

    // A host that stops realizing one leaf switches only that control back.
    let select = <<SelectValue as TableValue>::Table as NvTable>::DESC.key.0;
    let keys: Vec<u64> = all_leaf_keys().into_iter().filter(|k| *k != select).collect();
    deliver_host_environment(&mut app, NV_HOST_TOOLKIT_APPKIT, &keys);
    app.commit_to(FrameId(3), &mut headless).unwrap();
    for (id, native) in leaf_states(&app) {
        assert_eq!(native, id != "ctrl-select", "AppKit without nv.select: {id}");
    }

    // A drawn renderer (Skia) takes every control back to its own drawing.
    deliver_host_environment(&mut app, NV_HOST_TOOLKIT_SKIA, &all_leaf_keys());
    app.commit_to(FrameId(4), &mut headless).unwrap();
    assert_all(&app, false, "Skia");
}

#[test]
fn reactive_policy_provider_switches_mounted_controls_both_ways() {
    let (mut app, mut headless, policy) = mount_with_reactive_policy(PresentationPolicy::ADAPTIVE);
    deliver_host_environment(&mut app, NV_HOST_TOOLKIT_APPKIT, &all_leaf_keys());
    app.commit_to(FrameId(2), &mut headless).unwrap();
    assert_all(&app, true, "ADAPTIVE on AppKit");

    app.in_root_scope(|| policy.set(PresentationPolicy::CUSTOM));
    app.commit_to(FrameId(3), &mut headless).unwrap();
    assert_all(&app, false, "policy switched to CUSTOM");

    app.in_root_scope(|| policy.set(PresentationPolicy::ADAPTIVE));
    app.commit_to(FrameId(4), &mut headless).unwrap();
    assert_all(&app, true, "policy switched back to ADAPTIVE");
}

#[test]
fn reevaluating_an_unchanged_mode_keeps_nodes_and_allocates_nothing() {
    let (mut app, mut headless, policy) = mount_with_reactive_policy(PresentationPolicy::ADAPTIVE);
    deliver_host_environment(&mut app, NV_HOST_TOOLKIT_APPKIT, &all_leaf_keys());
    app.commit_to(FrameId(2), &mut headless).unwrap();
    let before: Vec<NodeId> = {
        let store = app.surface().store();
        leaf_states(&app)
            .into_iter()
            .map(|(id, _)| store.find_by_test_id(id).unwrap())
            .collect()
    };

    // NATIVE resolves to the same mode as ADAPTIVE on AppKit: every control re-evaluates its mode
    // (in the frame's reconcile) and keeps its mounted leaf, allocation-free. One warm-up round
    // sizes the runtime's reusable buffers.
    fn reevaluate(
        app: &mut ReactiveRuntimeApp,
        policy: LocalSignal<PresentationPolicy>,
        frame: u64,
        next: PresentationPolicy,
    ) -> usize {
        count_allocs(|| {
            app.in_root_scope(|| policy.set(next));
            let _ = app.surface_mut().reconcile(FrameId(frame));
        })
        .1
    }
    reevaluate(&mut app, policy, 3, PresentationPolicy::NATIVE);
    reevaluate(&mut app, policy, 4, PresentationPolicy::ADAPTIVE);
    let allocs = reevaluate(&mut app, policy, 5, PresentationPolicy::NATIVE);
    assert_eq!(allocs, 0, "an unchanged mode must not allocate");
    let store = app.surface().store();
    for ((id, native), node) in leaf_states(&app).into_iter().zip(before) {
        assert!(native, "{id} stays native");
        assert_eq!(store.find_by_test_id(id), Some(node), "{id} keeps its node");
    }
    // The measurement covers the re-evaluation: a flip that remounts does allocate.
    assert!(reevaluate(&mut app, policy, 6, PresentationPolicy::CUSTOM) > 0, "a flip remounts");
    app.commit_to(FrameId(7), &mut headless).unwrap();
    assert_all(&app, false, "CUSTOM");
}

#[test]
fn reactive_presentation_prop_switches_one_control_and_keeps_its_value() {
    type PolicyAndValue = (LocalSignal<PresentationPolicy>, LocalSignal<Option<String>>);
    let slot: Rc<Cell<Option<PolicyAndValue>>> = Rc::default();
    let out = Rc::clone(&slot);
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let policy = LocalSignal::new(PresentationPolicy::CUSTOM);
        let value = LocalSignal::new(Some("b".to_owned()));
        out.set(Some((policy, value)));
        Node::new()
            .child(
                Select::builder()
                    .test_id("sel")
                    .options(vec![ListOption::new("a", "Alpha"), ListOption::new("b", "Beta")])
                    .value(move || value.get().map(std::borrow::Cow::Owned))
                    .on_change(move |v: String| value.set(Some(v)))
                    .presentation(move || Some(policy.get()))
                    .build(),
            )
            .child(Switch::builder().test_id("sw").checked(true).build())
    });
    let mut headless = HeadlessBackend::new();
    app.commit_to(FrameId(1), &mut headless).unwrap();
    deliver_host_environment(&mut app, NV_HOST_TOOLKIT_APPKIT, &all_leaf_keys());
    app.commit_to(FrameId(2), &mut headless).unwrap();
    let (policy, value) = slot.take().unwrap();

    let select_row = |app: &ReactiveRuntimeApp| {
        let store = app.surface().store();
        let node = store.find_by_test_id("sel").unwrap();
        store
            .try_row::<<SelectValue as TableValue>::Table>(node)
            .map(|row| row.selected_index())
    };
    let switch_native = |app: &ReactiveRuntimeApp| {
        let store = app.surface().store();
        store.children(store.find_by_test_id("sw").unwrap()).is_empty()
    };

    // The per-control CUSTOM override draws the Select; the ambient ADAPTIVE Switch is native.
    assert_eq!(select_row(&app), None);
    assert!(switch_native(&app));

    // Lifting the override switches only the Select, which shows the value it already had.
    app.in_root_scope(|| policy.set(PresentationPolicy::NATIVE));
    app.commit_to(FrameId(3), &mut headless).unwrap();
    assert_eq!(
        select_row(&app),
        Some(nativeview_select::SelectIndex(1)),
        "the native leaf selects Beta"
    );
    assert!(switch_native(&app));

    // A value chosen while native survives the switch back to the drawn Select.
    app.in_root_scope(|| value.set(Some("a".to_owned())));
    app.commit_to(FrameId(4), &mut headless).unwrap();
    assert_eq!(select_row(&app), Some(nativeview_select::SelectIndex(0)));
    app.in_root_scope(|| policy.set(PresentationPolicy::CUSTOM));
    app.commit_to(FrameId(5), &mut headless).unwrap();
    assert_eq!(select_row(&app), None);
    let store = app.surface().store();
    let shown = store.find_by_test_id("sel-value").expect("drawn value text");
    assert_eq!(
        store.try_row::<nativeview_tables::tables::TextContent>(shown).map(|t| t.text().to_owned()),
        Some("Alpha".to_owned())
    );
}

#[test]
fn focus_follows_a_control_across_the_switch() {
    let (mut app, mut headless, policy) = mount_with_reactive_policy(PresentationPolicy::ADAPTIVE);
    let mut anchor = FocusAnchor::default();
    let mut scratch = Vec::new();

    // Focus the drawn Select's trigger, then let the host report: focus recovery lands on the
    // native leaf that replaced it.
    let trigger = app.surface().store().find_by_test_id("ctrl-select-trigger").unwrap();
    snapshot_focus_anchor(
        app.surface().store(),
        &StaticSemanticOracle,
        &mut anchor,
        Some(trigger),
        FocusModality::Keyboard,
        &mut scratch,
    );
    deliver_host_environment(&mut app, NV_HOST_TOOLKIT_APPKIT, &all_leaf_keys());
    app.commit_to(FrameId(2), &mut headless).unwrap();
    let store = app.surface().store();
    let native = store.find_by_test_id("ctrl-select").unwrap();
    assert!(!store.is_live(trigger), "the drawn trigger is gone");
    let FocusRecoveryResult::Moved { next, .. } = resolve_focus_recovery(
        store,
        &StaticSemanticOracle,
        &mut anchor,
        FocusModality::Keyboard,
        Some(trigger),
        None,
        &mut scratch,
    ) else {
        panic!("focus must move off the unmounted trigger");
    };
    assert_eq!(next, native, "focus moves to the native Select");

    // And back: the drawn Select's trigger takes focus from the unmounted native leaf.
    app.in_root_scope(|| policy.set(PresentationPolicy::CUSTOM));
    app.commit_to(FrameId(3), &mut headless).unwrap();
    let store = app.surface().store();
    let trigger = store.find_by_test_id("ctrl-select-trigger").unwrap();
    let FocusRecoveryResult::Moved { next, .. } = resolve_focus_recovery(
        store,
        &StaticSemanticOracle,
        &mut anchor,
        FocusModality::Keyboard,
        Some(native),
        None,
        &mut scratch,
    ) else {
        panic!("focus must move off the unmounted native leaf");
    };
    assert_eq!(next, trigger, "focus moves to the drawn Select's trigger");
}
