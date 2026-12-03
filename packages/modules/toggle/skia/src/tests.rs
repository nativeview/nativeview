use super::*;
use nve_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer};
use nve_store::ChangeSet;

nve_test_support::install_counting_allocator!();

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
        nve_test_support::count_allocs(|| ToggleSkiaSystem.paint(&store, with_children, &target));
    assert!(!drew_parent, "must defer to fallback visual children");
    assert_eq!(parent_allocs, 0);

    // Checked leaf paints green track on left and white thumb on right with 0 allocs.
    let (drew_on, on_allocs) =
        nve_test_support::count_allocs(|| ToggleSkiaSystem.paint(&store, on_leaf, &target));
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
fn toggle_skia_paints_when_only_hidden_input_or_display_none_children_exist() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let with_hidden_input = tx.create();
    let hidden_input = tx.create();
    let display_none_child = tx.create();

    tx.edit::<Toggle>(with_hidden_input)
        .checked(true)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.edit::<TextInput>(hidden_input)
        .input_kind(InputKind::Hidden)
        .value("on");
    tx.edit::<Layout>(display_none_child).display(Display::None);
    tx.set_children(with_hidden_input, &[hidden_input, display_none_child]);
    tx.set_children(NodeId::ROOT, &[with_hidden_input]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    assert!(ToggleSkiaSystem.invalidates_on_children());

    let mut surf = CpuSkiaSurface::new_with_scale(44, 24, 1.0).expect("cpu surface");
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 44.0, 24.0, Rgba::WHITE);
    let (drew, allocs) = nve_test_support::count_allocs(|| {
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
