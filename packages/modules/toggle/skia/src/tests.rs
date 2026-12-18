use super::*;
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer};
use nativeview_store::{ChangeSet, Length};
use nativeview_tables::tables::{Display, Layout};

nativeview_test_support::install_counting_allocator!();

#[test]
fn toggle_skia_paints_leaf_and_defers_when_fallback_children_exist() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let on_leaf = tx.create();
    let off_leaf = tx.create();
    let with_children = tx.create();
    let child = tx.create();

    tx.edit::<Toggle>(on_leaf)
        .checked(true)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.edit::<Toggle>(off_leaf).checked(false);
    tx.edit::<Toggle>(with_children).checked(true);
    tx.set_children(with_children, &[child]);
    tx.set_children(NodeId::ROOT, &[on_leaf, off_leaf, with_children]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut surf = CpuSkiaSurface::new_with_scale(44, 24, 1.0).expect("cpu surface");
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 44.0, 24.0, Rgba::WHITE);

    // Node with children defers cleanly (returns false, 0 allocs).
    let (drew_parent, parent_allocs) =
        nativeview_test_support::count_allocs(|| ToggleSkiaSystem.paint(&store, with_children, &target));
    assert!(!drew_parent, "must defer to fallback visual children");
    assert_eq!(parent_allocs, 0);

    // Checked leaf paints green track on left and white thumb on right with 0 allocs.
    let (drew_on, on_allocs) =
        nativeview_test_support::count_allocs(|| ToggleSkiaSystem.paint(&store, on_leaf, &target));
    assert!(drew_on);
    assert_eq!(on_allocs, 0, "toggle Skia paint must be 0-alloc");
    let mut buf = PixelBuffer::new(44, 24);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let left_track = buf.get_rgb(10, 12).expect("left track");
    let right_thumb = buf.get_rgb(32, 12).expect("right thumb");
    assert!(left_track.1 > 180 && left_track.0 < 20, "checked track green: {left_track:?}");
    assert!(
        right_thumb.0 > 240 && right_thumb.1 > 240 && right_thumb.2 > 240,
        "checked thumb white on right: {right_thumb:?}"
    );

    // Unchecked leaf paints white thumb on left.
    surf.canvas().clear(Color::BLACK);
    let target_off = PluginCanvas::new(surf.canvas(), 44.0, 24.0, Rgba::WHITE);
    assert!(ToggleSkiaSystem.paint(&store, off_leaf, &target_off));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let left_thumb = buf.get_rgb(12, 12).expect("left thumb");
    assert!(
        left_thumb.0 > 240 && left_thumb.1 > 240 && left_thumb.2 > 240,
        "unchecked thumb white on left: {left_thumb:?}"
    );
}

#[test]
fn toggle_skia_paints_when_only_display_none_children_exist() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let with_hidden_input = tx.create();
    let display_none_child = tx.create();

    tx.edit::<Toggle>(with_hidden_input)
        .checked(true)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.edit::<Layout>(display_none_child).display(Display::None);
    tx.set_children(with_hidden_input, &[display_none_child]);
    tx.set_children(NodeId::ROOT, &[with_hidden_input]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    assert!(ToggleSkiaSystem.invalidates_on_children());

    let mut surf = CpuSkiaSurface::new_with_scale(44, 24, 1.0).expect("cpu surface");
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 44.0, 24.0, Rgba::WHITE);
    let (drew, allocs) = nativeview_test_support::count_allocs(|| {
        ToggleSkiaSystem.paint(&store, with_hidden_input, &target)
    });
    assert!(drew, "standalone Toggle with HiddenInput/display:none children must still paint");
    assert_eq!(allocs, 0);

    let mut buf = PixelBuffer::new(44, 24);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let left_track = buf.get_rgb(10, 12).expect("left track");
    let right_thumb = buf.get_rgb(32, 12).expect("right thumb");
    assert!(left_track.1 > 180 && left_track.0 < 20, "checked track green: {left_track:?}");
    assert!(
        right_thumb.0 > 240 && right_thumb.1 > 240 && right_thumb.2 > 240,
        "checked thumb white on right: {right_thumb:?}"
    );
}

#[test]
fn toggle_skia_respects_interaction_disabled_without_double_applying_visual_opacity() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let core_dis = tx.create();
    let explicit_op = tx.create();

    tx.edit::<Toggle>(core_dis)
        .checked(true)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.edit::<Interaction>(core_dis).disabled(true);

    tx.edit::<Toggle>(explicit_op)
        .checked(true)
        .disabled(true)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.edit::<Visual>(explicit_op).opacity(0.6);

    tx.set_children(NodeId::ROOT, &[core_dis, explicit_op]);
    tx.commit_into(&mut ChangeSet::default());

    let watched = ToggleSkiaSystem.watched_slots();
    assert!(watched.contains(Visual::slot()));
    assert!(watched.contains(Interaction::slot()));
    assert!(watched.contains(Layout::slot()));

    let mut surf = CpuSkiaSurface::new_with_scale(44, 24, 1.0).expect("cpu surface");
    let mut buf = PixelBuffer::new(44, 24);

    // Core `Interaction::disabled` dims track to ~50% (G ~ 100 over black).
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 44.0, 24.0, Rgba::WHITE);
    let (drew_dis, allocs_dis) =
        nativeview_test_support::count_allocs(|| ToggleSkiaSystem.paint(&store, core_dis, &target));
    assert!(drew_dis);
    assert_eq!(allocs_dis, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let dis_track = buf.get_rgb(10, 12).expect("disabled track");
    assert!(
        dis_track.1 > 80 && dis_track.1 < 130,
        "core Interaction::disabled must dim track to ~50%: {dis_track:?}"
    );

    // Explicit `Visual::opacity(0.6)` is applied by compositor, so plugin paints full-alpha track.
    surf.canvas().clear(Color::BLACK);
    let target2 = PluginCanvas::new(surf.canvas(), 44.0, 24.0, Rgba::WHITE);
    let (drew_op, allocs_op) = nativeview_test_support::count_allocs(|| {
        ToggleSkiaSystem.paint(&store, explicit_op, &target2)
    });
    assert!(drew_op);
    assert_eq!(allocs_op, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let op_track = buf.get_rgb(10, 12).expect("explicit opacity track");
    assert!(
        op_track.1 > 180,
        "explicit Visual::opacity must not be double-dimmed by plugin: {op_track:?}"
    );
}

#[test]
fn toggle_skia_insets_by_layout_padding_and_border_width_with_zero_allocs() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let padded = tx.create();
    tx.edit::<Toggle>(padded)
        .checked(true)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.edit::<Layout>(padded)
        .padding_left(Length::points(10.0))
        .padding_right(Length::points(10.0))
        .padding_top(Length::points(6.0))
        .padding_bottom(Length::points(6.0));
    tx.edit::<Visual>(padded).border_width(2.0);
    tx.set_children(NodeId::ROOT, &[padded]);
    tx.commit_into(&mut ChangeSet::default());

    let mut surf = CpuSkiaSurface::new_with_scale(68, 40, 1.0).expect("cpu surface");
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 68.0, 40.0, Rgba::WHITE);
    let (drew, allocs) =
        nativeview_test_support::count_allocs(|| ToggleSkiaSystem.paint(&store, padded, &target));
    assert!(drew);
    assert_eq!(allocs, 0);

    let mut buf = PixelBuffer::new(68, 40);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    // Padding + border margin (x=4, y=20) stays black; inner capsule (x=22, y=20) paints green.
    let margin = buf.get_rgb(4, 20).expect("margin");
    let inner = buf.get_rgb(22, 20).expect("inner");
    assert_eq!(margin, (0, 0, 0), "padding/border margin must remain untouched: {margin:?}");
    assert!(inner.1 > 180 && inner.0 < 20, "inner capsule must paint inside inset: {inner:?}");
}
