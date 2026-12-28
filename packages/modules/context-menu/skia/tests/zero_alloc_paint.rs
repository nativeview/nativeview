//! Zero-allocation steady-state verification for `ContextMenuPaintLayer::prepare_with_backend`,
//! presenter-backed `paint_with_ctx` (`CpuSkiaSurface`), standalone `PaintLayer::paint`, and
//! live `scrub_target_in_backend` across overflowing ZWJ grapheme labels, alternating menu hover
//! highlights, and live `:active` state transitions across accessory controls.

use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventSet, InteractionEvent, NV_POINTER_TYPE_TOUCH, PointerEventInput,
    ScrubTarget, SurfaceId, TimestampUs,
};
use nativeview_backend_skia::{
    CpuSkiaSurface, FocusModality, FramePaintLayers, InteractionState, PaintLayer, SkiaBackend,
    StyleRule, StyleRules,
};
use nativeview_context_menu::{
    AccessoryAlignment, AccessoryEdge, AccessoryLocation, ContextMenuSpec, ContextMenuValue,
    MenuAccessory, MenuAction, PreviewConfig,
};
use nativeview_context_menu_skia::{ContextMenuPaintLayer, ContextMenuSkiaSystem};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{FlexDirection, Interaction, Layout, Responsive, Visual};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_prepare_presenter_paint_and_live_active_scrub_allocate_zero_bytes() {
    assert_counts_only_this_thread();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let (trigger, focused_child, pv, acc, btn_a, btn_b) =
        (tx.create(), tx.create(), tx.create(), tx.create(), tx.create(), tx.create());
    tx.set_children(NodeId::ROOT, &[trigger, pv, acc]);
    tx.set_children(trigger, &[focused_child]);
    tx.set_children(acc, &[btn_a, btn_b]);
    tx.edit::<Interaction>(focused_child).tab_index(Some(0));
    tx.edit::<Layout>(pv).width(Length::points(200.0)).height(Length::points(80.0));
    tx.edit::<Visual>(pv).background(Rgba::rgb(40, 80, 160));
    tx.edit::<Layout>(acc)
        .flex_direction(FlexDirection::Row)
        .width(Length::points(120.0))
        .height(Length::points(36.0));
    let active_red = StyleRules::new(vec![StyleRule::state(
        InteractionState::ACTIVE,
        RowPatch::new().bg(ColorRgba::rgb(255, 0, 0)),
    )]);
    tx.edit::<Layout>(btn_a).flex_grow(1.0);
    tx.edit::<Visual>(btn_a).background(Rgba::rgb(22, 163, 74));
    tx.edit::<Interaction>(btn_a).listen(InteractionEvent::Press);
    tx.edit::<Responsive>(btn_a).style_rules(Some(&active_red));
    tx.edit::<Layout>(btn_b).flex_grow(1.0);
    tx.edit::<Visual>(btn_b).background(Rgba::rgb(234, 179, 8));
    tx.edit::<Interaction>(btn_b).listen(InteractionEvent::Press);
    tx.edit::<Responsive>(btn_b).style_rules(Some(&active_red));

    let spec = ContextMenuSpec::new(vec![
        MenuAction::new(
            1,
            "Share Family Photo 👨‍👩‍👧‍👦👨‍👩‍👧‍👦👨‍👩‍👧‍👦👨‍👩‍👧‍👦👨‍👩‍👧‍👦👨‍👩‍👧‍👦 With Everyone On The Team",
        )
        .subtitle("Subtitles with flags 🇺🇸🇯🇵🇩🇪🇫🇷 and combining accents e\u{0301} also truncate cleanly")
        .into(),
        MenuAction::new(
            2,
            "Duplicate Another Extremely Long Menu Item Title 👨‍👩‍👧‍👦👨‍👩‍👧‍👦 For Highlight Toggling",
        )
        .into(),
    ])
    .preview(PreviewConfig::custom(pv))
    .accessory(
        MenuAccessory::new(acc)
            .location(AccessoryLocation::Preview)
            .edge(AccessoryEdge::Top)
            .alignment(AccessoryAlignment::Center)
            .interactive(true),
    );
    ContextMenuValue {
        spec: Some(spec),
        deferred_resolution: None,
        disabled: false,
        label: String::new(),
        dismiss_revision: 0,
    }
    .write(&mut tx, trigger);
    tx.commit_into(&mut changes);

    let mut backend = SkiaBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 300.0, height: 600.0, scale_factor: 1.0 });
    backend.commit(&store, &changes).expect("commit");
    // Focus a nested descendant so `FocusAnchor::trail` is non-empty during `copy_from` checks.
    let _ = backend
        .layout_tree_mut()
        .scene_mut()
        .set_focus_in_store(&store, Some(focused_child), FocusModality::Keyboard);
    assert!(
        !backend.layout_tree().scene().interaction_tracker().focus_anchor().trail.is_empty(),
        "focus trail must be non-empty to exercise zero-alloc FocusAnchor::copy_from"
    );

    let sys = ContextMenuSkiaSystem::new();
    let mut ev = EventBatchBuf::new();
    assert!(sys.open_for_ancestor_in_backend(
        &backend, &store, trigger, 20.0, 260.0, 300.0, 600.0, SurfaceId::ROOT, TimestampUs(1), &mut ev, true,
    ));
    let popup = sys.active_popup().expect("popup");
    let r0 = (popup.origin_x + 30.0, popup.origin_y + popup.rows[0].y + 12.0);
    let r1 = (popup.origin_x + 30.0, popup.origin_y + popup.rows[1].y + 12.0);
    let hit_a = popup.accessories[0].child_hits[0];
    let hit_b = popup.accessories[0].child_hits[1];
    let pt_a = (hit_a.x + hit_a.width * 0.5, hit_a.y + hit_a.height * 0.5);
    let pt_b = (hit_b.x + hit_b.width * 0.5, hit_b.y + hit_b.height * 0.5);

    let mut layer = ContextMenuPaintLayer::new();
    let mut presenter = CpuSkiaSurface::new(300, 600).expect("cpu presenter");
    let mut standalone = skia_safe::surfaces::raster_n32_premul((300, 600)).expect("surface");
    let mut raw_buf = EventBatchBuf::with_capacity(4, 0);
    let mut out_buf = EventBatchBuf::with_capacity(16, 0);

    // Start a real touch scrub session through `LaidOutScene::resolve_scrub_pointer`.
    raw_buf.push_pointer_scrub(
        PointerEventInput {
            pointer_id: 1,
            pointer_type: NV_POINTER_TYPE_TOUCH,
            ..PointerEventInput::at(SurfaceId::ROOT, NodeId::NULL, TimestampUs(2), InteractionEvent::PointerDown, 20.0, 260.0)
        },
        None,
    );
    let down_ev = raw_buf.as_validated().get(0).expect("down");
    let _ = backend.layout_tree_mut().scene_mut().resolve_scrub_pointer(&store, &down_ev, EventSet::EMPTY, &mut out_buf);

    let mut drive_step = |i: usize, backend: &mut SkiaBackend| {
        let (rx, ry) = if i % 2 == 0 { r0 } else { r1 };
        let (ax, ay, target) = if i % 2 == 0 { (pt_a.0, pt_a.1, btn_a) } else { (pt_b.0, pt_b.1, btn_b) };
        let _ = sys.handle_pointer_move(rx, ry);
        let hit = sys.scrub_target_in_backend(backend, &store, ax, ay);
        assert_eq!(hit, Some(ScrubTarget::Node(target)));
        raw_buf.clear();
        out_buf.clear();
        raw_buf.push_pointer_scrub(
            PointerEventInput {
                pointer_id: 1,
                pointer_type: NV_POINTER_TYPE_TOUCH,
                ..PointerEventInput::at(SurfaceId::ROOT, NodeId::NULL, TimestampUs(10 + i as u64), InteractionEvent::PointerMove, ax, ay)
            },
            hit,
        );
        let mv_ev = raw_buf.as_validated().get(0).expect("move");
        let _ = backend.layout_tree_mut().scene_mut().resolve_scrub_pointer(&store, &mv_ev, EventSet::EMPTY, &mut out_buf);
        layer.prepare_with_backend(&sys, backend, &store, false);
        let overlays = FramePaintLayers { layers: &[&layer], hud_banner: None };
        let _ = presenter.render_scene_cached_with_overlays(
            backend.scene(), 1.0, ColorRgba::rgb(255, 255, 255), overlays, None,
        );
        layer.paint(standalone.canvas(), 1.0);
    };

    // Warm caches across both menu highlights and both `:active`-styled accessory controls.
    for i in 0..4 {
        drive_step(i, &mut backend);
    }

    let (probe, probe_allocs) = count_allocs(|| Box::new(42u64));
    assert!(probe_allocs >= 1);
    drop(probe);

    // Steady-state prepare + presenter `paint_with_ctx` + standalone `paint` + live `:active`
    // transitions across accessory controls and alternating menu highlights past the 256-entry
    // interaction dirty queue cap (300 transitions): 0 allocations!
    let epoch_before = backend.layout_tree().scene().interaction_epoch();
    let (_, allocs) = count_allocs(|| {
        for i in 0..300 {
            drive_step(i, &mut backend);
        }
    });
    assert!(
        backend.layout_tree().scene().interaction_epoch() > epoch_before,
        "scrub loop must actually advance interaction_epoch across :active transitions"
    );
    assert_eq!(
        allocs, 0,
        "steady-state prepare + presenter paint_with_ctx + standalone paint + live :active scrub allocated {allocs} times"
    );
}
