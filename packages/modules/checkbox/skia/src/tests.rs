use super::*;
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer};
use nativeview_store::{ChangeSet, Length};
use nativeview_tables::tables::{Display, Layout};

nativeview_test_support::install_counting_allocator!();

#[test]
fn checkbox_skia_paints_tri_state_zero_alloc_and_defers_on_visual_children() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let unchecked = tx.create();
    let checked = tx.create();
    let mixed = tx.create();
    let with_children = tx.create();
    let child = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();

    tx.edit::<Checkbox>(unchecked).state(CheckboxState::Unchecked);
    tx.edit::<Checkbox>(checked)
        .state(CheckboxState::Checked)
        .tint(Some(Rgba::rgb(0, 180, 0)));
    tx.edit::<Checkbox>(mixed)
        .state(CheckboxState::Indeterminate)
        .tint(Some(Rgba::rgb(0, 100, 220)));

    tx.edit::<Checkbox>(with_children).state(CheckboxState::Checked);
    tx.set_children(with_children, &[child]);

    tx.edit::<Checkbox>(with_hidden)
        .state(CheckboxState::Checked)
        .tint(Some(Rgba::rgb(0, 180, 0)));
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    tx.set_children(
        NodeId::ROOT,
        &[unchecked, checked, mixed, with_children, with_hidden],
    );
    tx.commit_into(&mut ChangeSet::default());

    let watched = CheckboxSkiaSystem.watched_slots();
    assert!(watched.contains(Visual::slot()));
    assert!(watched.contains(Interaction::slot()));
    assert!(watched.contains(Layout::slot()));
    assert!(CheckboxSkiaSystem.invalidates_on_children());

    let mut surf = CpuSkiaSurface::new_with_scale(20, 20, 1.0).expect("cpu surface");
    let mut buf = PixelBuffer::new(20, 20);

    // Defer on visual children (0 alloc).
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 20.0, 20.0, Rgba::WHITE);
    let (drew_parent, parent_allocs) = nativeview_test_support::count_allocs(|| {
        CheckboxSkiaSystem.paint(&store, with_children, &target)
    });
    assert!(!drew_parent, "must defer to visual children");
    assert_eq!(parent_allocs, 0);

    // Checked leaf paints green fill + white checkmark with 0 allocs.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 20.0, 20.0, Rgba::WHITE);
    let (drew_chk, chk_allocs) =
        nativeview_test_support::count_allocs(|| CheckboxSkiaSystem.paint(&store, checked, &target));
    assert!(drew_chk);
    assert_eq!(chk_allocs, 0, "CheckboxSkiaSystem::paint must be 0-alloc");
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let corner_fill = buf.get_rgb(4, 4).expect("corner fill");
    let mark_px = buf.get_rgb(9, 14).expect("checkmark pixel");
    assert!(corner_fill.1 > 150 && corner_fill.0 < 30, "checked green fill: {corner_fill:?}");
    assert!(
        mark_px.0 > 180 && mark_px.1 > 180 && mark_px.2 > 180,
        "checked white checkmark: {mark_px:?}"
    );

    // Indeterminate leaf paints blue fill + centered white horizontal dash with 0 allocs.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 20.0, 20.0, Rgba::WHITE);
    let (drew_mix, mix_allocs) =
        nativeview_test_support::count_allocs(|| CheckboxSkiaSystem.paint(&store, mixed, &target));
    assert!(drew_mix);
    assert_eq!(mix_allocs, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let top_fill = buf.get_rgb(10, 4).expect("top fill");
    let dash_px = buf.get_rgb(10, 10).expect("dash center");
    assert!(top_fill.2 > 190 && top_fill.0 < 30, "indeterminate blue fill: {top_fill:?}");
    assert!(
        dash_px.0 > 200 && dash_px.1 > 200 && dash_px.2 > 200,
        "indeterminate white dash: {dash_px:?}"
    );

    // Unchecked leaf paints border without filling interior.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 20.0, 20.0, Rgba::WHITE);
    let (drew_un, un_allocs) = nativeview_test_support::count_allocs(|| {
        CheckboxSkiaSystem.paint(&store, unchecked, &target)
    });
    assert!(drew_un);
    assert_eq!(un_allocs, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let edge = buf.get_rgb(10, 1).expect("border edge");
    let center = buf.get_rgb(10, 10).expect("empty interior");
    assert!(edge.2 > 120, "unchecked border painted: {edge:?}");
    assert_eq!(center, (0, 0, 0), "unchecked interior stays transparent: {center:?}");

    // Display::None child still paints.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 20.0, 20.0, Rgba::WHITE);
    assert!(CheckboxSkiaSystem.paint(&store, with_hidden, &target));
}

#[test]
fn checkbox_skia_respects_padding_border_explicit_bg_and_single_opacity() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let core_dis = tx.create();
    let explicit_op = tx.create();
    let explicit_bg = tx.create();
    let padded = tx.create();

    tx.edit::<Checkbox>(core_dis)
        .state(CheckboxState::Checked)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.edit::<Interaction>(core_dis).disabled(true);

    tx.edit::<Checkbox>(explicit_op)
        .state(CheckboxState::Checked)
        .disabled(true)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.edit::<Visual>(explicit_op).opacity(0.6);

    tx.edit::<Checkbox>(explicit_bg)
        .state(CheckboxState::Checked)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.edit::<Visual>(explicit_bg)
        .background(Rgba::rgb(220, 40, 40))
        .border_radius(2.0);

    tx.edit::<Checkbox>(padded)
        .state(CheckboxState::Checked)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.edit::<Layout>(padded)
        .padding_left(Length::points(8.0))
        .padding_right(Length::points(8.0))
        .padding_top(Length::points(8.0))
        .padding_bottom(Length::points(8.0));
    tx.edit::<Visual>(padded).border_width(2.0);

    tx.set_children(NodeId::ROOT, &[core_dis, explicit_op, explicit_bg, padded]);
    tx.commit_into(&mut ChangeSet::default());

    let mut surf = CpuSkiaSurface::new_with_scale(20, 20, 1.0).expect("cpu surface");
    let mut buf = PixelBuffer::new(20, 20);

    // Core Interaction::disabled dims fill to ~50% when Visual::opacity is unset.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 20.0, 20.0, Rgba::WHITE);
    assert!(CheckboxSkiaSystem.paint(&store, core_dis, &target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let dis_px = buf.get_rgb(4, 4).expect("dis");
    assert!(dis_px.1 > 80 && dis_px.1 < 125, "core disabled dims ~50%: {dis_px:?}");

    // Explicit Visual::opacity prevents double-dimming.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 20.0, 20.0, Rgba::WHITE);
    assert!(CheckboxSkiaSystem.paint(&store, explicit_op, &target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let op_px = buf.get_rgb(4, 4).expect("op");
    assert!(op_px.1 > 180, "explicit Visual::opacity must not double-dim: {op_px:?}");

    // Explicit Visual::background skips default green fill (only white checkmark paints).
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 20.0, 20.0, Rgba::WHITE);
    assert!(CheckboxSkiaSystem.paint(&store, explicit_bg, &target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let bg_corner = buf.get_rgb(4, 4).expect("bg corner");
    assert_eq!(bg_corner, (0, 0, 0), "explicit Visual::background skips default fill: {bg_corner:?}");

    // Inset by explicit Layout padding + Visual::border_width leaves outer margin untouched.
    let mut surf_pad = CpuSkiaSurface::new_with_scale(40, 40, 1.0).expect("cpu surface");
    let mut buf_pad = PixelBuffer::new(40, 40);
    surf_pad.canvas().clear(Color::BLACK);
    let target_pad = PluginCanvas::new(surf_pad.canvas(), 40.0, 40.0, Rgba::WHITE);
    let (drew_pad, pad_allocs) = nativeview_test_support::count_allocs(|| {
        CheckboxSkiaSystem.paint(&store, padded, &target_pad)
    });
    assert!(drew_pad);
    assert_eq!(pad_allocs, 0);
    surf_pad.copy_to_pixel_buffer(&mut buf_pad).expect("readback");
    assert_eq!(buf_pad.get_rgb(4, 20).unwrap(), (0, 0, 0), "margin untouched");
    let inner = buf_pad.get_rgb(13, 13).unwrap();
    assert!(inner.1 > 170 && inner.0 < 30, "inner checkbox green: {inner:?}");
}

#[test]
fn checkbox_skia_honors_explicit_zero_radius_skips_tiny_marks_and_isolates_disabled_elbow() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let sharp = tx.create();
    let disabled_chk = tx.create();
    let tiny = tx.create();

    tx.edit::<Checkbox>(sharp)
        .state(CheckboxState::Checked)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.edit::<Visual>(sharp).border_radius(0.0);

    tx.edit::<Checkbox>(disabled_chk)
        .state(CheckboxState::Checked)
        .disabled(true)
        .tint(Some(Rgba::rgb(0, 200, 0)));

    tx.edit::<Checkbox>(tiny)
        .state(CheckboxState::Checked)
        .tint(Some(Rgba::rgb(0, 200, 0)));

    tx.set_children(NodeId::ROOT, &[sharp, disabled_chk, tiny]);
    tx.commit_into(&mut ChangeSet::default());

    let mut surf = CpuSkiaSurface::new_with_scale(20, 20, 1.0).expect("cpu surface");
    let mut buf = PixelBuffer::new(20, 20);

    // Explicit `Visual::border_radius(0.0)` fills the corner pixel (0, 0) instead of rounding.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 20.0, 20.0, Rgba::WHITE);
    assert!(CheckboxSkiaSystem.paint(&store, sharp, &target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let corner = buf.get_rgb(0, 0).expect("sharp corner");
    assert!(corner.1 > 170, "explicit border_radius(0.0) must paint sharp corner: {corner:?}");

    // Disabled checkmark uses `save_layer_alpha_f` (0 alloc, no elbow bright dot above ~135).
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 20.0, 20.0, Rgba::WHITE);
    let (drew, allocs) = nativeview_test_support::count_allocs(|| {
        CheckboxSkiaSystem.paint(&store, disabled_chk, &target)
    });
    assert!(drew);
    assert_eq!(allocs, 0, "disabled save_layer_alpha_f paint must remain 0-alloc");
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let elbow = buf.get_rgb(9, 14).expect("checkmark elbow");
    assert!(
        elbow.0 <= 145 && elbow.1 <= 145 && elbow.2 <= 145,
        "disabled checkmark elbow must not double-blend brighter than 50% white: {elbow:?}"
    );

    // Tight 3x3 box skips checkmark stroke cleanly without clipping artifacts (0 alloc).
    let mut tiny_surf = CpuSkiaSurface::new_with_scale(3, 3, 1.0).expect("tiny surface");
    let mut tiny_buf = PixelBuffer::new(3, 3);
    tiny_surf.canvas().clear(Color::BLACK);
    let tiny_target = PluginCanvas::new(tiny_surf.canvas(), 3.0, 3.0, Rgba::WHITE);
    let (drew_tiny, tiny_allocs) = nativeview_test_support::count_allocs(|| {
        CheckboxSkiaSystem.paint(&store, tiny, &tiny_target)
    });
    assert!(drew_tiny);
    assert_eq!(tiny_allocs, 0);
    tiny_surf.copy_to_pixel_buffer(&mut tiny_buf).expect("readback");
    let mid = tiny_buf.get_rgb(1, 1).expect("tiny center");
    assert!(mid.1 > 150 && mid.0 < 30, "tiny 3x3 box skips white mark and stays green: {mid:?}");
}
