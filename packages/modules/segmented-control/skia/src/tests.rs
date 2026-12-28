use std::hint::black_box;

use nativeview_abi::{ColorRgba, EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_segmented_control::{
    SegmentIndex, SegmentOptionItem, SegmentedControlValue, SegmentedOptions,
    segmented_control_event_index,
};
use nativeview_store::{ChangeSet, Length};
use nativeview_tables::tables::{Direction, Display, Layout, TextContent};

use super::*;

nativeview_test_support::install_counting_allocator!();

#[test]
fn segmented_control_skia_paints_light_dark_rtl_disabled_zero_alloc_and_dispatches_events() {
    nativeview_tables::tables::register_core_tables();
    let (_, probe) = nativeview_test_support::count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control");

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let ltr = tx.create();
    let rtl = tx.create();
    let tinted = tx.create();
    let disabled_node = tx.create();
    let with_child = tx.create();
    let child = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();

    let opts = SegmentedOptions::new(vec![
        SegmentOptionItem::new("a", ""),
        SegmentOptionItem::new("b", "").disabled(true),
        SegmentOptionItem::new("c", ""),
    ]);

    SegmentedControlValue {
        sizing_labels: opts.sizing_labels(),
        options: Some(opts.clone()),
        selected_index: SegmentIndex(0),
        disabled: false,
        label: "LTR".to_owned(),
        tint: None,
    }
    .write(&mut tx, ltr);

    SegmentedControlValue {
        sizing_labels: opts.sizing_labels(),
        options: Some(opts.clone()),
        selected_index: SegmentIndex(0),
        disabled: false,
        label: "RTL".to_owned(),
        tint: Some(Rgba::rgb(0, 180, 0)),
    }
    .write(&mut tx, rtl);
    tx.edit::<Layout>(rtl).direction(Direction::Rtl);

    let options = SegmentedOptions::new(vec![
        SegmentOptionItem::new("day", "Day"),
        SegmentOptionItem::new("week", "Week"),
        SegmentOptionItem::new("month", "Month"),
    ]);
    SegmentedControlValue {
        sizing_labels: options.sizing_labels(),
        options: Some(options),
        selected_index: SegmentIndex(1),
        disabled: false,
        label: "Tinted".to_owned(),
        tint: Some(Rgba::rgb(37, 99, 235)),
    }
    .write(&mut tx, tinted);

    SegmentedControlValue {
        sizing_labels: opts.sizing_labels(),
        options: Some(opts.clone()),
        selected_index: SegmentIndex(0),
        disabled: true,
        label: "Disabled".to_owned(),
        tint: Some(Rgba::rgb(0, 200, 0)),
    }
    .write(&mut tx, disabled_node);

    SegmentedControlValue {
        sizing_labels: opts.sizing_labels(),
        options: Some(opts.clone()),
        selected_index: SegmentIndex(0),
        disabled: false,
        label: String::new(),
        tint: None,
    }
    .write(&mut tx, with_child);
    tx.set_children(with_child, &[child]);

    SegmentedControlValue {
        sizing_labels: opts.sizing_labels(),
        options: Some(opts),
        selected_index: SegmentIndex(0),
        disabled: false,
        label: String::new(),
        tint: None,
    }
    .write(&mut tx, with_hidden);
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    tx.set_children(
        NodeId::ROOT,
        &[ltr, rtl, tinted, disabled_node, with_child, with_hidden],
    );
    tx.commit_into(&mut ChangeSet::default());

    let mut surf = CpuSkiaSurface::new_with_scale(240, 32, 1.0).expect("cpu surface");
    let mut buf = PixelBuffer::new(240, 32);

    // Defer on visual children (0 alloc).
    let target = PluginCanvas::new(surf.canvas(), 240.0, 32.0, Rgba::BLACK);
    let (drew_child, allocs_child) =
        nativeview_test_support::count_allocs(|| SegmentedControlSkiaSystem.paint(&store, with_child, &target));
    assert!(!drew_child);
    assert_eq!(allocs_child, 0);

    // Light vs Dark mode paints distinct track & pill surfaces with 0 allocations (empty labels).
    surf.canvas().clear(Color::TRANSPARENT);
    let light_target = PluginCanvas::new(surf.canvas(), 240.0, 32.0, Rgba::BLACK);
    let (drew_light, allocs_light) = nativeview_test_support::count_allocs(|| {
        SegmentedControlSkiaSystem.paint(&store, ltr, &light_target)
    });
    assert!(drew_light);
    assert_eq!(allocs_light, 0, "shape-only steady-state paint must be 0 alloc");
    surf.copy_to_pixel_buffer(&mut buf).expect("readback light");
    let light_pill = buf.get_rgb(40, 16).expect("light pill");
    let light_track = buf.get_rgb(200, 16).expect("light track");
    assert!(light_pill.0 > 240, "light pill must be bright: {light_pill:?}");
    assert!(light_track.0 < light_pill.0, "light track dimmer than pill: {light_track:?}");

    surf.canvas().clear(Color::TRANSPARENT);
    let dark_target = PluginCanvas::new(surf.canvas(), 240.0, 32.0, Rgba::WHITE)
        .with_dark_color_scheme(true);
    let (drew_dark, allocs_dark) = nativeview_test_support::count_allocs(|| {
        SegmentedControlSkiaSystem.paint(&store, ltr, &dark_target)
    });
    assert!(drew_dark);
    assert_eq!(allocs_dark, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback dark");
    let dark_pill = buf.get_rgb(40, 16).expect("dark pill");
    let dark_track = buf.get_rgb(200, 16).expect("dark track");
    assert!(dark_track.0 < 60, "dark track must be dark: {dark_track:?}");
    assert!(dark_pill.0 > dark_track.0, "dark pill brighter than track: {dark_pill:?}");

    // RTL places segment 0 active green pill on the right third, not the left third.
    surf.canvas().clear(Color::BLACK);
    let rtl_target = PluginCanvas::new(surf.canvas(), 240.0, 32.0, Rgba::BLACK);
    assert!(SegmentedControlSkiaSystem.paint(&store, rtl, &rtl_target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback rtl");
    let rtl_right = buf.get_rgb(200, 16).expect("rtl right");
    let rtl_left = buf.get_rgb(40, 16).expect("rtl left");
    assert!(rtl_right.1 > 150 && rtl_right.0 < 30, "RTL seg 0 pill on right: {rtl_right:?}");
    assert!(rtl_left.0 > 200, "RTL unselected seg on left: {rtl_left:?}");

    // Disabled dims active green pill alpha.
    surf.canvas().clear(Color::BLACK);
    let dis_target = PluginCanvas::new(surf.canvas(), 240.0, 32.0, Rgba::BLACK);
    assert!(SegmentedControlSkiaSystem.paint(&store, disabled_node, &dis_target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback dis");
    let dis_pill = buf.get_rgb(40, 16).expect("dis pill");
    assert!(dis_pill.1 > 70 && dis_pill.1 < 130, "disabled pill dimmed: {dis_pill:?}");

    // Pointer hit-testing and keyboard dispatch helpers (0 alloc, LTR/RTL, skips disabled).
    assert_eq!(hit_test_segment(&store, ltr, 20.0, 240.0, false), Some(0));
    assert_eq!(hit_test_segment(&store, ltr, 120.0, 240.0, false), None); // segment 1 disabled
    assert_eq!(hit_test_segment(&store, ltr, 220.0, 240.0, false), Some(2));
    assert_eq!(hit_test_segment(&store, rtl, 220.0, 240.0, false), Some(0)); // explicit Layout::Rtl
    assert_eq!(hit_test_segment(&store, disabled_node, 20.0, 240.0, false), None);

    let mut batch = EventBatchBuf::with_capacity(8, 0);
    let (_, dispatch_allocs) = nativeview_test_support::count_allocs(|| {
        // Clicking already-selected segment 0 is suppressed (no redundant Change event).
        assert!(!dispatch_pointer_click(
            &store,
            ltr,
            SurfaceId::ROOT,
            TimestampUs(0),
            20.0,
            240.0,
            false,
            &mut batch
        ));
        assert!(dispatch_pointer_click(
            &store,
            ltr,
            SurfaceId::ROOT,
            TimestampUs(1),
            210.0,
            240.0,
            false,
            &mut batch
        ));
        assert!(dispatch_key_down(
            &store,
            ltr,
            SurfaceId::ROOT,
            TimestampUs(2),
            "ArrowRight",
            false,
            &mut batch
        ));
        assert!(!dispatch_key_down(
            &store,
            disabled_node,
            SurfaceId::ROOT,
            TimestampUs(3),
            "ArrowRight",
            false,
            &mut batch
        ));
    });
    assert_eq!(dispatch_allocs, 0, "hit-test and key dispatch must be 0 alloc");
    // Translucent dark tint over light track composites to light -> dark contrasting text.
    assert_eq!(
        contrasting_text_on(Rgba::new(0, 0, 0, 40), segmented_control_track_color(false)),
        Rgba::rgb(0x0F, 0x17, 0x2A)
    );
    assert_eq!(
        contrasting_text_on(Rgba::new(0, 0, 0, 40), segmented_control_track_color(true)),
        Rgba::WHITE
    );
    let validated = batch.as_validated();
    assert_eq!(validated.len(), 2);
    assert_eq!(segmented_control_event_index(&validated.get(0).unwrap()), Some(Some(2)));
    assert_eq!(segmented_control_event_index(&validated.get(1).unwrap()), Some(Some(2)));

    // Full-scene cached replay with text labels: warm frame hits picture cache with 0 allocations.
    let mut scene_store = NodeStore::new();
    let mut stx = scene_store.tx();
    let sn = stx.create();
    let options = SegmentedOptions::new(vec![
        SegmentOptionItem::new("day", "Day"),
        SegmentOptionItem::new("week", "Week"),
        SegmentOptionItem::new("month", "Month"),
    ]);
    SegmentedControlValue {
        sizing_labels: options.sizing_labels(),
        options: Some(options),
        selected_index: SegmentIndex(1),
        disabled: false,
        label: "Period".to_owned(),
        tint: Some(Rgba::rgb(37, 99, 235)),
    }
    .write(&mut stx, sn);
    stx.edit::<Layout>(sn)
        .width(Length::points(240.0))
        .height(Length::points(32.0));
    stx.edit::<TextContent>(sn).text("suppressed");
    stx.set_children(NodeId::ROOT, &[sn]);
    let mut ch = ChangeSet::default();
    stx.commit_into(&mut ch);

    let mut skia = SkiaBackend::new();
    register(skia.table_registry_mut());
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 240.0,
            height: 32.0,
            scale_factor: 1.0,
        },
    );
    skia.commit(&scene_store, &ch).expect("commit");
    let (scene, registry) = skia.scene_paint_parts();
    surf.render_scene_cached_with_plugins(
        scene,
        1.0,
        ColorRgba::WHITE,
        Some((&scene_store, registry)),
    )
    .expect("cold render");
    let (warm_res, warm_allocs) = nativeview_test_support::count_allocs(|| {
        surf.render_scene_cached_with_plugins(
            scene,
            1.0,
            ColorRgba::WHITE,
            Some((&scene_store, registry)),
        )
    });
    warm_res.expect("warm render");
    assert_eq!(warm_allocs, 0, "warm cached Skia replay must make 0 allocations");
}
