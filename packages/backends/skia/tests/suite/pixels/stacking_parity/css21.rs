use super::*;

#[test]
fn css21_step8_beats_inflow_and_z_auto_vs_z_zero_isolation() {
    let (mut headless, mut skia) = make_backends();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    // 1. Positioned z:None (Step 8) paints & hits ABOVE later static in-flow sibling (Step 3/5).
    let (pos_a, static_b) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .display(Display::Block)
            .width(Length::points(240.0))
            .height(Length::points(160.0));
        let pos_a = tx.create();
        tx.edit::<Layout>(pos_a)
            .position(Position::Relative)
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(pos_a).background(Rgba::rgb(220, 38, 38)); // red
        tx.edit::<Interaction>(pos_a).listeners(EventSet::one(InteractionEvent::Press));

        let static_b = tx.create();
        tx.edit::<Layout>(static_b)
            .margin_top(Length::points(-40.0))
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(static_b).background(Rgba::rgb(37, 99, 235)); // blue
        tx.edit::<Interaction>(static_b).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(NodeId::ROOT, &[pos_a, static_b]);
        tx.commit_into(&mut changes);
        (pos_a, static_b)
    };
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (30.0, 30.0),
        Some(pos_a),
        (220, 38, 38),
        "Step 8 positioned beats later static in-flow",
    );
    let _ = static_b;

    // 2. z:None on Relative parent does NOT trap child z:10; z:Some(0) DOES trap child z:10
    //    beneath later sibling with z:Some(5)!
    let (parent_a, child_z10, sibling_z5) = {
        let mut tx = store.tx();
        let parent_a = tx.create();
        tx.edit::<Layout>(parent_a)
            .position(Position::Relative)
            .width(Length::points(100.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(parent_a).opacity(1.0);

        let child_z10 = tx.create();
        tx.edit::<Layout>(child_z10)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(60.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(child_z10)
            .background(Rgba::rgb(34, 197, 94))
            .z_index(Some(10)); // green
        tx.edit::<Interaction>(child_z10).listeners(EventSet::one(InteractionEvent::Press));

        let sibling_z5 = tx.create();
        tx.edit::<Layout>(sibling_z5)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(60.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(sibling_z5)
            .background(Rgba::rgb(234, 88, 12))
            .z_index(Some(5)); // orange
        tx.edit::<Interaction>(sibling_z5).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(parent_a, &[child_z10]);
        tx.set_children(NodeId::ROOT, &[parent_a, sibling_z5]);
        tx.commit_into(&mut changes);
        (parent_a, child_z10, sibling_z5)
    };
    commit_both(&store, &changes, &mut headless, &mut skia);
    // `parent_a` has `z_index: None` -> NOT a stacking context -> `child_z10` beats `sibling_z5`!
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (30.0, 30.0),
        Some(child_z10),
        (34, 197, 94),
        "z:None parent does not trap z:10 child",
    );

    // Flip `parent_a` to `z_index: Some(0)` -> creates a Real SC -> `child_z10` trapped under `sibling_z5`!
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(parent_a).z_index(Some(0));
        tx.commit_into(&mut changes);
    }
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_eq!(
        skia.scene().stats().last_dirty_kind,
        Some(SceneDirtyKind::CompositeOnly)
    );
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (30.0, 30.0),
        Some(sibling_z5),
        (234, 88, 12),
        "z:Some(0) parent traps z:10 child below z:5 sibling",
    );
}

#[test]
fn css21_negative_z_sc_boundaries_including_isolation_blur_and_step7_text() {
    let (mut headless, mut skia) = make_backends();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let (parent, neg_child) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(240.0))
            .height(Length::points(160.0));
        let parent = tx.create();
        tx.edit::<Layout>(parent)
            .position(Position::Relative)
            .width(Length::points(120.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(parent).background(Rgba::rgb(30, 58, 138)); // navy
        tx.edit::<Interaction>(parent).listeners(EventSet::one(InteractionEvent::Press));

        // ADR-009: `TextContent` establishes an inline formatting context (`INLINE_CONTEXT`),
        // so block/positioned children (`neg_child`) live beside an in-flow `text {}` child
        // rather than inside a `TextContent` node.
        let label = tx.create();
        tx.edit::<TextContent>(label).text("XXXX");
        tx.edit::<Typography>(label)
            .color(Rgba::rgb(250, 204, 21))
            .font_size(24.0);

        let neg_child = tx.create();
        tx.edit::<Layout>(neg_child)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(120.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(neg_child)
            .background(Rgba::rgb(16, 185, 129)) // emerald
            .z_index(Some(-1));
        tx.edit::<Interaction>(neg_child).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(parent, &[neg_child, label]);
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.commit_into(&mut changes);
        (parent, neg_child)
    };
    commit_both(&store, &changes, &mut headless, &mut skia);

    // Non-SC parent (`Position::Relative, z:None`): `neg_child` hoists behind `parent`'s navy bg!
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (100.0, 60.0),
        Some(parent),
        (30, 58, 138),
        "neg-z child hoists behind non-SC parent bg",
    );

    // Turn `parent` into Real SC via `Isolation::Isolate`: `neg_child` paints ABOVE `parent` bg
    // (emerald at 100,60), while `parent`'s own Step 7 yellow text paints ABOVE `neg_child`!
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(parent).isolation(Isolation::Isolate);
        tx.commit_into(&mut changes);
    }
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (100.0, 60.0),
        Some(neg_child),
        (16, 185, 129),
        "Isolation::Isolate keeps neg-z child above SC bg",
    );
    let mut px = PixelBuffer::new(VP.width as u32, VP.height as u32);
    skia.rasterize(&mut px, ColorRgba::BLACK);
    let mut saw_yellow_text = false;
    for py in 0..40u32 {
        for pxx in 0..80u32 {
            if let Some((r, g, b)) = px.get_rgb(pxx, py)
                && r > 200
                && g > 180
                && b < 80
            {
                saw_yellow_text = true;
            }
        }
    }
    assert!(
        saw_yellow_text,
        "SC's own Step 7 TextContent foreground must paint ABOVE Step 2 negative-z child"
    );
    // P2-1: Hitting directly inside `parent`'s Step 7 yellow `"XXXX"` text foreground rect
    // `(0..80, 0..40)` must hit `parent` (not `neg_child` behind it) on both Headless and Skia!
    assert_eq!(
        headless.hit_test(&store, 15.0, 15.0),
        Some(parent),
        "P2-1: Headless hit_test inside Step 7 SC text foreground must hit SC"
    );
    assert_eq!(
        skia.hit_test(&store, 15.0, 15.0),
        Some(parent),
        "P2-1: Skia hit_test inside Step 7 SC text foreground must hit SC"
    );

    // Clear `Isolation` back to `Auto`, attach a `table_flags::STACKING_CONTEXT` table ->
    // MUST also establish a Real SC!
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(parent).isolation(Isolation::Auto);
        tx.edit::<TestScMarker>(parent).intensity(1.0);
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.try_row::<TestScMarker>(parent).unwrap().intensity(), 1.0);
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (100.0, 60.0),
        Some(neg_child),
        (16, 185, 129),
        "table_flags::STACKING_CONTEXT establishes Real SC",
    );
}

#[test]
fn css21_display_contents_no_clip_dom_bubbling_and_step7_block_overlap() {
    let (mut headless, mut skia) = make_backends();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let (wrapper, leaf, top_block, modal_ov) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .display(Display::Block)
            .position(Position::Relative)
            .width(Length::points(240.0))
            .height(Length::points(160.0));

        // 1. display:contents wrapper with overflow:hidden + bg + opacity + z_index + transform
        //    must NOT clip its child to 0x0 and must receive bubbled hits from `leaf`!
        let wrapper = tx.create();
        tx.edit::<Layout>(wrapper).display(Display::Contents);
        tx.edit::<Visual>(wrapper)
            .background(Rgba::rgb(255, 0, 255))
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden)
            .opacity(0.2)
            .z_index(Some(-10));
        tx.edit::<Transform>(wrapper).translate_x(500.0);
        tx.edit::<Interaction>(wrapper).listeners(EventSet::one(InteractionEvent::Press));

        let leaf = tx.create();
        tx.edit::<Layout>(leaf)
            .width(Length::points(60.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(leaf).background(Rgba::rgb(16, 185, 129));
        tx.set_children(wrapper, &[leaf]);

        // 2. Step 7 block sibling text paints ABOVE later overlapping block sibling Step 3 background!
        let top_block = tx.create();
        tx.edit::<Layout>(top_block)
            .display(Display::Block)
            .width(Length::points(100.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(top_block).background(Rgba::rgb(30, 58, 138));
        tx.edit::<TextContent>(top_block).text("MMMM");
        tx.edit::<Typography>(top_block)
            .color(Rgba::rgb(250, 204, 21))
            .font_size(24.0);

        let overlap_block = tx.create();
        tx.edit::<Layout>(overlap_block)
            .display(Display::Block)
            .margin_top(Length::points(-40.0))
            .width(Length::points(100.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(overlap_block).background(Rgba::rgb(220, 38, 38));

        // 3. Closed modal overlay (will open below) + high-z document node.
        let high_z = tx.create();
        tx.edit::<Layout>(high_z)
            .position(Position::Absolute)
            .inset_left(Length::points(160.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(50.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(high_z)
            .background(Rgba::rgb(99, 102, 241))
            .z_index(Some(9999));
        tx.edit::<Interaction>(high_z).listeners(EventSet::one(InteractionEvent::Press));

        let modal_ov = tx.create();
        tx.edit::<Layout>(modal_ov)
            .position(Position::Fixed)
            .inset_left(Length::points(100.0))
            .inset_top(Length::points(90.0))
            .width(Length::points(80.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(modal_ov).background(Rgba::rgb(20, 184, 166));
        tx.edit::<Overlay>(modal_ov)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::NONE);

        tx.set_children(
            NodeId::ROOT,
            &[wrapper, top_block, overlap_block, high_z, modal_ov],
        );
        tx.commit_into(&mut changes);
        (wrapper, leaf, top_block, modal_ov)
    };
    let _ = (leaf, top_block);
    commit_both(&store, &changes, &mut headless, &mut skia);

    // `leaf` paints emerald (unclipped by display:contents) and hits bubble to `wrapper`!
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (20.0, 20.0),
        Some(wrapper),
        (16, 185, 129),
        "display:contents unclipped paint and DOM bubbling",
    );

    // `top_block`'s Step 7 yellow text must appear OVER `overlap_block`'s red Step 3 background (y=40..80)!
    let mut px = PixelBuffer::new(VP.width as u32, VP.height as u32);
    skia.rasterize(&mut px, ColorRgba::BLACK);
    let mut saw_step7_yellow = false;
    for py in 40..80u32 {
        for pxx in 0..90u32 {
            if let Some((r, g, b)) = px.get_rgb(pxx, py)
                && r > 200
                && g > 180
                && b < 80
            {
                saw_step7_yellow = true;
            }
        }
    }
    assert!(
        saw_step7_yellow,
        "Step 7 block sibling text must paint above later overlapping block sibling's Step 3 background"
    );

    // Opening modal top-layer overlay blocks clicks on z_index=9999 document node underneath!
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal_ov).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_eq!(headless.hit_test(&store, 180.0, 25.0), None);
    assert_eq!(skia.hit_test(&store, 180.0, 25.0), None);
}

#[test]
fn css21_flex_grid_z_index_vs_block_static_z_index() {
    let (mut headless, mut skia) = make_backends();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let (container, first, second) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(240.0))
            .height(Length::points(160.0));
        let container = tx.create();
        tx.edit::<Layout>(container)
            .display(Display::Block)
            .width(Length::points(120.0))
            .height(Length::points(120.0));

        let first = tx.create();
        tx.edit::<Layout>(first)
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(first)
            .background(Rgba::rgb(220, 38, 38))
            .z_index(Some(5)); // red, static inside Block -> z_index MUST BE IGNORED
        tx.edit::<Interaction>(first).listeners(EventSet::one(InteractionEvent::Press));

        let second = tx.create();
        tx.edit::<Layout>(second)
            .margin_top(Length::points(-40.0))
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(second).background(Rgba::rgb(37, 99, 235)); // blue
        tx.edit::<Interaction>(second).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(container, &[first, second]);
        tx.set_children(NodeId::ROOT, &[container]);
        tx.commit_into(&mut changes);
        (container, first, second)
    };
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (30.0, 35.0),
        Some(second),
        (37, 99, 235),
        "Block child ignores z_index when position:static",
    );

    // Switch container to Flex -> `first` is now a flex item, so `z_index: Some(5)` applies!
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(container)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Column);
        tx.commit_into(&mut changes);
    }
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (30.0, 35.0),
        Some(first),
        (220, 38, 38),
        "Flex item honors z_index even with position:static",
    );

    // Switch container to Grid -> `first` is a grid item, so `z_index: Some(5)` still applies!
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(container).display(Display::Grid);
        tx.set_resource(
            container,
            GridLayout::TEMPLATE_COLUMNS,
            Some(&GridTracks::new(vec![GridTrack::px(80.0)])),
        );
        tx.commit_into(&mut changes);
    }
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (30.0, 35.0),
        Some(first),
        (220, 38, 38),
        "Grid item honors z_index even with position:static",
    );
}

#[test]
fn css21_containing_block_clips_fixed_escape_opacity_zero_vs_visibility_hidden() {
    let (mut headless, mut skia) = make_backends();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let (static_clip, abs_escapes, scroller_translucent, fixed_escapes, invisible_op0, hidden_vis) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .position(Position::Relative)
            .width(Length::points(240.0))
            .height(Length::points(160.0));

        // 1. Static overflow:hidden does NOT clip an absolute child (whose CB is ROOT).
        let static_clip = tx.create();
        tx.edit::<Layout>(static_clip)
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(static_clip)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);

        let abs_escapes = tx.create();
        tx.edit::<Layout>(abs_escapes)
            .position(Position::Absolute)
            .inset_left(Length::points(40.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(30.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(abs_escapes).background(Rgba::rgb(220, 38, 38));
        tx.edit::<Interaction>(abs_escapes).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(static_clip, &[abs_escapes]);

        // 2. Fixed inside `opacity: 0.5` + `Scroll` escapes scroll clip & offset yet inherits opacity!
        let scroller_translucent = tx.create();
        tx.edit::<Layout>(scroller_translucent)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(60.0))
            .width(Length::points(30.0))
            .height(Length::points(30.0));
        tx.edit::<Scroll>(scroller_translucent);
        tx.edit::<Visual>(scroller_translucent).opacity(0.5);

        let fixed_escapes = tx.create();
        tx.edit::<Layout>(fixed_escapes)
            .position(Position::Fixed)
            .inset_left(Length::points(100.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(40.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(fixed_escapes).background(Rgba::rgb(0, 200, 0));
        tx.edit::<Interaction>(fixed_escapes).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(scroller_translucent, &[fixed_escapes]);

        // 3. opacity: 0.0 remains hittable; visibility: hidden is NOT hittable.
        let invisible_op0 = tx.create();
        tx.edit::<Layout>(invisible_op0)
            .position(Position::Absolute)
            .inset_left(Length::points(160.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(30.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(invisible_op0)
            .background(Rgba::rgb(255, 0, 0))
            .opacity(0.0);
        tx.edit::<Interaction>(invisible_op0).listeners(EventSet::one(InteractionEvent::Press));

        let hidden_vis = tx.create();
        tx.edit::<Layout>(hidden_vis)
            .position(Position::Absolute)
            .inset_left(Length::points(160.0))
            .inset_top(Length::points(60.0))
            .width(Length::points(30.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(hidden_vis)
            .background(Rgba::rgb(255, 0, 0))
            .visibility(Visibility::Hidden);
        tx.edit::<Interaction>(hidden_vis).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(
            NodeId::ROOT,
            &[static_clip, scroller_translucent, invisible_op0, hidden_vis],
        );
        tx.commit_into(&mut changes);
        (
            static_clip,
            abs_escapes,
            scroller_translucent,
            fixed_escapes,
            invisible_op0,
            hidden_vis,
        )
    };
    commit_both(&store, &changes, &mut headless, &mut skia);
    headless.set_scroll_offset(scroller_translucent, 0.0, 25.0);
    skia.set_scroll_offset(&store, scroller_translucent, 0.0, 25.0);
    let _ = hidden_vis;

    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (55.0, 25.0),
        Some(abs_escapes),
        (220, 38, 38),
        "static overflow:hidden does not clip absolute child",
    );

    // Flip static_clip to Position::Relative -> now it IS the CB and clips abs_escapes!
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(static_clip).position(Position::Relative);
        tx.commit_into(&mut changes);
    }
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (55.0, 25.0),
        None,
        (0, 0, 0),
        "relative overflow:hidden clips absolute child outside 20x20",
    );

    // Fixed child escapes translucent scroll container's 30x30 clip, yet blends at ~0.5 opacity (g ~ 100)!
    assert_eq!(headless.hit_test(&store, 120.0, 25.0), Some(fixed_escapes));
    assert_eq!(skia.hit_test(&store, 120.0, 25.0), Some(fixed_escapes));
    let mut px = PixelBuffer::new(VP.width as u32, VP.height as u32);
    skia.rasterize(&mut px, ColorRgba::BLACK);
    let (r, g, b) = px.get_rgb(120, 25).unwrap();
    assert!(
        r == 0 && (85..=115).contains(&g) && b == 0,
        "fixed descendant of opacity:0.5 scroller must escape clip yet inherit 0.5 opacity, got ({r},{g},{b})"
    );

    // opacity:0.0 stays hittable (while painting nothing); visibility:hidden is un-hittable!
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (175.0, 25.0),
        Some(invisible_op0),
        (0, 0, 0),
        "opacity:0 remains hittable",
    );
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (175.0, 75.0),
        None,
        (0, 0, 0),
        "visibility:hidden is not hittable",
    );
}

