//! Tab order reads the backend's style cascade: a control hidden only by an `@media` or
//! `@container` `display: none` rule is never a Tab stop.

use nativeview_abi::{InteractionEvent, NodeId, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_layout::{DynLayoutEngine, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeStore, RowPatch};
use nativeview_tables::container::{ContainerQuery, ContainerRule, ContainerRules};
use nativeview_tables::media::{MediaQuery, ResponsiveRule};
use nativeview_tables::tables::{
    core_realization_order, register_core_tables, ContainerType, Display, Interaction, Layout,
    Responsive, ResponsiveRules,
};

use crate::key_code::collect_tab_order;
use crate::session::ShellSkiaBackend;

fn hide() -> RowPatch {
    let mut patch = RowPatch::new();
    patch.set(Layout::DISPLAY, Display::None);
    patch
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
    backend.commit(&store, &changes).expect("commit");

    let order = collect_tab_order(&backend, &store, NodeId::ROOT);
    assert!(!order.contains(&media_hidden), "@media-hidden control is a Tab stop: {order:?}");
    assert!(
        !order.contains(&container_hidden),
        "@container-hidden control is a Tab stop: {order:?}"
    );
    assert_eq!(order, vec![visible]);
}
