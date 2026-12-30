//! Edge-case tests for `VisuallyHidden`, author-settable `inert`/`aria-keyshortcuts`/`until-found`,
//! native computed accessible names (`compute_accessible_name_into`), and live `NodeStore` `FocusTrap`.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_engine::semantics::{
    compute_accessible_name_into, SemanticScratch, StaticSemanticOracle,
};
use nativeview_engine::{is_a11y_target_reachable, is_focusable_node, is_subtree_inert};
use nativeview_primitives::{FocusTrap, FocusTrapAction, VisuallyHidden, live_region};
use nativeview_reactive::Signal;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    Accessibility, AriaLive, AriaRole, DebugId, Interaction, Layout, Overflow, PointerEvents, Position,
    TextContent, Visual,
};
use nativeview_view::{AriaProps, IntoAnyView, Node, ReactiveSurface, Show, Text};

fn find_by_id(store: &NodeStore, id_str: &str) -> NodeId {
    let mut stack = vec![NodeId::ROOT];
    let found = std::iter::from_fn(|| {
        let id = stack.pop()?;
        stack.extend_from_slice(store.children(id));
        Some(id)
    })
    .find(|&id| {
        store
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.id() == id_str || d.test_id() == id_str)
    });
    assert!(found.is_some(), "missing node `{id_str}`");
    found.expect("checked above")
}

#[test]
fn visually_hidden_is_clipped_zero_footprint_and_exposed_to_accname() {
    nativeview_tables::tables::register_core_tables();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        Node::new()
            .debug_id("icon-btn")
            .aria(AriaProps::new().role(AriaRole::Button))
            .child(
                VisuallyHidden::builder()
                    .test_id("sr-label")
                    .children(Text("Close dialog").into_any_view())
                    .build(),
            )
    });
    let _ = surface.reconcile(FrameId(1));
    let store = surface.store();
    let sr = find_by_id(store, "sr-label");
    let btn = find_by_id(store, "icon-btn");

    let lay = store.row::<Layout>(sr);
    assert_eq!(lay.position(), Position::Absolute);
    let vis = store.row::<Visual>(sr);
    assert_eq!(vis.overflow_x(), Overflow::Hidden);
    assert_eq!(vis.overflow_y(), Overflow::Hidden);
    assert!(!vis.clip_path().is_none(), "VisuallyHidden must apply clip-path inset(50%)");
    assert_eq!(vis.opacity(), 1.0, "opacity must stay 1.0 so native a11y trees retain the node");
    assert_eq!(
        store.row::<Interaction>(sr).pointer_events(),
        Some(PointerEvents::None)
    );
    assert!(!store.try_row::<Accessibility>(sr).is_some_and(|a| a.hidden()));
    assert!(is_a11y_target_reachable(store, &StaticSemanticOracle, sr));

    // Computed accessible name of the enclosing button reads the VisuallyHidden child text!
    let mut scratch = SemanticScratch::new();
    let mut name = String::new();
    compute_accessible_name_into(store, &StaticSemanticOracle, btn, &mut scratch, &mut name);
    assert_eq!(name, "Close dialog");
}

#[test]
fn live_region_speaks_and_takes_no_place_on_the_page() {
    nativeview_tables::tables::register_core_tables();
    let held = Rc::<Cell<Option<Signal<String>>>>::default();
    let holder = Rc::clone(&held);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let says = Signal::new(String::new());
        holder.set(Some(says));
        Node::new().child(live_region(AriaLive::Assertive, move || says.get()).test_id("live"))
    });
    let _ = surface.reconcile(FrameId(1));
    let at = find_by_id(surface.store(), "live");
    let layout = surface.store().row::<Layout>(at);
    assert_eq!(layout.position(), Position::Absolute);
    // Without these it stands where it is in the tree, and below the end of a window the page can be scrolled to it.
    assert_eq!((layout.inset_top(), layout.inset_left()), (Length::points(0.0), Length::points(0.0)));
    assert_eq!(surface.store().row::<Visual>(at).opacity(), 1.0, "what is transparent is not read by every system");
    let semantics = surface.store().row::<Accessibility>(at);
    assert_eq!((semantics.role(), semantics.live()), (Some(AriaRole::Alert), Some(AriaLive::Assertive)));
    assert!(is_a11y_target_reachable(surface.store(), &StaticSemanticOracle, at));

    {
        let _enter = surface.runtime().enter();
        held.get().expect("a text to say").set("Moved to Won".to_owned());
    }
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(surface.store().row::<TextContent>(at).text(), "Moved to Won");
}

#[test]
fn inert_until_found_and_aria_keyshortcuts_round_trip_and_prune_focus_and_a11y() {
    nativeview_tables::tables::register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (inert_wrap, inert_btn, uf_btn, ks_btn) = {
        let mut tx = store.tx();
        let inert_wrap = tx.create();
        tx.edit::<Interaction>(inert_wrap).inert(true);
        let inert_btn = tx.create();
        tx.edit::<Accessibility>(inert_btn).role(Some(AriaRole::Button));
        tx.edit::<Interaction>(inert_btn).focusable(true);
        tx.set_children(inert_wrap, &[inert_btn]);

        let uf_wrap = tx.create();
        tx.edit::<Accessibility>(uf_wrap).until_found(true);
        let uf_btn = tx.create();
        tx.edit::<Accessibility>(uf_btn).role(Some(AriaRole::Button));
        tx.edit::<Interaction>(uf_btn).focusable(true);
        tx.set_children(uf_wrap, &[uf_btn]);

        let ks_btn = tx.create();
        tx.edit::<Accessibility>(ks_btn)
            .role(Some(AriaRole::Button))
            .key_shortcuts("Control+Shift+P");
        tx.edit::<Interaction>(ks_btn).focusable(true);
        let ks_txt = tx.create();
        tx.edit::<TextContent>(ks_txt).text("Command Palette");
        tx.set_children(ks_btn, &[ks_txt]);

        tx.set_children(NodeId::ROOT, &[inert_wrap, uf_wrap, ks_btn]);
        tx.commit_into(&mut changes);
        (inert_wrap, inert_btn, uf_btn, ks_btn)
    };

    assert!(is_subtree_inert(&store, inert_wrap));
    assert!(is_subtree_inert(&store, inert_btn));
    assert!(!is_focusable_node(&store, &StaticSemanticOracle, inert_btn));
    assert!(!is_a11y_target_reachable(&store, &StaticSemanticOracle, inert_btn));

    assert!(!is_focusable_node(&store, &StaticSemanticOracle, uf_btn));
    assert!(!is_a11y_target_reachable(&store, &StaticSemanticOracle, uf_btn));

    assert!(is_focusable_node(&store, &StaticSemanticOracle, ks_btn));
    assert_eq!(
        store.row::<Accessibility>(ks_btn).key_shortcuts(),
        "Control+Shift+P"
    );
    let mut scratch = SemanticScratch::new();
    let mut name = String::new();
    compute_accessible_name_into(&store, &StaticSemanticOracle, ks_btn, &mut scratch, &mut name);
    assert_eq!(name, "Command Palette");
}

#[test]
fn live_nodestore_focus_trap_dynamically_tracks_mount_unmount_disabled_and_inert() {
    nativeview_tables::tables::register_core_tables();
    let sigs_slot: Rc<Cell<Option<[Signal<bool>; 3]>>> = Rc::default();
    let sigs_holder = Rc::clone(&sigs_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show_extra = Signal::new(false);
        let disable_second = Signal::new(false);
        let inert_third = Signal::new(false);
        sigs_holder.set(Some([show_extra, disable_second, inert_third]));

        Node::new()
            .debug_id("modal-root")
            .child(
                Node::new()
                    .debug_id("btn-1")
                    .aria(AriaProps::new().role(AriaRole::Button)),
            )
            .child(
                Node::new()
                    .debug_id("btn-2")
                    .aria(AriaProps::new().role(AriaRole::Button))
                    .with(nativeview_view::table_effect(disable_second, |tx, n, &dis| {
                        tx.edit::<Interaction>(n).disabled(dis);
                    })),
            )
            .child(
                Node::new()
                    .debug_id("btn-3-wrap")
                    .inert(inert_third)
                    .child(
                        Node::new()
                            .debug_id("btn-3")
                            .aria(AriaProps::new().role(AriaRole::Button)),
                    ),
            )
            .child(Show::new(show_extra, || {
                Node::new()
                    .debug_id("btn-4")
                    .aria(AriaProps::new().role(AriaRole::Button))
            }))
    });
    let _ = surface.reconcile(FrameId(1));
    let root = find_by_id(surface.store(), "modal-root");
    let [show_extra, disable_second, inert_third] = sigs_slot.get().expect("signals initialized");

    let mut trap = FocusTrap::default();
    assert_eq!(
        trap.activate_in_store(surface.store(), root, Some("opener".into())),
        Some("btn-1".into())
    );
    assert_eq!(trap.active_dom_id(), Some("btn-1"));
    assert_eq!(
        trap.handle_key_in_store(surface.store(), root, trap.active_node(), "Tab", false),
        FocusTrapAction::FocusChanged("btn-2".into())
    );
    assert_eq!(
        trap.handle_key_in_store(surface.store(), root, trap.active_node(), "Tab", false),
        FocusTrapAction::FocusChanged("btn-3".into())
    );

    // Dynamically disable btn-2, mark btn-3's wrapper inert, and mount btn-4!
    {
        let _enter = surface.runtime().enter();
        disable_second.set(true);
        inert_third.set(true);
        show_extra.set(true);
    }
    let _ = surface.reconcile(FrameId(2));

    // Live traversal immediately skips disabled btn-2 and inert btn-3, landing on newly mounted btn-4!
    assert_eq!(
        trap.handle_key_in_store(surface.store(), root, trap.active_node(), "Tab", false),
        FocusTrapAction::FocusChanged("btn-1".into())
    );
    assert_eq!(
        trap.handle_key_in_store(surface.store(), root, trap.active_node(), "Tab", false),
        FocusTrapAction::FocusChanged("btn-4".into())
    );
    assert_eq!(
        trap.handle_key_in_store(surface.store(), root, trap.active_node(), "Tab", true),
        FocusTrapAction::FocusChanged("btn-1".into())
    );

    // Unmount btn-4 -> only btn-1 remains; Tab wraps cleanly back to btn-1.
    {
        let _enter = surface.runtime().enter();
        show_extra.set(false);
    }
    let _ = surface.reconcile(FrameId(3));
    assert_eq!(
        trap.handle_key_in_store(surface.store(), root, trap.active_node(), "Tab", false),
        FocusTrapAction::FocusChanged("btn-1".into())
    );

    assert_eq!(trap.deactivate_in_store(surface.store()), Some("opener".into()));
}

#[test]
fn focus_trap_prefers_lowest_positive_tabindex_validates_return_focus_and_omits_non_dom_controls_id() {
    nativeview_tables::tables::register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (opener, modal, btn_a, btn_b, btn_c) = {
        let mut tx = store.tx();
        let opener = tx.create();
        tx.edit::<DebugId>(opener).id("opener-btn");
        tx.edit::<Accessibility>(opener).role(Some(AriaRole::Button));
        tx.edit::<Interaction>(opener).focusable(true);

        let modal = tx.create();
        let btn_a = tx.create();
        tx.edit::<DebugId>(btn_a).test_id("a-only-testid");
        tx.edit::<Accessibility>(btn_a).role(Some(AriaRole::Button));
        tx.edit::<Interaction>(btn_a).tab_index(Some(0));

        let btn_b = tx.create();
        tx.edit::<DebugId>(btn_b).id("btn-b");
        tx.edit::<Accessibility>(btn_b).role(Some(AriaRole::Button));
        tx.edit::<Interaction>(btn_b).tab_index(Some(2));

        let btn_c = tx.create();
        tx.edit::<DebugId>(btn_c).id("btn-c");
        tx.edit::<Accessibility>(btn_c).role(Some(AriaRole::Button));
        tx.edit::<Interaction>(btn_c).tab_index(Some(1));

        tx.set_children(modal, &[btn_a, btn_b, btn_c]);
        tx.set_children(NodeId::ROOT, &[opener, modal]);
        tx.commit_into(&mut changes);
        (opener, modal, btn_a, btn_b, btn_c)
    };

    // 1. Positive tabindex `C:1` wins over `B:2` and natural `A:0` on initial activation.
    let mut trap = FocusTrap::default();
    assert_eq!(
        trap.activate_in_store(&store, modal, Some("opener-btn".into())),
        Some("btn-c".into())
    );
    assert_eq!(trap.active_node(), Some(btn_c));
    assert_eq!(trap.active_dom_id(), Some("btn-c"));

    // 2. Tab order follows C:1 -> B:2 -> A:0, and `test_id`-only `btn_a` does NOT publish `aria-controls` DOM ID!
    assert_eq!(
        trap.handle_key_in_store(&store, modal, Some(btn_c), "Tab", false),
        FocusTrapAction::FocusChanged("btn-b".into())
    );
    assert_eq!(
        trap.handle_key_in_store(&store, modal, Some(btn_b), "Tab", false),
        FocusTrapAction::FocusChanged("a-only-testid".into())
    );
    assert_eq!(trap.active_node(), Some(btn_a));
    assert_eq!(trap.active_dom_id(), None, "test_id-only node must never publish dangling aria-controls IDREF");

    // 3. Disabling the opener before closing must NOT resurrect disabled opener focus!
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(opener).disabled(true);
        tx.commit_into(&mut changes);
    }
    assert_eq!(
        trap.deactivate_in_store(&store),
        None,
        "disabled opener must not be resurrected as return-focus target"
    );
}
