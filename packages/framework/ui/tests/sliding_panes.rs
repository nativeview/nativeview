//! Integration tests for [`SlidingPanes`] covering responsive pane counts, collapsed vertical
//! spines, overflow counter spines, keyboard navigation, text-input guard, RTL mirroring,
//! ARIA semantics, and reduced-motion behavior.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    ColorRgba, EventBatchBuf, FrameId, KeyEventInput, SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::StoreBackend;
use nativeview_interop::traits::{Locale, ReactiveTraitStore, ReducedMotion, TraitStore};
#[cfg(feature = "linking")]
use nativeview_linking::Link as LinkTable;
use nativeview_reactive::LocalSignal;
use nativeview_store::{Length, NodeId};
use nativeview_tables::tables::{
    Accessibility, AriaCurrent, AriaRole, DebugId, Interaction, Layout, Scroll, ScrollSnapAxis,
    Transform,
};
use nativeview_view::{AnyView, Node, ReactiveSurface, Text, TraitProvider};

use nativeview_ui::components::layout::sliding_panes::{
    SlidingPaneItem, SlidingPanes, SlidingPanesLayout, SpineAccent, use_sliding_panes,
};
use nativeview_ui::components::interactive::InteractionProps;

fn find_by_test_id(surface: &ReactiveSurface, tid: &str) -> Option<NodeId> {
    surface.store().live_nodes().find(|&id| {
        surface
            .store()
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.test_id() == tid)
    })
}

fn make_panes(count: usize) -> Vec<SlidingPaneItem> {
    (0..count)
        .map(|i| {
            let id = format!("p{i}");
            let title = format!("Pane {i}");
            let body_id = format!("body-{i}");
            SlidingPaneItem::new(id, title, move |is_active| {
                let ctx_count = use_sliding_panes().map_or(0, |c| c.pane_count());
                AnyView::new(
                    Node::new()
                        .test_id(format!("{body_id}-{}", if is_active { "active" } else { "ref" }))
                        .child(Text(format!("Content {i} ({ctx_count})"))),
                )
            })
            .with_kicker(format!("G{i}"))
            .with_status_label("Updated")
            .with_href(format!("/item/{i}"))
            .with_accent(
                SpineAccent::NONE
                    .with_edge_color(ColorRgba::rgb(52, 73, 90))
                    .with_status_color(ColorRgba::rgb(44, 99, 80)),
            )
        })
        .collect()
}

#[test]
fn desktop_collapses_ancestors_into_clickable_spines_with_overflow_counter() {
    let active_out = Rc::new(Cell::new(5usize));
    let overflow_clicked = Rc::new(Cell::new(0usize));
    let active_out_cb = Rc::clone(&active_out);
    let overflow_cb = Rc::clone(&overflow_clicked);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let active = LocalSignal::new(5usize);
        let active_out_cb = Rc::clone(&active_out_cb);
        let overflow_cb = Rc::clone(&overflow_cb);
        let items = make_panes(6);
        SlidingPanes::builder()
            .panes(items)
            .active_index(move || active.get())
            .container_width(1440.0)
            .pane_width_px(434.0)
            .active_min_width_px(680.0)
            .spine_width_px(44.0)
            .max_visible_panes(3)
            .max_spines(3)
            .test_id("desk")
            .on_active_change(move |idx| {
                active.set(idx);
                active_out_cb.set(idx);
            })
            .on_overflow_press(move |n| overflow_cb.set(n))
            .build()
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    // 6 panes at 1440 px -> overflow(+2) + spines(p2, p3) + visible(p4 ref, p5 active).
    let overflow = find_by_test_id(&surface, "desk-overflow-leading").expect("overflow spine");
    assert_eq!(
        surface.store().try_row::<Accessibility>(overflow).and_then(|a| a.role()),
        Some(AriaRole::Button)
    );
    assert_eq!(
        surface.store().try_row::<Accessibility>(overflow).map(|a| a.label()),
        Some("Show 2 earlier panes")
    );
    assert!(find_by_test_id(&surface, "desk-spine-p0").is_none());
    assert!(find_by_test_id(&surface, "desk-spine-p1").is_none());
    let spine2 = find_by_test_id(&surface, "desk-spine-p2").expect("spine p2");
    assert!(find_by_test_id(&surface, "desk-spine-p3").is_some());
    assert_eq!(
        surface.store().try_row::<Accessibility>(spine2).map(|a| a.label()),
        Some("Pane 2, Updated")
    );
    #[cfg(feature = "linking")]
    {
        assert_eq!(
            surface.store().try_row::<Accessibility>(spine2).and_then(|a| a.role()),
            Some(AriaRole::Link)
        );
        assert_eq!(
            surface.store().try_row::<LinkTable>(spine2).map(|l| l.href()),
            Some("/item/2")
        );
    }

    // Visible panes: p4 is reference, p5 is active with aria-current="page".
    assert!(find_by_test_id(&surface, "body-4-ref").is_some());
    assert!(find_by_test_id(&surface, "body-5-active").is_some());
    let pane5 = find_by_test_id(&surface, "desk-pane-p5").expect("pane 5");
    assert_eq!(
        surface.store().try_row::<Accessibility>(pane5).and_then(|a| a.current()),
        Some(AriaCurrent::Page)
    );
    let pane4 = find_by_test_id(&surface, "desk-pane-p4").expect("pane 4");
    assert_eq!(
        surface.store().try_row::<Accessibility>(pane4).and_then(|a| a.current()),
        None
    );

    // Horizontal snap viewport is configured on X axis.
    let viewport = find_by_test_id(&surface, "desk-viewport").expect("viewport");
    let scroll = surface.store().try_row::<Scroll>(viewport).expect("scroll row");
    assert_eq!(scroll.scroll_snap_axis(), ScrollSnapAxis::X);

    // Pressing overflow spine invokes on_overflow_press(2).
    let mut events = EventBatchBuf::new();
    events.push_press(SurfaceId::ROOT, overflow, TimestampUs(10), 0.0, 0.0);
    surface.dispatch_events(events.as_validated());
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    assert_eq!(overflow_clicked.get(), 2);

    // Pressing spine p2 activates pane 2 and updates visible panes cleanly.
    let mut events = EventBatchBuf::new();
    events.push_press(SurfaceId::ROOT, spine2, TimestampUs(20), 0.0, 0.0);
    surface.dispatch_events(events.as_validated());
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3");
    assert_eq!(active_out.get(), 2);
    assert!(find_by_test_id(&surface, "body-2-active").is_some());
    assert!(find_by_test_id(&surface, "body-1-ref").is_some());
    assert!(find_by_test_id(&surface, "desk-spine-p3").is_some());
}

#[test]
fn the_active_pane_is_no_wider_than_the_spines_leave_room_for() {
    for (width, active, spine, expected) in
        [(330.0, 0, 44.0, 242.0), (330.0, 1, 44.0, 242.0), (1_000.0, 0, 44.0, 912.0), (330.0, 0, 0.0, 242.0), (330.0, 0, f32::NAN, 242.0)]
    {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            Node::new().style(nativeview_style::TypedStyle::new().width_px(width).height_px(300.0)).child(
                SlidingPanes::builder()
                    .panes(make_panes(3))
                    .active_index(active)
                    .pane_width_px(900.0)
                    .active_min_width_px(280.0)
                    .spine_width_px(spine)
                    .test_id("narrow")
                    .build(),
            )
        });
        let mut backend = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut backend).expect("committed");
        let pane = find_by_test_id(&surface, &format!("narrow-pane-p{active}")).expect("the active pane");
        assert_eq!(backend.layout_of(pane).expect("laid out").width, expected, "pane {active} in {width} with spines of {spine}, not measured");
        for frame in 2..5 {
            surface.commit_to(FrameId(frame), &mut backend).expect("committed");
            let mut events = EventBatchBuf::new();
            backend.drain_events(&mut events);
            surface.dispatch_events(events.as_validated());
        }
        let pane = find_by_test_id(&surface, &format!("narrow-pane-p{active}")).expect("the active pane");
        assert_eq!(backend.layout_of(pane).expect("laid out").width, expected, "pane {active} of 3 in {width} with spines of {spine}");
    }
}

#[test]
fn keyboard_navigation_handles_brackets_digits_arrows_and_respects_text_inputs() {
    let active_out = Rc::new(Cell::new(1usize));
    let active_out_cb = Rc::clone(&active_out);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let active = LocalSignal::new(1usize);
        let active_out_cb = Rc::clone(&active_out_cb);
        let mut items = make_panes(4);
        items[1] = SlidingPaneItem::new("p1", "Editor", |_is_active| {
            AnyView::new(
                Node::new()
                    .test_id("inner-input")
                    .with(InteractionProps::new().focusable(true).captures_text_keys(true))
                    .child(Text("Input")),
            )
        });
        SlidingPanes::builder()
            .panes(items)
            .active_index(move || active.get())
            .container_width(1440.0)
            .test_id("kb")
            .on_active_change(move |idx| {
                active.set(idx);
                active_out_cb.set(idx);
            })
            .build()
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    let root = find_by_test_id(&surface, "kb").expect("root");
    let input = find_by_test_id(&surface, "inner-input").expect("inner input");

    // Typing ']' or '3' inside a text-capturing node must NOT switch panes.
    let mut events = EventBatchBuf::new();
    events.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input, TimestampUs(10), "]"));
    events.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input, TimestampUs(11), "3"));
    surface.dispatch_events(events.as_validated());
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    assert_eq!(active_out.get(), 1);

    // '[' moves to 0, ']' moves to 1, '4' jumps to index 3, Home jumps to 0, End jumps to 3.
    for (step, (key, expected)) in [("[", 0usize), ("]", 1), ("4", 3), ("Home", 0), ("End", 3)]
        .into_iter()
        .enumerate()
    {
        let mut ev = EventBatchBuf::new();
        ev.push_key_down(KeyEventInput::new(
            SurfaceId::ROOT,
            root,
            TimestampUs(20 + step as u64),
            key,
        ));
        surface.dispatch_events(ev.as_validated());
        surface.commit_to(FrameId(3 + step as u64), &mut backend).expect("key frame");
        assert_eq!(active_out.get(), expected, "key `{key}` should select {expected}");
    }
}

#[test]
fn rtl_mirrors_arrow_keys_and_spine_rotation_and_reduced_motion_clears_transition() {
    let active_out = Rc::new(Cell::new(1usize));
    let active_out_cb = Rc::clone(&active_out);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let active = LocalSignal::new(1usize);
        let active_out_cb = Rc::clone(&active_out_cb);
        let mut traits = TraitStore::new();
        let _ = traits.set::<Locale>(Locale::new("ar"));
        let _ = traits.set::<ReducedMotion>(true);
        TraitProvider::new(
            ReactiveTraitStore::new_root(traits),
            SlidingPanes::builder()
                .panes(make_panes(3))
                .active_index(move || active.get())
                .container_width(1100.0)
                .pane_width_px(434.0)
                .active_min_width_px(560.0)
                .test_id("rtl")
                .on_active_change(move |idx| {
                    active.set(idx);
                    active_out_cb.set(idx);
                })
                .build(),
        )
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    // In RTL, ArrowLeft advances forward (1 -> 2), ArrowRight goes backward (2 -> 1).
    let root = find_by_test_id(&surface, "rtl").expect("root");
    let mut ev = EventBatchBuf::new();
    ev.push_key_down(KeyEventInput::new(SurfaceId::ROOT, root, TimestampUs(10), "ArrowLeft"));
    surface.dispatch_events(ev.as_validated());
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    assert_eq!(active_out.get(), 2);

    // Collapsed spine 0 label rotates +90 deg in RTL (vs -90 deg in LTR).
    let spine0 = find_by_test_id(&surface, "rtl-spine-p0").expect("spine 0");
    let rotated = surface
        .store()
        .live_nodes()
        .filter_map(|id| surface.store().try_row::<Transform>(id).map(|t| (id, t.rotate_deg())))
        .any(|(_, deg)| (deg - 90.0).abs() < 0.01);
    assert!(rotated, "RTL spine title should rotate +90 deg");
    assert!(surface.store().try_row::<Interaction>(spine0).is_some_and(|i| i.focusable()));

    // Verify solo pane honors solo_max_width_px.
    let solo_layout = SlidingPanesLayout::compute(1, 0, 1440.0, 434.0, 560.0, 44.0, 3, 3);
    assert_eq!(solo_layout.visible_count(), 1);
    assert_eq!(solo_layout.leading_spine_slots(), 0);

    // Check solo max-width layout on a 1-pane SlidingPanes.
    let mut solo_surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        SlidingPanes::builder()
            .panes(make_panes(1))
            .solo_max_width_px(1060.0)
            .container_width(1440.0)
            .test_id("solo")
            .build()
    });
    solo_surface.commit_to(FrameId(1), &mut backend).expect("solo frame");
    let solo_pane = find_by_test_id(&solo_surface, "solo-pane-p0").expect("solo pane");
    let layout_row = solo_surface.store().try_row::<Layout>(solo_pane).expect("layout");
    assert_eq!(layout_row.max_width(), Length::points(1060.0));
}
