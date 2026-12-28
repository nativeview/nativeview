use nativeview_abi::{EventSet, InteractionEvent, NV_PRIMARY_SLOT_NONE, SurfaceId};
use nativeview_tables::tables::{
    core_realization_order, FlexDirection, Interaction, Layout, TextContent, Typography, Visual,
};
use nativeview_engine::{Frame0File, Frame0Meta, StoreBackend, StoreWireReplica, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Rgba};

use crate::{HeadlessBackend, HeadlessMutation};

#[test]
fn headless_commit_layout_hit_test_scene_view_and_frame0_export() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 2.0,
        },
    );

    let mut tx = store.tx();
    let header = tx.create();
    let title = tx.create();
    let btn = tx.create();
    tx.set_children(NodeId::ROOT, &[header, btn]);
    tx.set_children(header, &[title]);

    tx.edit::<Layout>(header)
        .height(Length::points(60.0))
        .padding_left(Length::points(16.0))
        .padding_top(Length::points(12.0));
    tx.edit::<Visual>(header).background(Rgba::rgb(15, 23, 42));
    tx.edit::<TextContent>(title).text("Dashboard");
    tx.edit::<Typography>(title)
        .color(Rgba::WHITE)
        .font_size(20.0)
        .font_weight(700);
    tx.edit::<Layout>(btn)
        .height(Length::points(48.0))
        .flex_direction(FlexDirection::Row);
    tx.edit::<Interaction>(btn).listeners(EventSet::one(InteractionEvent::Press));
    tx.commit_into(&mut changes);

    let stats = backend.commit(&store, &changes).unwrap();
    assert!(stats.mutation_count >= 4);
    assert!(backend
        .last_mutations()
        .iter()
        .any(|m| matches!(m, HeadlessMutation::Create(id, slot) if *id == title && *slot == TextContent::slot())));

    let btn_rect = backend.layout_of(btn).unwrap();
    assert_eq!((btn_rect.x, btn_rect.y, btn_rect.width, btn_rect.height), (0.0, 60.0, 400.0, 48.0));
    assert_eq!(backend.hit_test(&store, 100.0, 80.0), Some(btn));
    assert_eq!(backend.hit_test(&store, 100.0, 20.0), None);

    // The plain root realizes no table; the title's realizing table is `TextContent`.
    assert_eq!(store.primary_slot(NodeId::ROOT).0, NV_PRIMARY_SLOT_NONE);
    assert_eq!(store.primary_slot(title), TextContent::slot());

    // Frame-0 NV02 export round-trips cleanly into a cold replica with live layout.
    let meta = Frame0Meta {
        table_schema_hash: nativeview_tables::tables::core_tables_schema_hash(),
        app_build_id: nativeview_engine::AppBuildId(1),
        env_hash: 0,
    };
    let frame0_bytes = Frame0File::encode(&store, meta).unwrap();
    let mut cold_backend = HeadlessBackend::new();
    cold_backend.set_viewport(SurfaceId::ROOT, Viewport { width: 400.0, height: 300.0, scale_factor: 2.0 });
    let mut cold = StoreWireReplica::new(cold_backend, core_realization_order());
    let (footer, _) = Frame0File::boot_bytes_into_replica(&frame0_bytes, meta, &mut cold).unwrap();
    assert_eq!(footer.node_count, 4);
    assert_eq!(
        cold.store().try_row::<TextContent>(title).map(|t| t.text()),
        Some("Dashboard")
    );
    assert_eq!(cold.backend().layout_of(btn), Some(btn_rect));

    let dump = backend.dump_tree(&store);
    assert!(dump.contains("Dashboard"));
}

#[test]
fn visibility_hidden_blocks_hit_test_while_opacity_zero_remains_hittable_and_fixed_uses_viewport() {
    use nativeview_tables::tables::{BoxShadow, BoxShadows, Position, Visibility};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 500.0,
            height: 400.0,
            scale_factor: 1.0,
        },
    );

    let (parent, zero_op, _hidden_vis, fixed_box) = {
        let mut tx = store.tx();
        let p = tx.create();
        let z = tx.create();
        let h = tx.create();
        let f = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[z, h, f]);

        tx.edit::<Layout>(p)
            .margin_top(Length::points(100.0))
            .margin_left(Length::points(50.0))
            .width(Length::points(200.0))
            .height(Length::points(200.0));
        tx.edit::<Visual>(p).box_shadows(Some(&BoxShadows::new([BoxShadow {
            offset_x: 2.0,
            offset_y: 4.0,
            blur_radius: 8.0,
            spread_radius: 0.0,
            color: Rgba::new(0, 0, 0, 128),
            inset: false,
        }])));

        // opacity == 0.0 is still hit-testable in CSS.
        tx.edit::<Layout>(z)
            .width(Length::points(80.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(z).opacity(0.0);
        tx.edit::<Interaction>(z).listeners(EventSet::one(InteractionEvent::Press));

        // visibility: hidden is NOT hit-testable.
        tx.edit::<Layout>(h)
            .width(Length::points(80.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(h).visibility(Visibility::Hidden);
        tx.edit::<Interaction>(h).listeners(EventSet::one(InteractionEvent::Press));

        // position: fixed is positioned relative to root viewport (0, 0), NOT parent (50, 100).
        tx.edit::<Layout>(f)
            .position(Position::Fixed)
            .inset_top(Length::points(10.0))
            .inset_left(Length::points(20.0))
            .width(Length::points(60.0))
            .height(Length::points(30.0));

        tx.commit_into(&mut changes);
        (p, z, h, f)
    };

    backend.commit(&store, &changes).unwrap();

    // opacity: 0 box at (50, 100, 80x40) hits `zero_op`.
    assert_eq!(backend.hit_test(&store, 70.0, 110.0), Some(zero_op));
    // visibility: hidden box at (50, 140, 80x40) does NOT hit.
    assert_eq!(backend.hit_test(&store, 70.0, 150.0), None);
    // position: fixed box is anchored to viewport (20, 10), NOT parent (50+20, 100+10).
    let fr = backend.layout_of(fixed_box).unwrap();
    assert_eq!((fr.x, fr.y, fr.width, fr.height), (20.0, 10.0, 60.0, 30.0));
    let _ = parent;

    // Stale generation query after removal returns None (no cross-generation rect aliasing).
    let mut tx = store.tx();
    tx.remove(zero_op);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).unwrap();
    assert_eq!(backend.layout_of(zero_op), None);
}

#[test]
fn hit_test_recurses_into_visible_child_under_visibility_hidden_parent() {
    use nativeview_tables::tables::Visibility;
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 300.0, height: 300.0, scale_factor: 1.0 });

    let (hidden_parent, inherit_child, visible_child) = {
        let mut tx = store.tx();
        let p = tx.create();
        let inh = tx.create();
        let vis = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[inh, vis]);
        tx.edit::<Layout>(p).width(Length::points(200.0)).height(Length::points(200.0));
        tx.edit::<Visual>(p).visibility(Visibility::Hidden);
        tx.edit::<Interaction>(p).listeners(EventSet::one(InteractionEvent::Press));
        // Ordinary `Visibility::Inherit` child under Hidden parent inherits hiddenness.
        tx.edit::<Layout>(inh).width(Length::points(80.0)).height(Length::points(80.0));
        tx.edit::<Interaction>(inh).listeners(EventSet::one(InteractionEvent::Press));
        // Explicit `Visibility::Visible` child overrides Hidden parent (CSS parity).
        tx.edit::<Layout>(vis).width(Length::points(80.0)).height(Length::points(80.0));
        tx.edit::<Visual>(vis).visibility(Visibility::Visible);
        tx.edit::<Interaction>(vis).listeners(EventSet::one(InteractionEvent::Press));
        tx.commit_into(&mut changes);
        (p, inh, vis)
    };
    backend.commit(&store, &changes).unwrap();

    let inh_r = backend.layout_of(inherit_child).unwrap();
    let vis_r = backend.layout_of(visible_child).unwrap();
    // Inherit child under Hidden parent: NOT hit-testable.
    assert_eq!(backend.hit_test(&store, inh_r.x + 10.0, inh_r.y + 10.0), None);
    assert_eq!(backend.hit_test_interaction(&store, inh_r.x + 10.0, inh_r.y + 10.0), None);
    // Explicit Visible child under Hidden parent: IS hit-testable.
    assert_eq!(backend.hit_test(&store, vis_r.x + 10.0, vis_r.y + 10.0), Some(visible_child));
    assert_eq!(
        backend.hit_test_interaction(&store, vis_r.x + 10.0, vis_r.y + 10.0),
        Some(visible_child)
    );
    // Inside hidden_parent outside visible_child: must NOT hit hidden_parent.
    assert_eq!(backend.hit_test(&store, 190.0, 190.0), None);
    let _ = hidden_parent;
}

#[test]
fn display_none_collapses_to_zero_layout_no_hit_and_auto_cursor() {
    use nativeview_tables::interaction::CursorKind;
    use nativeview_tables::tables::Display;

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 200.0,
            scale_factor: 1.0,
        },
    );

    let (hidden_bare, hidden_sized, sibling) = {
        let mut tx = store.tx();
        let bare = tx.create();
        let sized = tx.create();
        let sib = tx.create();
        tx.set_children(NodeId::ROOT, &[bare, sized, sib]);

        tx.edit::<Layout>(bare).display(Display::None);
        tx.edit::<Layout>(sized)
            .display(Display::None)
            .width(Length::points(200.0))
            .height(Length::points(40.0));
        tx.edit::<Interaction>(sized)
            .listeners(InteractionEvent::Press | InteractionEvent::Focus)
            .cursor(CursorKind::Pointer);
        tx.edit::<Layout>(sib)
            .width(Length::points(120.0))
            .height(Length::points(30.0));
        tx.edit::<Interaction>(sib)
            .listeners(EventSet::one(InteractionEvent::Press));
        tx.commit_into(&mut changes);
        (bare, sized, sib)
    };
    backend.commit(&store, &changes).unwrap();

    for id in [hidden_bare, hidden_sized] {
        let r = backend.layout_of(id).expect("layout entry exists");
        assert_eq!((r.width, r.height), (0.0, 0.0), "Display::None must lay out as 0x0");
        assert!(!backend.is_interaction_target(&store, id));
        assert_eq!(backend.effective_cursor(&store, id), CursorKind::Auto);
    }
    // Sibling starts at y=0 because both hidden nodes take 0 space in flow.
    let sib_r = backend.layout_of(sibling).expect("sibling layout");
    assert_eq!((sib_r.x, sib_r.y, sib_r.width, sib_r.height), (0.0, 0.0, 120.0, 30.0));
    assert_eq!(backend.hit_test(&store, 10.0, 10.0), Some(sibling));
    assert_eq!(backend.hit_test_interaction(&store, 10.0, 10.0), Some(sibling));

    // Toggling `Display::None -> Display::Flex` re-triggers layout.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(hidden_sized).display(Display::Flex);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).unwrap();
    let grown = backend.layout_of(hidden_sized).expect("unhidden layout");
    assert_eq!((grown.width, grown.height), (200.0, 40.0));
    assert!(backend.is_interaction_target(&store, hidden_sized));
    assert_eq!(backend.layout_of(sibling).unwrap().y, 40.0);
}

#[test]
fn repeated_commits_without_drain_events_coalesce_layout_events_and_drop_removed() {
    use nativeview_abi::{EventBatchBuf, LayoutEvent};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        },
    );

    let (box_a, box_b) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.edit::<Layout>(a)
            .width(Length::points(100.0))
            .height(Length::points(40.0))
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.edit::<Layout>(b)
            .width(Length::points(80.0))
            .height(Length::points(30.0))
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.commit_into(&mut changes);
        (a, b)
    };
    backend.commit(&store, &changes).expect("initial commit");

    // 100 consecutive resizes WITHOUT calling `drain_events()`.
    for i in 1..=100u32 {
        let mut tx = store.tx();
        tx.edit::<Layout>(box_a).width(Length::points(100.0 + i as f32));
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("resize commit");
    }
    // Remove `box_b` before draining; its stale pending layout event must be dropped.
    {
        let mut tx = store.tx();
        tx.remove(box_b);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("remove commit");

    let mut drained = EventBatchBuf::new();
    backend.drain_events(&mut drained);
    let layout_evs: Vec<_> = drained
        .as_validated()
        .iter()
        .filter(|e| e.layout_event() == Some(LayoutEvent::Layout))
        .collect();
    assert_eq!(
        layout_evs.len(),
        1,
        "100 unread commits must coalesce to 1 Layout event for live box_a (removed box_b dropped)"
    );
    assert_eq!(layout_evs[0].node(), box_a);
    assert_eq!(layout_evs[0].width(), 200.0);
}

#[test]
fn display_corners_concentric_resolution_and_cutout_hit_testing() {
    use nativeview_abi::DisplayCornerRadii;
    use nativeview_tables::shape::{BoxShape, CornerKind, DimCoord};
    use nativeview_tables::tables::{CornerRadiusMode, MaskImage, MaskImageRes, Position};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        },
    );

    let initial_corners = DisplayCornerRadii::uniform(44.0, true);
    assert!(backend.set_display_corners(initial_corners));
    assert!(!backend.set_display_corners(initial_corners));
    assert_eq!(backend.display_corners(), initial_corners);

    let (card, backdrop, avatar) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(300.0))
            .padding_left(Length::points(12.0))
            .padding_right(Length::points(12.0))
            .padding_top(Length::points(12.0))
            .padding_bottom(Length::points(12.0));

        // Concentric child inset 12pt from display corners (44pt -> 32pt continuous squircle,
        // with an explicit 8pt minimum floor).
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(376.0))
            .height(Length::points(276.0));
        tx.edit::<Visual>(card)
            .corner_radius_mode(CornerRadiusMode::Concentric)
            .border_radius(8.0);

        // Interactive backdrop + overlapping avatar with a central circular cutout hole.
        let backdrop = tx.create();
        tx.edit::<Layout>(backdrop)
            .position(Position::Absolute)
            .inset_left(Length::points(20.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Interaction>(backdrop).listeners(EventSet::one(InteractionEvent::Press));

        let cutout = MaskImageRes(MaskImage::cutout_one(BoxShape::circle(
            DimCoord::frac(0.5),
            DimCoord::frac(0.5),
            DimCoord::frac(0.25),
        )));
        let avatar = tx.create();
        tx.edit::<Layout>(avatar)
            .position(Position::Absolute)
            .inset_left(Length::points(20.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(avatar).mask_image(Some(&cutout));
        tx.edit::<Interaction>(avatar).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(NodeId::ROOT, &[card, backdrop, avatar]);
        tx.commit_into(&mut changes);
        (card, backdrop, avatar)
    };

    backend.commit(&store, &changes).expect("initial commit");

    // 1. Concentric radius inherits 44pt - 12pt = 32pt squircle from DisplayCornerRadii.
    let resolved = backend
        .scene()
        .resolved_concentric(card)
        .expect("concentric rect resolved");
    for c in resolved.corners {
        assert!(
            (c.radius.resolve(276.0) - 32.0).abs() <= 0.01,
            "expected 32pt concentric radius, got {:?}",
            c.radius
        );
        assert_eq!(c.kind, CornerKind::Squircle);
    }

    // Dropping display corners to zero falls back to the 8pt minimum floor.
    assert!(backend.set_display_corners(DisplayCornerRadii::ZERO));
    backend
        .commit(&store, &ChangeSet::default())
        .expect("recommit after display corner update");
    let floor_resolved = backend
        .scene()
        .resolved_concentric(card)
        .expect("concentric floor resolved");
    for c in floor_resolved.corners {
        assert!(
            (c.radius.resolve(276.0) - 8.0).abs() <= 0.01,
            "expected 8pt minimum floor, got {:?}",
            c.radius
        );
    }

    // 2. Cutout hit-testing: center of hole (70, 70) falls through to `backdrop`;
    //    ring point outside hole (35, 70) hits `avatar`.
    assert_eq!(backend.hit_test(&store, 70.0, 70.0), Some(backdrop));
    assert_eq!(backend.hit_test(&store, 35.0, 70.0), Some(avatar));
}
