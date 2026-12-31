//! The `focusable` scene fact (`SceneFact::Focusable`) is `nativeview_engine::is_focusable_node` per
//! slot (the rule engine focus moves read too): a node stops being focusable when it is hidden by
//! a `display: none` ancestor, disabled through an ancestor, inside a closed overlay, inert under
//! the topmost modal, `visibility: hidden` (CSS-inherited, an explicit `visible` overrides it),
//! removed, or loses its focus affordance; hosts that own focus read only this fact. A frame that
//! commits nothing republishes the same answers.

use nativeview_abi::{
    EventSet, InteractionEvent, NV_FOCUSABLE_HOST_MARK, NV_FOCUSABLE_NONE, NV_FOCUSABLE_OWN_MARK, SceneFact,
    SceneFactShape,
};
use nativeview_engine::Viewport;
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{
    Accessibility, AriaRole, Display, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer, Responsive, Visibility, Visual,
};

fn focusable_fact(rt: &SurfaceRuntime) -> Vec<u8> {
    let guard = rt.acquire_scene().expect("acquire");
    let v = guard.view();
    // SAFETY: reader lock held; runtime guarantees `fact_count` entries.
    let table = unsafe { std::slice::from_raw_parts(v.facts, v.fact_count as usize) };
    let fact = SceneFact::Focusable;
    assert_eq!(fact.shape(), SceneFactShape::PerNode);
    let e = table[SceneFact::ALL.iter().position(|&f| f == fact).expect("registered")];
    assert_eq!((e.fact_id.0, e.stride, e.count), (fact.id(), 1, v.node_capacity));
    // SAFETY: reader lock held; runtime guarantees `count` bytes.
    unsafe { std::slice::from_raw_parts(e.data, e.count as usize) }.to_vec()
}

struct Harness {
    rt: SurfaceRuntime,
    store: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    buf: Vec<u8>,
}

impl Harness {
    fn submit(&mut self) {
        self.buf.clear();
        self.enc.encode(&self.store, &self.changes, &mut self.buf);
        self.rt.submit_nv02(&self.buf).expect("submit");
    }
}

#[test]
fn focusable_fact_follows_display_disabled_closed_overlays_and_removal() {
    let rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .build();
    let mut h = Harness { rt, store: NodeStore::new(), changes: ChangeSet::default(), enc: WireEncoder::default(), buf: Vec::new() };
    let [plain, button, hidden_box, hidden_btn, disabled_box, disabled_btn, overlay, overlay_btn, tab] = {
        let mut tx = h.store.tx();
        let ids: [NodeId; 9] = std::array::from_fn(|_| tx.create());
        let [plain, button, hidden_box, hidden_btn, disabled_box, disabled_btn, overlay, overlay_btn, tab] = ids;
        for id in ids {
            tx.edit::<Layout>(id).width(Length::points(20.0)).height(Length::points(20.0));
        }
        for btn in [button, hidden_btn, disabled_btn, overlay_btn] {
            tx.edit::<Interaction>(btn).focusable(true);
        }
        tx.edit::<Interaction>(tab).tab_index(Some(0));
        tx.edit::<Layout>(hidden_box).display(Display::None);
        tx.edit::<Interaction>(disabled_box).disabled(true);
        tx.edit::<Overlay>(overlay).layer(OverlayLayer::Popover).options(OverlayFlags::empty());
        tx.set_children(hidden_box, &[hidden_btn]);
        tx.set_children(disabled_box, &[disabled_btn]);
        tx.set_children(overlay, &[overlay_btn]);
        tx.set_children(NodeId::ROOT, &[plain, button, hidden_box, disabled_box, overlay, tab]);
        tx.commit_into(&mut h.changes);
        ids
    };
    h.submit();
    let f = focusable_fact(&h.rt);
    let at = |f: &[u8], id: NodeId| f[id.index()];
    assert_eq!((at(&f, button), at(&f, tab)), (1, 1), "focusable itself and a tab_index");
    assert_eq!(at(&f, plain), 0, "no focus affordance");
    assert_eq!(at(&f, hidden_btn), 0, "inside a display: none subtree");
    assert_eq!(at(&f, disabled_btn), 0, "inside a disabled subtree");
    assert_eq!(at(&f, overlay_btn), 0, "inside a closed overlay");
    assert_eq!(at(&f, NodeId::ROOT), 0);
    assert_eq!(f.iter().filter(|&&b| b != 0).count(), 2, "{f:?}");

    // Show, enable and open everything; drop the button's affordance; remove the tab stop.
    {
        let mut tx = h.store.tx();
        tx.edit::<Layout>(hidden_box).display(Display::Flex);
        tx.edit::<Interaction>(disabled_box).disabled(false);
        tx.edit::<Overlay>(overlay).options(OverlayFlags::OPEN);
        tx.edit::<Interaction>(button).focusable(false);
        tx.remove(tab);
        tx.commit_into(&mut h.changes);
    }
    h.submit();
    let f = focusable_fact(&h.rt);
    assert_eq!((at(&f, hidden_btn), at(&f, disabled_btn), at(&f, overlay_btn)), (1, 1, 1));
    assert_eq!((at(&f, button), at(&f, tab)), (0, 0), "lost affordance; removed slot");

    // The open overlay turns modal: everything outside it is inert, its own content is not.
    {
        let mut tx = h.store.tx();
        tx.edit::<Interaction>(button).focusable(true);
        tx.edit::<Overlay>(overlay).layer(OverlayLayer::Modal);
        tx.commit_into(&mut h.changes);
    }
    h.submit();
    let f = focusable_fact(&h.rt);
    assert_eq!((at(&f, button), at(&f, hidden_btn), at(&f, disabled_btn)), (0, 0, 0), "inert under the modal");
    assert_eq!(at(&f, overlay_btn), 1, "inside the topmost modal");
    // A frame that commits nothing keeps the answers.
    h.submit();
    assert_eq!(focusable_fact(&h.rt), f, "nothing changed");

    // Back to a popover; `visibility: hidden` hides a subtree, an explicit `visible` child shows.
    {
        let mut tx = h.store.tx();
        tx.edit::<Overlay>(overlay).layer(OverlayLayer::Popover);
        tx.edit::<Visual>(disabled_box).visibility(Visibility::Hidden);
        tx.edit::<Visual>(hidden_box).visibility(Visibility::Hidden);
        tx.edit::<Visual>(hidden_btn).visibility(Visibility::Visible);
        tx.edit::<Visual>(button).visibility(Visibility::Hidden);
        tx.commit_into(&mut h.changes);
    }
    h.submit();
    let f = focusable_fact(&h.rt);
    assert_eq!((at(&f, button), at(&f, disabled_btn)), (0, 0), "visibility: hidden, itself and inherited");
    assert_eq!((at(&f, hidden_btn), at(&f, overlay_btn)), (1, 1), "explicit visible under a hidden parent");

    // Incremental single-leaf, unrelated-table, and detach transitions match fresh derivation.
    {
        let mut tx = h.store.tx();
        tx.edit::<Visual>(button).opacity(0.4);
        tx.commit_into(&mut h.changes);
    }
    h.submit();
    assert_eq!(focusable_fact(&h.rt), f, "unrelated opacity edit keeps exact focusable fact");

    {
        let mut tx = h.store.tx();
        tx.detach::<Visual>(disabled_box);
        tx.detach::<Visual>(button);
        tx.detach::<Interaction>(overlay_btn);
        tx.commit_into(&mut h.changes);
    }
    h.submit();
    let f = focusable_fact(&h.rt);
    assert_eq!((at(&f, button), at(&f, disabled_btn), at(&f, overlay_btn)), (1, 1, 0), "detached visibility restores focusability; detached interaction drops it");
}

#[test]
fn a_style_that_says_how_focus_looks_leaves_no_room_for_the_mark_of_the_host() {
    let rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .build();
    let mut h = Harness { rt, store: NodeStore::new(), changes: ChangeSet::default(), enc: WireEncoder::default(), buf: Vec::new() };
    let cases = [
        (InteractionState::FOCUS, NV_FOCUSABLE_OWN_MARK),
        (InteractionState::FOCUS_VISIBLE, NV_FOCUSABLE_OWN_MARK),
        // Who has the focus has it within, too.
        (InteractionState::FOCUS_WITHIN, NV_FOCUSABLE_OWN_MARK),
        // Without the pointer on it, this one would show nothing at all.
        (InteractionState::FOCUS_VISIBLE.union(InteractionState::HOVER), NV_FOCUSABLE_HOST_MARK),
        (InteractionState::GROUP_FOCUS_VISIBLE, NV_FOCUSABLE_HOST_MARK),
        (InteractionState::HOVER, NV_FOCUSABLE_HOST_MARK),
    ];
    let mut tx = h.store.tx();
    let nodes = cases.map(|(state, _)| {
        let id = tx.create();
        // A width of zero counts: the style wants no ring here.
        let rule = StyleRule::new(RulePredicate::state(state), RowPatch::new().outline_width(0.0));
        tx.edit::<Responsive>(id).style_rules(Some(&StyleRules::new(vec![rule])));
        tx.edit::<Interaction>(id).focusable(true);
        id
    });
    let plain = tx.create();
    tx.edit::<Interaction>(plain).focusable(true);
    tx.set_children(NodeId::ROOT, &[&nodes[..], &[plain]].concat());
    tx.commit_into(&mut h.changes);
    h.submit();
    let f = focusable_fact(&h.rt);
    for ((state, expected), id) in cases.into_iter().zip(nodes) {
        assert_eq!(f[id.index()], expected, "{state:?}");
    }
    assert_eq!(f[plain.index()], NV_FOCUSABLE_HOST_MARK);

    // The rule goes, and a rule comes; what cannot have the focus has no mark at all.
    let mut tx = h.store.tx();
    tx.detach::<Responsive>(nodes[0]);
    let rule = StyleRule::new(RulePredicate::state(InteractionState::FOCUS), RowPatch::new().outline_width(2.0));
    tx.edit::<Responsive>(plain).style_rules(Some(&StyleRules::new(vec![rule])));
    tx.edit::<Interaction>(nodes[1]).disabled(true);
    tx.commit_into(&mut h.changes);
    h.submit();
    let f = focusable_fact(&h.rt);
    assert_eq!(f[nodes[0].index()], NV_FOCUSABLE_HOST_MARK);
    assert_eq!(f[plain.index()], NV_FOCUSABLE_OWN_MARK);
    assert_eq!(f[nodes[1].index()], NV_FOCUSABLE_NONE);
}

/// A rule that does not always hold, or that nobody sees, leaves people without a mark: the host keeps its own.
#[test]
fn a_rule_that_shows_nothing_at_times_does_not_replace_the_mark_of_the_host() {
    let rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .build();
    let mut h = Harness { rt, store: NodeStore::new(), changes: ChangeSet::default(), enc: WireEncoder::default(), buf: Vec::new() };
    let focus = || RulePredicate::state(InteractionState::FOCUS_VISIBLE);
    let ring = || RowPatch::new().outline_width(2.0);
    let on_wide_screens = RulePredicate { media: Some(MediaQuery::min_width(800)), ..focus() };
    let cases = [
        ("on wide screens", vec![StyleRule::new(on_wide_screens.clone(), ring())], NV_FOCUSABLE_HOST_MARK),
        ("on top of the others", vec![StyleRule::new(focus(), RowPatch::new().z_index(10))], NV_FOCUSABLE_HOST_MARK),
        ("on top, with a ring", vec![StyleRule::new(focus(), ring().z_index(10))], NV_FOCUSABLE_OWN_MARK),
        (
            "always, and more on wide screens",
            vec![StyleRule::new(on_wide_screens, ring()), StyleRule::new(focus(), ring())],
            NV_FOCUSABLE_OWN_MARK,
        ),
    ];
    let mut tx = h.store.tx();
    let nodes = cases.each_ref().map(|(_, rules, _)| {
        let id = tx.create();
        tx.edit::<Responsive>(id).style_rules(Some(&StyleRules::new(rules.clone())));
        tx.edit::<Interaction>(id).focusable(true);
        id
    });
    tx.set_children(NodeId::ROOT, &nodes);
    tx.commit_into(&mut h.changes);
    h.submit();
    let f = focusable_fact(&h.rt);
    for ((name, _, expected), id) in cases.iter().zip(nodes) {
        assert_eq!(f[id.index()], *expected, "{name}");
    }
}

/// A page or a strip of moving text wants to know of the focus in it. A browser never stops at an element for that.
#[test]
fn who_only_listens_for_the_focus_is_no_stop_for_it() {
    let rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .build();
    let mut h = Harness { rt, store: NodeStore::new(), changes: ChangeSet::default(), enc: WireEncoder::default(), buf: Vec::new() };
    let mut tx = h.store.tx();
    let [focus, blur, stop, by_code, button] = std::array::from_fn(|_| tx.create());
    for id in [focus, stop, by_code, button] {
        tx.edit::<Interaction>(id).listeners(EventSet::one(InteractionEvent::Focus));
    }
    tx.edit::<Interaction>(blur).listeners(EventSet::one(InteractionEvent::Blur));
    tx.edit::<Interaction>(stop).focusable(true);
    tx.edit::<Interaction>(by_code).tab_index(Some(-1));
    tx.edit::<Accessibility>(button).role(Some(AriaRole::Button));
    tx.set_children(NodeId::ROOT, &[focus, blur, stop, by_code, button]);
    tx.commit_into(&mut h.changes);
    h.submit();
    let f = focusable_fact(&h.rt);
    let [focus, blur, stop, by_code, button] = [focus, blur, stop, by_code, button].map(|id| f[id.index()]);
    assert_eq!((focus, blur), (NV_FOCUSABLE_NONE, NV_FOCUSABLE_NONE));
    assert_eq!((stop, by_code, button), (NV_FOCUSABLE_HOST_MARK, NV_FOCUSABLE_HOST_MARK, NV_FOCUSABLE_HOST_MARK));
}
