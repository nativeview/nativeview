//! Tab order reads the backend's style cascade: a control hidden only by an `@media` or
//! `@container` `display: none` rule is never a Tab stop.

use nativeview_abi::{InteractionEvent, NodeId, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_layout::{
    DynLayoutEngine, FocusMove, FocusTraverseFlags, TaffyStoreLayout,
};
use nativeview_store::{ChangeSet, Length, NodeStore, RowPatch};
use nativeview_tables::container::{ContainerQuery, ContainerRule, ContainerRules};
use nativeview_tables::media::{MediaQuery, ResponsiveRule};
use nativeview_tables::tables::{
    core_realization_order, register_core_tables, ContainerType, Display, FlexDirection,
    Interaction, Layout, Overflow, Overlay, OverlayFlags, OverlayLayer, Responsive,
    ResponsiveRules, Scroll, Visibility, Visual,
};

use crate::session::ShellSkiaBackend;

fn hide() -> RowPatch {
    let mut patch = RowPatch::new();
    patch.set(Layout::DISPLAY, Display::None);
    patch
}

fn new_backend() -> ShellSkiaBackend {
    let layout: DynLayoutEngine = Box::new(TaffyStoreLayout::new());
    let mut backend: ShellSkiaBackend = SkiaBackend::with_layout(layout);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        },
    );
    backend
}

fn collect_via_traverse(backend: &mut ShellSkiaBackend, store: &NodeStore) -> Vec<NodeId> {
    let mut order = Vec::new();
    let mut cur = None;
    for _ in 0..64 {
        let out = backend.traverse_focus(store, cur, FocusMove::Next, FocusTraverseFlags::NO_WRAP);
        let Some(next) = out.target else {
            break;
        };
        if order.contains(&next) {
            break;
        }
        order.push(next);
        cur = Some(next);
    }
    order
}

#[test]
fn tab_order_skips_controls_hidden_only_by_media_or_container_rules() {
    register_core_tables();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (media_hidden, container_hidden, visible) = {
        let mut tx = store.tx();
        let button = |tx: &mut nativeview_store::Transaction<'_>| {
            let id = tx.create();
            tx.edit::<Layout>(id)
                .width(Length::points(40.0))
                .height(Length::points(20.0));
            tx.edit::<Interaction>(id)
                .focusable(true)
                .listen(InteractionEvent::Press);
            id
        };
        let media_hidden = button(&mut tx);
        tx.edit::<Responsive>(media_hidden)
            .rules(Some(&ResponsiveRules::new(vec![ResponsiveRule {
                query: MediaQuery::min_width(500),
                patch: hide(),
            }])));
        let container = tx.create();
        tx.edit::<Layout>(container)
            .container_type(ContainerType::InlineSize)
            .width(Length::points(300.0));
        let container_hidden = button(&mut tx);
        tx.edit::<Responsive>(container_hidden)
            .container_rules(Some(&ContainerRules::new(vec![ContainerRule::new(
                ContainerQuery::max_width(479),
                hide(),
            )])));
        let visible = button(&mut tx);
        tx.set_children(container, &[container_hidden, visible]);
        tx.set_children(NodeId::ROOT, &[media_hidden, container]);
        tx.commit_into(&mut changes);
        (media_hidden, container_hidden, visible)
    };
    let mut backend = new_backend();
    backend.commit(&store, &changes).expect("commit");

    let order = collect_via_traverse(&mut backend, &store);
    assert!(!order.contains(&media_hidden), "@media-hidden control is a Tab stop: {order:?}");
    assert!(
        !order.contains(&container_hidden),
        "@container-hidden control is a Tab stop: {order:?}"
    );
    assert_eq!(order, vec![visible]);
}

#[test]
fn tab_order_respects_visibility_hidden_and_visible_descendant() {
    register_core_tables();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (first, hidden_btn, restored_btn, last) = {
        let mut tx = store.tx();
        let button = |tx: &mut nativeview_store::Transaction<'_>| {
            let id = tx.create();
            tx.edit::<Layout>(id)
                .width(Length::points(40.0))
                .height(Length::points(20.0));
            tx.edit::<Interaction>(id).focusable(true);
            id
        };
        let first = button(&mut tx);
        let hidden_box = tx.create();
        tx.edit::<Visual>(hidden_box).visibility(Visibility::Hidden);
        let hidden_btn = button(&mut tx);
        let restored_btn = button(&mut tx);
        tx.edit::<Visual>(restored_btn).visibility(Visibility::Visible);
        let last = button(&mut tx);
        tx.set_children(hidden_box, &[hidden_btn, restored_btn]);
        tx.set_children(NodeId::ROOT, &[first, hidden_box, last]);
        tx.commit_into(&mut changes);
        (first, hidden_btn, restored_btn, last)
    };
    let mut backend = new_backend();
    backend.commit(&store, &changes).expect("commit");

    let order = collect_via_traverse(&mut backend, &store);
    assert!(!order.contains(&hidden_btn));
    assert_eq!(order, vec![first, restored_btn, last]);
}

#[test]
fn tab_order_sorts_positive_tab_index_globally_across_modal_and_popover_and_traps() {
    register_core_tables();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (bg_btn, modal_ti2, modal_nat, pop_ti1) = {
        let mut tx = store.tx();
        let button = |tx: &mut nativeview_store::Transaction<'_>, ti: Option<i16>| {
            let id = tx.create();
            tx.edit::<Layout>(id)
                .width(Length::points(40.0))
                .height(Length::points(20.0));
            tx.edit::<Interaction>(id).focusable(true).tab_index(ti);
            id
        };
        let bg_btn = button(&mut tx, Some(1));
        let modal = tx.create();
        tx.edit::<Layout>(modal)
            .width(Length::points(200.0))
            .height(Length::points(200.0));
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);
        let modal_ti2 = button(&mut tx, Some(2));
        let modal_nat = button(&mut tx, None);

        let popover = tx.create();
        tx.edit::<Layout>(popover)
            .width(Length::points(120.0))
            .height(Length::points(80.0));
        tx.edit::<Overlay>(popover)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN);
        let pop_ti1 = button(&mut tx, Some(1));

        tx.set_children(popover, &[pop_ti1]);
        tx.set_children(modal, &[modal_ti2, modal_nat, popover]);
        tx.set_children(NodeId::ROOT, &[bg_btn, modal]);
        tx.commit_into(&mut changes);
        (bg_btn, modal_ti2, modal_nat, pop_ti1)
    };
    let mut backend = new_backend();
    backend.commit(&store, &changes).expect("commit");

    // Global sort across modal + popover: pop_ti1 (1) -> modal_ti2 (2) -> modal_nat (0); bg_btn is inert.
    let o1 = backend.traverse_focus(&store, None, FocusMove::Next, FocusTraverseFlags::NO_WRAP);
    assert_eq!(o1.target, Some(pop_ti1));
    assert!(o1.trapped);
    assert!(!o1.wrapped);

    let o2 = backend.traverse_focus(
        &store,
        Some(pop_ti1),
        FocusMove::Next,
        FocusTraverseFlags::NO_WRAP,
    );
    assert_eq!(o2.target, Some(modal_ti2));
    assert!(o2.trapped);

    let o3 = backend.traverse_focus(
        &store,
        Some(modal_ti2),
        FocusMove::Next,
        FocusTraverseFlags::NO_WRAP,
    );
    assert_eq!(o3.target, Some(modal_nat));
    assert!(o3.trapped);

    // NO_WRAP is ignored inside an active modal: wraps back to pop_ti1, never escaping to bg_btn.
    let o4 = backend.traverse_focus(
        &store,
        Some(modal_nat),
        FocusMove::Next,
        FocusTraverseFlags::NO_WRAP,
    );
    assert_eq!(o4.target, Some(pop_ti1));
    assert!(o4.trapped);
    assert!(o4.wrapped);
    assert_ne!(o4.target, Some(bg_btn));
}

#[test]
fn tab_order_scroll_into_view_scrolls_offscreen_target() {
    register_core_tables();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (scroller, top_btn, bottom_btn) = {
        let mut tx = store.tx();
        let scroller = tx.create();
        tx.edit::<Layout>(scroller)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(scroller).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(scroller);

        let top_btn = tx.create();
        tx.edit::<Layout>(top_btn)
            .width(Length::points(180.0))
            .height(Length::points(40.0))
            .flex_shrink(0.0);
        tx.edit::<Interaction>(top_btn).focusable(true);

        let spacer = tx.create();
        tx.edit::<Layout>(spacer)
            .width(Length::points(180.0))
            .height(Length::points(300.0))
            .flex_shrink(0.0);

        let bottom_btn = tx.create();
        tx.edit::<Layout>(bottom_btn)
            .width(Length::points(180.0))
            .height(Length::points(40.0))
            .flex_shrink(0.0);
        tx.edit::<Interaction>(bottom_btn).focusable(true);

        tx.set_children(scroller, &[top_btn, spacer, bottom_btn]);
        tx.set_children(NodeId::ROOT, &[scroller]);
        tx.commit_into(&mut changes);
        (scroller, top_btn, bottom_btn)
    };
    let mut backend = new_backend();
    backend.commit(&store, &changes).expect("commit");
    assert_eq!(backend.layout_tree().scene().scroll_offset(scroller).1, 0.0);

    let out = backend.traverse_focus(
        &store,
        Some(top_btn),
        FocusMove::Next,
        FocusTraverseFlags::SCROLL_INTO_VIEW,
    );
    assert_eq!(out.target, Some(bottom_btn));
    assert!(out.scrolled);
    assert!(
        backend.layout_tree().scene().scroll_offset(scroller).1 >= 279.0,
        "expected scroller to advance to reveal bottom_btn, got {}",
        backend.layout_tree().scene().scroll_offset(scroller).1
    );
}
