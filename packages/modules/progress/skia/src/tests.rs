use super::*;
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer};
use nativeview_store::{ChangeSet, Length, Rgba};

nativeview_test_support::install_counting_allocator!();

#[test]
fn progress_bar_paints_determinate_and_indeterminate_with_zero_allocs() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let det = tx.create();
    let indet = tx.create();
    tx.edit::<Progress>(det)
        .value(50.0)
        .total(100.0)
        .tint(Some(Rgba::rgb(0, 122, 255)));
    tx.edit::<Progress>(indet)
        .indeterminate(true)
        .tint(Some(Rgba::rgb(255, 149, 0)));
    tx.set_children(NodeId::ROOT, &[det, indet]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let sys = ProgressSkiaSystem::with_fixed_now(1000);
    let mut surf = CpuSkiaSurface::new_with_scale(100, 10, 1.0).expect("cpu surface");
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 100.0, 10.0, Rgba::WHITE);
    let (ok, allocs) = nativeview_test_support::count_allocs(|| sys.paint(&store, det, &target));
    assert!(ok);
    assert_eq!(allocs, 0, "determinate progress paint must be 0-alloc");
    let mut buf = PixelBuffer::new(100, 10);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert!(buf.get_rgb(25, 5).expect("left").2 > 200);
    assert!(buf.get_rgb(75, 5).expect("right").2 < 80);

    surf.canvas().clear(Color::BLACK);
    let target2 = PluginCanvas::new(surf.canvas(), 100.0, 10.0, Rgba::WHITE);
    let (ok2, allocs2) = nativeview_test_support::count_allocs(|| sys.paint(&store, indet, &target2));
    assert!(ok2);
    assert_eq!(allocs2, 0, "indeterminate progress paint must be 0-alloc");
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert!(buf.get_rgb(50, 5).expect("center").0 > 200);
    assert!(buf.get_rgb(10, 5).expect("left edge").0 < 80);
}

#[test]
fn progress_skia_counts_down_and_flags_time_varying_for_timer_intervals() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let static_bar = tx.create();
    let timer_bar = tx.create();
    tx.edit::<Progress>(static_bar).value(25.0).total(100.0);
    tx.edit::<Progress>(timer_bar)
        .timer_start_s(1000)
        .timer_end_s(1100)
        .counts_down(true)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.set_children(NodeId::ROOT, &[static_bar, timer_bar]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let sys = ProgressSkiaSystem::with_fixed_now(1025);
    assert!(!sys.is_time_varying(&store, static_bar));
    assert!(sys.is_time_varying(&store, timer_bar));

    // At 25% elapsed with counts_down = true, 75% of the bar is filled.
    let mut surf = CpuSkiaSurface::new_with_scale(100, 10, 1.0).expect("cpu surface");
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 100.0, 10.0, Rgba::WHITE);
    let (ok, allocs) = nativeview_test_support::count_allocs(|| sys.paint(&store, timer_bar, &target));
    assert!(ok);
    assert_eq!(allocs, 0);
    let mut buf = PixelBuffer::new(100, 10);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert!(buf.get_rgb(65, 5).expect("65% filled").1 > 180);
    assert!(buf.get_rgb(90, 5).expect("90% track").1 < 80);
}

#[test]
fn progress_skia_defers_visual_children_paints_hidden_children_and_does_not_double_opacity() {
    use nativeview_tables::tables::{Display, Layout, Visual};

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let with_visual = tx.create();
    let visual_child = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();

    tx.edit::<Progress>(with_visual)
        .value(50.0)
        .total(100.0)
        .tint(Some(Rgba::rgb(0, 122, 255)));
    tx.set_children(with_visual, &[visual_child]);

    tx.edit::<Progress>(with_hidden)
        .value(100.0)
        .total(100.0)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.edit::<Visual>(with_hidden).opacity(0.5);
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    tx.set_children(NodeId::ROOT, &[with_visual, with_hidden]);
    tx.commit_into(&mut ChangeSet::default());

    let sys = ProgressSkiaSystem::with_fixed_now(1000);
    assert!(sys.invalidates_on_children());
    assert!(sys.watched_slots().contains(Visual::slot()));
    assert!(sys.watched_slots().contains(Layout::slot()));

    let mut surf = CpuSkiaSurface::new_with_scale(100, 10, 1.0).expect("cpu surface");
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 100.0, 10.0, Rgba::WHITE);

    let (drew_vis, allocs_vis) =
        nativeview_test_support::count_allocs(|| sys.paint(&store, with_visual, &target));
    assert!(!drew_vis, "ProgressSkiaSystem must defer when visual children exist");
    assert_eq!(allocs_vis, 0);

    let (drew_hid, allocs_hid) =
        nativeview_test_support::count_allocs(|| sys.paint(&store, with_hidden, &target));
    assert!(drew_hid, "Display::None child must still paint");
    assert_eq!(allocs_hid, 0);
    let mut buf = PixelBuffer::new(100, 10);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let px = buf.get_rgb(50, 5).expect("filled bar");
    assert!(
        px.1 > 180,
        "Visual::opacity must not be double-applied by ProgressSkiaSystem: {px:?}"
    );
}

#[test]
fn progress_skia_is_time_varying_guards_completed_timers_and_visual_children() {
    use nativeview_tables::tables::{Display, Layout};

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let active_timer = tx.create();
    let timer_with_visual = tx.create();
    let visual_child = tx.create();
    let timer_with_hidden = tx.create();
    let hidden_child = tx.create();

    tx.edit::<Progress>(active_timer)
        .timer_start_s(1000)
        .timer_end_s(1100);
    tx.edit::<Progress>(timer_with_visual)
        .timer_start_s(1000)
        .timer_end_s(1100);
    tx.set_children(timer_with_visual, &[visual_child]);

    tx.edit::<Progress>(timer_with_hidden)
        .timer_start_s(1000)
        .timer_end_s(1100);
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(timer_with_hidden, &[hidden_child]);

    tx.set_children(
        NodeId::ROOT,
        &[active_timer, timer_with_visual, timer_with_hidden],
    );
    tx.commit_into(&mut ChangeSet::default());

    let mid = ProgressSkiaSystem::with_fixed_now(1050);
    assert!(mid.is_time_varying(&store, active_timer));
    assert!(mid.is_time_varying(&store, timer_with_hidden));
    assert!(
        !mid.is_time_varying(&store, timer_with_visual),
        "deferred visual-child progress node must not be time-varying"
    );

    let done = ProgressSkiaSystem::with_fixed_now(1100);
    assert!(
        !done.is_time_varying(&store, active_timer),
        "completed timer must not stay time-varying"
    );
    let past = ProgressSkiaSystem::with_fixed_now(1200);
    assert!(!past.is_time_varying(&store, active_timer));
}

#[test]
fn progress_skia_honors_tall_height_padding_border_inset_and_skips_track_for_explicit_bg() {
    use nativeview_tables::tables::{Layout, Visual};

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let tall_explicit_bg = tx.create();
    tx.edit::<Progress>(tall_explicit_bg)
        .value(50.0)
        .total(100.0)
        .tint(Some(Rgba::rgb(0, 122, 255)));
    tx.edit::<Layout>(tall_explicit_bg)
        .padding_left(Length::points(8.0))
        .padding_right(Length::points(8.0))
        .padding_top(Length::points(4.0))
        .padding_bottom(Length::points(4.0));
    tx.edit::<Visual>(tall_explicit_bg)
        .border_width(2.0)
        .background(Rgba::rgb(30, 30, 30));
    tx.set_children(NodeId::ROOT, &[tall_explicit_bg]);
    tx.commit_into(&mut ChangeSet::default());

    let sys = ProgressSkiaSystem::with_fixed_now(1000);
    let mut surf = CpuSkiaSurface::new_with_scale(120, 36, 1.0).expect("cpu surface");
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 120.0, 36.0, Rgba::WHITE);
    let (drew, allocs) =
        nativeview_test_support::count_allocs(|| sys.paint(&store, tall_explicit_bg, &target));
    assert!(drew);
    assert_eq!(allocs, 0);

    let mut buf = PixelBuffer::new(120, 36);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    // Inset is left=10, right=10 (iw=100), top=6, bottom=6 (ih=24 -> y in [6..30]).
    // Margin stays untouched black.
    assert_eq!(buf.get_rgb(3, 18).expect("left margin"), (0, 0, 0));
    assert_eq!(buf.get_rgb(30, 2).expect("top margin"), (0, 0, 0));
    // Full inset height (y=8 and y=27, well outside an 8px centered strip) is filled blue!
    assert!(
        buf.get_rgb(30, 8).expect("upper filled").2 > 200,
        "tall bar must fill full inset height, not collapse to 8px: {:?}",
        buf.get_rgb(30, 8)
    );
    assert!(
        buf.get_rgb(30, 27).expect("lower filled").2 > 200,
        "tall bar must fill full inset height at bottom: {:?}",
        buf.get_rgb(30, 27)
    );
    // Unfilled right side (x=85, y=18) stays black because explicit Visual::background skipped default track.
    assert_eq!(
        buf.get_rgb(85, 18).expect("unfilled explicit bg"),
        (0, 0, 0),
        "explicit Visual::background must skip default track paint"
    );
}
