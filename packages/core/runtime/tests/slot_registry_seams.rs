//! Tests for Slice P6a `SlotRegistry` seams wired through `RuntimeBuilder` & `SurfaceRuntime`:
//! `LeafMeasureHook`, `DragPayloadContributor`, and `LeafHitTestHook`.

use std::sync::Arc;

use nativeview_abi::{EventSet, InteractionEvent, NodeId, SurfaceId};
use nativeview_engine::Viewport;
use nativeview_layout::{
    ForegroundLeafHitHook, LeafMeasureContext, LeafMeasureHook, Size, TextDragContributor,
    replaced_intrinsic_size,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, NvTable};
use nativeview_tables::tables::{
    AlignItems, Interaction, Layout, Position, TextContent, Visual, register_core_tables,
};
use nv_runtime::RuntimeBuilder;

#[derive(NvTable)]
#[nv_table(name = "test.runtime.p6a.leaf", storage = "sparse")]
struct RuntimeLeaf {
    #[effect(measure)]
    pub w: f32,
    #[effect(measure)]
    pub h: f32,
}

struct RuntimeLeafMeasure;

impl LeafMeasureHook for RuntimeLeafMeasure {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let row = ctx.store.try_row::<RuntimeLeaf>(ctx.node)?;
        replaced_intrinsic_size(row.w(), row.h(), ctx.known_dimensions, ctx.aspect_ratio)
    }
}

#[test]
fn runtime_builder_and_surface_wire_all_slot_registry_seams() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (measured, drag_node, host, neg) = {
        let mut tx = store.tx();
        let measured = tx.create();
        let drag_node = tx.create();
        let host = tx.create();
        let neg = tx.create();
        tx.set_children(NodeId::ROOT, &[measured, drag_node, host]);
        tx.set_children(host, &[neg]);
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .align_items(AlignItems::FlexStart);
        // Auto-sized replaced leaf measured strictly via `LeafMeasureHook`.
        tx.edit::<RuntimeLeaf>(measured).w(120.0).h(60.0);

        // Text node exercising `DragPayloadContributor`.
        tx.edit::<TextContent>(drag_node).text("runtime-drag-text");

        // Stacking-context host with negative-z child exercising `LeafHitTestHook` Step 7 fg.
        tx.edit::<Layout>(host)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(100.0))
            .width(Length::points(120.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(host).opacity(1.0).z_index(Some(1));
        tx.edit::<Interaction>(host).listeners(EventSet::one(InteractionEvent::Press));
        tx.edit::<RuntimeLeaf>(host).w(120.0).h(60.0);

        tx.edit::<Layout>(neg)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(120.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(neg).z_index(Some(-1));
        tx.edit::<Interaction>(neg).listeners(EventSet::one(InteractionEvent::Press));
        tx.commit_into(&mut changes);
        (measured, drag_node, host, neg)
    };
    let schema = RuntimeLeaf { w: 1.0, h: 1.0 };
    assert!(schema.w > 0.0 && schema.h > 0.0);
    let mut encoder = WireEncoder::default();
    let mut keyframe = Vec::new();
    encoder.encode(&store, &changes, &mut keyframe);

    let mut rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(Viewport { width: 300.0, height: 200.0, scale_factor: 1.0 })
        .register_measure_hook(RuntimeLeaf::slot(), Arc::new(RuntimeLeafMeasure))
        .register_drag_contributor(TextContent::slot(), Arc::new(TextDragContributor))
        .register_hit_test_hook(RuntimeLeaf::slot(), ForegroundLeafHitHook::shared())
        .build();

    rt.submit_nv02(&keyframe).expect("submit keyframe");

    // 1. LeafMeasureHook gave auto-sized `measured` its intrinsic 120x60 box.
    let guard = rt.acquire_scene().expect("acquire scene");
    let view = guard.view();
    assert!(view.node_capacity > measured.index() as u32);
    // SAFETY: `guard` holds the published scene read lock and `measured.index() < view.node_capacity`.
    let rect = unsafe { *view.rects.add(measured.index()) };
    assert!((rect.width - 120.0).abs() < 0.01, "rect={rect:?}");
    assert!((rect.height - 60.0).abs() < 0.01, "rect={rect:?}");
    drop(guard);

    // 2. DragPayloadContributor resolved text payload from `drag_node`.
    let payload = rt
        .resolve_internal_drag_payload(drag_node, "", "")
        .expect("resolve drag payload");
    assert_eq!(payload.text.as_deref(), Some("runtime-drag-text"));

    // 3. LeafHitTestHook made `host` win Step 7 foreground above `neg`, and unregistering reverts.
    assert_eq!(rt.hit_test(50.0, 130.0).expect("hit_test"), Some(host));
    assert!(rt.unregister_hit_test_hook(RuntimeLeaf::slot()).expect("unregister"));
    assert_eq!(rt.hit_test(50.0, 130.0).expect("hit_test after unregister"), Some(neg));
}
