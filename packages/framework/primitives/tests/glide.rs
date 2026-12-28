//! Comprehensive unit, edge-case, zero-alloc, and headless store tests for `glide`.

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, PointerEventInput, SurfaceId,
    TimestampUs, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_primitives::glide::{
    self, glide_anchor_name, is_glide_hover_pointer, resolve_glide_source,
    write_glide_anchor_name, GlideFit, GlideMotion, GlidePhase, GlideSource, GlideTrackState,
    GlideTransitionKind, DEFAULT_GLIDE_WARM_WINDOW_MS,
};
use nativeview_reactive::Signal;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{AnchorPlacement, AnchorSizeMatch, Responsive, Visual};
use nativeview_test_support::measure_allocs;
use nativeview_view::{AnyView, Node, Prop, ReactiveSurface, Show, Text};

nativeview_test_support::install_counting_allocator!();

fn dispatch_pointer(
    surface: &mut ReactiveSurface,
    node: NodeId,
    event: InteractionEvent,
    x: f32,
    y: f32,
    pointer_type: u8,
    ts_us: u64,
) {
    let mut batch = EventBatchBuf::new();
    let flags = if matches!(event, InteractionEvent::PointerEnter | InteractionEvent::PointerLeave) {
        EventFlags::NO_BUBBLE
    } else {
        EventFlags::EMPTY
    };
    batch.push_pointer(PointerEventInput {
        pointer_type,
        flags,
        ..PointerEventInput::at(SurfaceId::ROOT, node, TimestampUs(ts_us), event, x, y)
    });
    surface.dispatch_events(batch.as_validated());
}

fn find_by_test_id(store: &NodeStore, tid: &str) -> Option<NodeId> {
    store.live_nodes().find(|&id| {
        store
            .try_row::<nativeview_tables::tables::DebugId>(id)
            .is_some_and(|d| d.test_id() == tid)
    })
}

#[test]
fn glide_track_cold_appear_warm_glide_in_place_exit_and_cold_reentry() {
    let mut tr = GlideTrackState::new().with_warm_window_ms(180);
    assert_eq!(tr.phase(), GlidePhase::Hidden);
    assert_eq!(tr.anchor_key(), None);

    // 1. Cold appear: snaps straight to "inbox" with FadeOnly (zero fly-in from (0, 0)).
    let s1 = tr.update(Some("inbox"), 1_000.0, false);
    assert_eq!(s1.phase, GlidePhase::Snapped);
    assert_eq!(s1.anchor_key, Some("inbox"));
    assert_eq!(s1.anchor_name, Some(glide_anchor_name("inbox").as_str()));
    assert!(s1.visible);
    assert_eq!(s1.transition, GlideTransitionKind::FadeOnly);

    // 2. Warm retarget to sibling "projects": glides smoothly!
    let s2 = tr.update(Some("projects"), 1_050.0, false);
    assert_eq!(s2.phase, GlidePhase::Gliding);
    assert_eq!(s2.anchor_key, Some("projects"));
    assert!(s2.visible);
    assert_eq!(s2.transition, GlideTransitionKind::GlideAndFade);

    // 3. Pointer leaves: retains "projects" and uses FadeOnly (crisp ease-out, zero overshoot).
    let s3 = tr.update(None, 1_100.0, false);
    assert_eq!(s3.phase, GlidePhase::Exiting);
    assert_eq!(s3.anchor_key, Some("projects"));
    assert!(!s3.visible);
    assert_eq!(s3.transition, GlideTransitionKind::FadeOnly);

    // 4. Re-enter "billing" WITHIN warm window (180ms): glides seamlessly from "projects"!
    let s4 = tr.update(Some("billing"), 1_250.0, false);
    assert_eq!(s4.phase, GlidePhase::Gliding);
    assert_eq!(s4.anchor_key, Some("billing"));
    assert!(s4.visible);
    assert_eq!(s4.transition, GlideTransitionKind::GlideAndFade);

    // 5. Leave again, then re-enter SAME key AFTER warm window expires -> cold snap (no stale fly-in)!
    let _ = tr.update(None, 2_000.0, false);
    let s5_same = tr.update(Some("billing"), 2_500.0, false);
    assert_eq!(s5_same.phase, GlidePhase::Snapped);
    assert_eq!(s5_same.transition, GlideTransitionKind::FadeOnly);

    // 6. Leave again, then re-enter DIFFERENT key after warm window expires -> cold snap!
    let _ = tr.update(None, 3_000.0, false);
    let s6 = tr.update(Some("settings"), 3_500.0, false);
    assert_eq!(s6.phase, GlidePhase::Snapped);
    assert_eq!(s6.anchor_key, Some("settings"));
    assert!(s6.visible);
    assert_eq!(s6.transition, GlideTransitionKind::FadeOnly);
}

#[test]
fn glide_track_handles_reduced_motion_unmount_and_clock_anomalies() {
    let mut tr = GlideTrackState::new().with_initial(Some("a"));
    assert_eq!(tr.phase(), GlidePhase::Snapped);

    // Under reduced motion, retargeting snaps with GlideTransitionKind::None.
    let sr = tr.update(Some("b"), 100.0, true);
    assert_eq!(sr.phase, GlidePhase::Snapped);
    assert_eq!(sr.transition, GlideTransitionKind::None);

    // Unmounting live anchored target hides immediately (even when not Exiting).
    assert!(tr.on_target_unmounted("b"));
    assert_eq!(tr.phase(), GlidePhase::Hidden);
    assert_eq!(tr.anchor_key(), None);
    assert!(!tr.on_target_unmounted("b"));

    // Backward or NaN timestamps never falsely treat a cold entry as warm.
    let _ = tr.update(Some("x"), 500.0, false);
    let _ = tr.update(None, 600.0, false);
    let back = tr.update(Some("y"), 400.0, false);
    assert_eq!(back.phase, GlidePhase::Snapped);
    let _ = tr.update(None, 700.0, false);
    let nan = tr.update(Some("z"), f64::NAN, false);
    assert_eq!(nan.phase, GlidePhase::Snapped);
}

#[test]
fn glide_source_fit_inset_bars_anchor_sanitization_and_touch_filter() {
    assert_eq!(
        resolve_glide_source(GlideSource::Active, Some("a"), Some("b"), Some("c")),
        Some("a")
    );
    assert_eq!(
        resolve_glide_source(GlideSource::Hover, Some("a"), Some("b"), Some("c")),
        Some("b")
    );
    assert_eq!(
        resolve_glide_source(GlideSource::Focus, Some("a"), Some("b"), Some("c")),
        Some("c")
    );
    assert_eq!(
        resolve_glide_source(GlideSource::HoverOrActive, Some("a"), Some("b"), None),
        Some("b")
    );
    assert_eq!(
        resolve_glide_source(GlideSource::HoverOrActive, Some("a"), None, None),
        Some("a")
    );
    assert_eq!(
        resolve_glide_source(GlideSource::HoverExcludingActive, Some("a"), Some("a"), None),
        None
    );
    assert_eq!(
        resolve_glide_source(GlideSource::HoverExcludingActive, Some("a"), Some("b"), None),
        Some("b")
    );

    // Inset edge-bar placements & negative offsets keep every bar strictly inside target bounds.
    let leading = GlideFit::LeadingBar { thickness_px: 3.0 };
    assert_eq!(leading.anchor_placement(false), AnchorPlacement::Inset);
    assert_eq!(leading.anchor_offset_px(false), 0.0);
    assert_eq!(leading.anchor_placement(true), AnchorPlacement::RightStart);
    assert_eq!(leading.anchor_offset_px(true), -3.0);

    let trailing = GlideFit::TrailingBar { thickness_px: 3.0 };
    assert_eq!(trailing.anchor_placement(false), AnchorPlacement::RightStart);
    assert_eq!(trailing.anchor_offset_px(false), -3.0);
    assert_eq!(trailing.anchor_placement(true), AnchorPlacement::Inset);
    assert_eq!(trailing.anchor_offset_px(true), 0.0);

    let bottom = GlideFit::BottomBar { thickness_px: 2.0 };
    assert_eq!(bottom.anchor_placement(false), AnchorPlacement::BottomStart);
    assert_eq!(bottom.anchor_offset_px(false), -2.0);
    assert_eq!(bottom.size_match(), AnchorSizeMatch::Width);

    let top = GlideFit::TopBar { thickness_px: 2.0 };
    assert_eq!(top.anchor_placement(false), AnchorPlacement::Inset);
    assert_eq!(top.anchor_offset_px(false), 0.0);
    assert_eq!(GlideFit::Fill.size_match(), AnchorSizeMatch::Both);

    // Arbitrary keys with slashes, spaces, and unicode become valid CSS dashed-ident suffixes.
    let weird = glide_anchor_name("/projects/billing revamp 🚀");
    assert!(weird.starts_with("nv-g-"));
    assert_eq!(weird.len(), 21);
    assert!(weird[5..].chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(weird, glide_anchor_name("/projects/billing revamp"));

    assert!(is_glide_hover_pointer(NV_POINTER_TYPE_MOUSE));
    assert!(is_glide_hover_pointer(NV_POINTER_TYPE_PEN));
    assert!(!is_glide_hover_pointer(NV_POINTER_TYPE_TOUCH));
    assert_eq!(DEFAULT_GLIDE_WARM_WINDOW_MS, 180);
}

#[test]
fn glide_track_steady_state_updates_are_zero_alloc() {
    let mut tr = GlideTrackState::new();
    let mut buf = String::with_capacity(32);
    let _ = tr.update(Some("projects/billing-revamp-item"), 0.0, false);
    write_glide_anchor_name("projects/billing-revamp-item", &mut buf);

    let keys = ["inbox", "my-issues", "projects", "billing", "reports"];
    let ((), stats) = measure_allocs(|| {
        for i in 0..500usize {
            let k = keys[i % keys.len()];
            let snap = tr.update(Some(k), (i as f64) * 16.0, false);
            assert!(snap.visible);
            assert_eq!(snap.anchor_key, Some(k));
            write_glide_anchor_name(k, &mut buf);
        }
        let leave = tr.update(None, 9_000.0, false);
        assert!(!leave.visible);
        let warm = tr.update(Some("inbox"), 9_050.0, false);
        assert_eq!(warm.phase, GlidePhase::Gliding);
    });
    assert_eq!(
        stats.allocs, 0,
        "GlideTrackState::update and write_glide_anchor_name must be strictly 0-alloc in steady state"
    );
}

#[test]
fn glide_scope_targets_hybrid_touch_and_multi_child_unmount_safety() {
    let active_cell: std::rc::Rc<std::cell::Cell<Option<Signal<Option<String>>>>> =
        std::rc::Rc::new(std::cell::Cell::new(None));
    let show_extra_cell: std::rc::Rc<std::cell::Cell<Option<Signal<bool>>>> =
        std::rc::Rc::new(std::cell::Cell::new(None));
    let active_init = active_cell.clone();
    let show_extra_init = show_extra_cell.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let active = Signal::new(Some("inbox".to_owned()));
        let show_extra = Signal::new(true);
        active_init.set(Some(active));
        show_extra_init.set(Some(show_extra));
        glide::Scope::builder()
            .test_id("glide-scope")
            .active(move || active.get())
            .leave_grace_ms(0)
            .children(AnyView::new((
                glide::Indicator::builder()
                    .test_id("active-ind")
                    .source(GlideSource::Active)
                    .motion(GlideMotion::Snappy)
                    .build(),
                glide::Indicator::builder()
                    .test_id("hover-ind")
                    .source(GlideSource::HoverExcludingActive)
                    .motion(GlideMotion::Snappy)
                    .build(),
                glide::Target::builder()
                    .value("inbox")
                    .test_id("item-inbox")
                    .children(AnyView::new(Text("Inbox")))
                    .build(),
                glide::Target::builder()
                    .value("projects")
                    .test_id("item-projects")
                    .children(AnyView::new(Text("Projects")))
                    .build(),
                Show::new(move || show_extra.get(), || {
                    AnyView::new((
                        glide::Target::builder()
                            .value("child-1")
                            .test_id("item-c1")
                            .children(AnyView::new(Text("Child 1")))
                            .build(),
                        glide::Target::builder()
                            .value("child-2")
                            .test_id("item-c2")
                            .children(AnyView::new(Text("Child 2")))
                            .build(),
                    ))
                }),
                Node::new()
                    .test_id("item-reports")
                    .with(glide::glide_target_mod("reports", Prop::Static(false)))
                    .child(Text("Reports")),
            )))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let scope = find_by_test_id(surface.store(), "glide-scope").expect("scope");
    let active_ind = find_by_test_id(surface.store(), "active-ind").expect("active indicator");
    let hover_ind = find_by_test_id(surface.store(), "hover-ind").expect("hover indicator");
    let item_inbox = find_by_test_id(surface.store(), "item-inbox").expect("inbox target");
    let item_projects = find_by_test_id(surface.store(), "item-projects").expect("projects target");
    let item_c1 = find_by_test_id(surface.store(), "item-c1").expect("c1");
    let item_reports = find_by_test_id(surface.store(), "item-reports").expect("reports target");

    assert!(surface.store().row::<Responsive>(scope).is_anchor_scope_all());
    assert_eq!(
        surface.store().row::<Responsive>(item_inbox).anchor_name(),
        glide_anchor_name("inbox")
    );
    assert_eq!(
        surface.store().row::<Responsive>(item_reports).anchor_name(),
        glide_anchor_name("reports")
    );
    assert_eq!(
        surface.store().row::<Responsive>(active_ind).anchor_target(),
        glide_anchor_name("inbox")
    );
    assert!((surface.store().row::<Visual>(active_ind).opacity() - 1.0).abs() < 1e-3);
    assert!(surface.store().row::<Visual>(hover_ind).opacity().abs() < 1e-3);

    // Hovering "projects" with mouse shows hover indicator anchored to "projects".
    dispatch_pointer(
        &mut surface,
        item_projects,
        InteractionEvent::PointerEnter,
        10.0,
        50.0,
        NV_POINTER_TYPE_MOUSE,
        16_000,
    );
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert_eq!(
        surface.store().row::<Responsive>(hover_ind).anchor_target(),
        glide_anchor_name("projects")
    );
    assert!((surface.store().row::<Visual>(hover_ind).opacity() - 1.0).abs() < 1e-3);

    // Hybrid mouse -> touch contact clears pre-existing mouse hover so no sticky pill remains.
    dispatch_pointer(
        &mut surface,
        item_reports,
        InteractionEvent::PointerEnter,
        10.0,
        90.0,
        NV_POINTER_TYPE_TOUCH,
        32_000,
    );
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert!(surface.store().row::<Visual>(hover_ind).opacity().abs() < 1e-3);

    // Hover "child-1", then unmount BOTH child-1 and child-2 in one cleanup pass -> hover hides
    // and clears its anchor (zero ghost at dead anchor even when child-2 unmounts after child-1!).
    dispatch_pointer(
        &mut surface,
        item_c1,
        InteractionEvent::PointerEnter,
        10.0,
        70.0,
        NV_POINTER_TYPE_MOUSE,
        48_000,
    );
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert_eq!(
        surface.store().row::<Responsive>(hover_ind).anchor_target(),
        glide_anchor_name("child-1")
    );

    surface.in_root_scope(|| show_extra_cell.get().expect("show_extra").set(false));
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    assert!(surface.store().row::<Visual>(hover_ind).opacity().abs() < 1e-3);
    assert!(
        surface
            .store()
            .row::<Responsive>(hover_ind)
            .anchor_target()
            .is_empty(),
        "unmounted hover anchor must clear cleanly so no ghost points to dead node"
    );

    // Switching active signal retargets the active indicator cleanly.
    surface.in_root_scope(|| active_cell.get().expect("active").set(Some("reports".to_owned())));
    surface.commit_to(FrameId(6), &mut headless).unwrap();
    assert_eq!(
        surface.store().row::<Responsive>(active_ind).anchor_target(),
        glide_anchor_name("reports")
    );

    // Active target unmount -> hide, then remount while `active` stays unchanged -> wakes up!
    surface.in_root_scope(|| show_extra_cell.get().expect("show_extra").set(true));
    surface.in_root_scope(|| active_cell.get().expect("active").set(Some("child-1".to_owned())));
    surface.commit_to(FrameId(7), &mut headless).unwrap();
    assert_eq!(
        surface.store().row::<Responsive>(active_ind).anchor_target(),
        glide_anchor_name("child-1")
    );
    assert!((surface.store().row::<Visual>(active_ind).opacity() - 1.0).abs() < 1e-3);

    surface.in_root_scope(|| show_extra_cell.get().expect("show_extra").set(false));
    surface.commit_to(FrameId(8), &mut headless).unwrap();
    assert!(surface.store().row::<Visual>(active_ind).opacity().abs() < 1e-3);

    surface.in_root_scope(|| show_extra_cell.get().expect("show_extra").set(true));
    surface.commit_to(FrameId(9), &mut headless).unwrap();
    assert_eq!(
        surface.store().row::<Responsive>(active_ind).anchor_target(),
        glide_anchor_name("child-1")
    );
    assert!(
        (surface.store().row::<Visual>(active_ind).opacity() - 1.0).abs() < 1e-3,
        "remounting an active target while `active` is unchanged must wake the indicator back up"
    );
}
