//! Headless integration tests for [`super`] (`toast`).

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, PointerEventInput, SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer};
use nativeview_view::{AnyView, ReactiveSurface, Text};

use super::*;

#[test]
fn toast_controller_caps_queue_ticks_duration_and_respects_paused() {
    let rt = nativeview_reactive::ReactiveRuntime::new();
    rt.run(|| {
        let ctrl = ToastController::new(2);
        let a = ctrl.push("One", None, ToastPriority::Polite, Some(500));
        let b = ctrl.push(
            "Two",
            Some("details".into()),
            ToastPriority::Assertive,
            Some(1_000),
        );
        let c = ctrl.push("Three", None, ToastPriority::Polite, None);
        let items = ctrl.items();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, b);
        assert_eq!(items[1].id, c);
        assert!(!ctrl.dismiss(a));

        // Paused: tick does not advance elapsed_ms or expire items.
        ctrl.set_paused(true);
        assert!(ctrl.is_paused());
        assert!(ctrl.tick(2_000).is_empty());
        assert_eq!(ctrl.len(), 2);
        assert_eq!(ctrl.items()[0].elapsed_ms, 0);

        // Resumed: tick expires `b` at 1_000ms while sticky `c` stays.
        ctrl.set_paused(false);
        assert_eq!(ctrl.tick(600), Vec::<u64>::new());
        assert_eq!(ctrl.tick(400), vec![b]);
        assert_eq!(ctrl.len(), 1);
        assert_eq!(ctrl.items()[0].id, c);

        assert!(ctrl.dismiss(c));
        assert!(ctrl.is_empty());
    });
}

#[test]
fn toast_viewport_mounts_overlay_layer_pauses_on_hover_and_action_runs_and_dismisses() {
    let ctrl_slot: Rc<Cell<Option<ToastController>>> = Rc::new(Cell::new(None));
    let ctrl_capture = Rc::clone(&ctrl_slot);
    let action_hits = Rc::new(Cell::new(0u32));
    let action_cb = Rc::clone(&action_hits);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let cap = Rc::clone(&ctrl_capture);
        let hits = Rc::clone(&action_cb);
        Provider::builder()
            .max_visible(3)
            .children(AnyView::new(nativeview_view::LazyChildren(move || {
                let ctrl = use_toast_controller().expect("provider installed");
                cap.set(Some(ctrl));
                let id = ctrl.push("Archived", None, ToastPriority::Polite, Some(1_000));
                Viewport::builder()
                    .test_id("tv")
                    .children(AnyView::new(
                        Root::builder()
                            .test_id("t-root")
                            .priority(ToastPriority::Polite)
                            .children(AnyView::new((
                                Title::builder()
                                    .children(AnyView::new(Text("Archived")))
                                    .build(),
                                Action::builder()
                                    .toast_id(id)
                                    .test_id("t-undo")
                                    .on_action(move |()| hits.set(hits.get() + 1))
                                    .children(AnyView::new(Text("Undo")))
                                    .build(),
                            )))
                            .build(),
                    ))
                    .build()
            })))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let tv = surface.store().get_by_test_id("tv").unwrap();
    let ov = surface
        .store()
        .try_row::<Overlay>(tv)
        .expect("viewport overlay row");
    assert_eq!(ov.layer(), OverlayLayer::Toast);
    assert!(
        ov.options()
            .contains(OverlayFlags::OPEN | OverlayFlags::MANUAL)
    );

    let ctrl = ctrl_slot.get().expect("captured controller");
    assert_eq!(surface.run_in_runtime(|| ctrl.len()), 1);
    assert!(!surface.run_in_runtime(|| ctrl.is_paused()));

    // Hover pauses auto-dismiss; focus on Action keeps it paused across PointerLeave until Blur.
    let undo = surface.store().get_by_test_id("t-undo").unwrap();
    let ptr = |ev: InteractionEvent, ts: u64| PointerEventInput {
        surface: SurfaceId::ROOT,
        node: tv,
        timestamp: TimestampUs(ts),
        event: ev,
        x: 10.0,
        y: 10.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: 0,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    };
    let mut batch = EventBatchBuf::new();
    batch.push_pointer(ptr(InteractionEvent::PointerEnter, 1));
    surface.dispatch_events(batch.as_validated());
    assert!(surface.run_in_runtime(|| ctrl.is_paused()));
    assert!(surface.run_in_runtime(|| ctrl.tick(5_000)).is_empty());

    // Keyboard focus inside Viewport keeps pause active even after pointer leaves.
    batch.clear();
    batch.push_focus(SurfaceId::ROOT, undo, TimestampUs(2));
    batch.push_pointer(ptr(InteractionEvent::PointerLeave, 3));
    surface.dispatch_events(batch.as_validated());
    assert!(surface.run_in_runtime(|| ctrl.is_paused()));

    // Blur resumes auto-dismiss.
    batch.clear();
    batch.push_blur(SurfaceId::ROOT, undo, TimestampUs(4));
    surface.dispatch_events(batch.as_validated());
    assert!(!surface.run_in_runtime(|| ctrl.is_paused()));

    // Pressing Action invokes on_action and dismisses the toast; empty queue clears OverlayFlags::OPEN.
    batch.clear();
    batch.push_press(SurfaceId::ROOT, undo, TimestampUs(5), 0.0, 0.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert_eq!(action_hits.get(), 1);
    assert!(surface.run_in_runtime(|| ctrl.is_empty()));
    let ov_after = surface
        .store()
        .try_row::<Overlay>(tv)
        .expect("viewport overlay row");
    assert!(ov_after.options().contains(OverlayFlags::MANUAL));
    assert!(!ov_after.options().contains(OverlayFlags::OPEN));
}

#[test]
fn toast_viewport_unmount_while_hovered_resets_paused_to_false() {
    use nativeview_reactive::Signal;
    use nativeview_view::Show;

    let ctrl_slot: Rc<Cell<Option<ToastController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let show_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let show_cap = Rc::clone(&show_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let cap = Rc::clone(&ctrl_cap);
        let sc = Rc::clone(&show_cap);
        let mounted = Signal::new(true);
        sc.set(Some(mounted));
        Provider::builder()
            .max_visible(3)
            .children(AnyView::new(nativeview_view::LazyChildren(move || {
                let ctrl = use_toast_controller().expect("provider installed");
                cap.set(Some(ctrl));
                let _ = ctrl.push("Hover me", None, ToastPriority::Polite, Some(1_000));
                Show::new(mounted, move || {
                    Viewport::builder()
                        .test_id("tv-unmount")
                        .children(AnyView::new(Text("toast")))
                        .build()
                })
            })))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let ctrl = ctrl_slot.get().expect("ctrl");
    let mounted = show_slot.get().expect("mounted");
    let tv = surface.store().get_by_test_id("tv-unmount").unwrap();

    let mut batch = EventBatchBuf::new();
    batch.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: tv,
        timestamp: TimestampUs(1),
        event: InteractionEvent::PointerEnter,
        x: 4.0,
        y: 4.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: 0,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    surface.dispatch_events(batch.as_validated());
    assert!(surface.run_in_runtime(|| ctrl.is_paused()));

    // Unmounting Viewport while hovered MUST reset paused to false so future toasts still expire.
    surface.run_in_runtime(|| mounted.set(false));
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert!(!surface.run_in_runtime(|| ctrl.is_paused()));
    let expired = surface.run_in_runtime(|| ctrl.tick(1_500));
    assert_eq!(expired.len(), 1);
}

#[test]
fn keyed_toasts_update_in_place_reset_timer_and_dismiss_by_key() {
    let mut q = ToastQueue::<&'static str>::new(3);
    let id_first = q.push_keyed_record(
        Some("deploy".into()),
        "Deploying...",
        None,
        ToastPriority::Polite,
        None,
        "loading",
    );
    let id_other = q.push_record(
        "Saved draft",
        None,
        ToastPriority::Polite,
        Some(2_000),
        "info",
    );
    assert_eq!(q.len(), 2);

    // Upserting the same key updates in-place, preserving numeric ID and slot position.
    let id_updated = q.push_keyed_record(
        Some("deploy".into()),
        "Deployed v2.4",
        Some("Live in 4 regions".into()),
        ToastPriority::Polite,
        Some(800),
        "success",
    );
    assert_eq!(id_updated, id_first);
    assert_eq!(q.len(), 2);
    assert_eq!(q.items()[0].id, id_first);
    assert_eq!(q.items()[0].title, "Deployed v2.4");
    assert_eq!(q.items()[0].meta, "success");
    assert_eq!(q.items()[1].id, id_other);

    // Partial tick then update_by_key resets elapsed_ms back to 0.
    assert!(q.tick(500).is_empty());
    assert_eq!(q.items()[0].elapsed_ms, 500);
    assert_eq!(
        q.update_by_key(
            "deploy",
            "Rollback complete",
            None,
            ToastPriority::Assertive,
            Some(800),
            "warn"
        ),
        Some(id_first)
    );
    assert_eq!(q.items()[0].elapsed_ms, 0);
    assert!(q.tick(500).is_empty());
    assert!(q.dismiss_by_key("deploy"));
    assert!(!q.dismiss_by_key("deploy"));
    assert_eq!(q.len(), 1);
}

#[test]
fn dismissing_focused_toast_releases_focus_pause_so_remaining_toast_auto_dismisses() {
    let ctrl_slot: Rc<Cell<Option<ToastController<()>>>> = Rc::new(Cell::new(None));
    let cap = Rc::clone(&ctrl_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let cap = Rc::clone(&cap);
        Provider::builder()
            .max_visible(4)
            .children(AnyView::new(nativeview_view::LazyChildren(move || {
                let ctrl = use_toast_controller().expect("provider installed");
                cap.set(Some(ctrl));
                ctrl.push("First", None, ToastPriority::Polite, Some(1_000));
                ctrl.push("Second", None, ToastPriority::Polite, Some(1_000));
                let list = nativeview_view::For::new(
                    nativeview_view::Prop::Derived(Box::new(move || ctrl.items())),
                    |it| it.id,
                    move |row| {
                        let id = row.peek().id;
                        let tid = format!("t-item-{id}");
                        let close_tid = format!("t-close-{id}");
                        Root::builder()
                            .test_id(tid)
                            .children(AnyView::new(
                                Close::builder()
                                    .toast_id(id)
                                    .test_id(close_tid)
                                    .children(AnyView::new(Text("×")))
                                    .build(),
                            ))
                            .build()
                    },
                );
                Viewport::builder()
                    .test_id("toast-vp-focus")
                    .children(AnyView::new(list))
                    .build()
            })))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let ctrl = ctrl_slot.get().unwrap();
    let first_id = surface.run_in_runtime(|| ctrl.items()[0].id);

    // Focus the first toast's close button -> viewport pauses auto-dismiss.
    let close_btn = surface
        .store()
        .get_by_test_id(&format!("t-close-{first_id}"))
        .unwrap();
    let mut batch = EventBatchBuf::new();
    batch.push_focus(SurfaceId::ROOT, close_btn, TimestampUs(10));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert!(surface.run_in_runtime(|| ctrl.is_paused()));

    // Dismiss the focused toast while it still holds focus (without a preceding Blur event).
    surface.run_in_runtime(|| assert!(ctrl.dismiss(first_id)));
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert!(
        !surface.run_in_runtime(|| ctrl.is_paused()),
        "unmounting a focused toast must release its focus-pause refcount"
    );
    let expired = surface.run_in_runtime(|| ctrl.tick(1_200));
    assert_eq!(
        expired.len(),
        1,
        "remaining toast must auto-dismiss once focus pause releases"
    );
}

#[test]
fn island_toast_reduced_motion_settles_drag_y_on_sub_threshold_and_cancel() {
    use super::island::{IslandToastPhysics, resolve_island_geometry};
    use nativeview_abi::{DisplayCutout, SafeAreaInsets};

    let geo = resolve_island_geometry(
        DisplayCutout::default(),
        SafeAreaInsets::ZERO,
        390.0,
        320.0,
        64.0,
    );
    let mut phys = IslandToastPhysics::new();
    phys.set_reduced_motion(true);
    phys.present(1, geo, false);
    let rest_y = phys.frame().y;

    phys.begin_drag(0.0, 0);
    phys.update_drag(-12.0, -12.0, 200);
    assert!(phys.frame().y < rest_y - 6.0, "drag must displace y");
    assert!(!phys.end_drag(), "sub-threshold drag must not dismiss");
    assert!(
        (phys.frame().y - rest_y).abs() < 1e-4,
        "reduced-motion sub-threshold drag must settle drag_y to 0 (got {} vs rest {})",
        phys.frame().y,
        rest_y
    );
    assert!(
        !phys.is_animating(),
        "reduced-motion snap-back must not keep animating"
    );

    phys.begin_drag(0.0, 300);
    phys.update_drag(-80.0, -80.0, 360);
    assert!(phys.frame().y < rest_y - 40.0, "large drag must displace y");
    phys.cancel_drag(true);
    assert!(
        (phys.frame().y - rest_y).abs() < 1e-4,
        "reduced-motion cancel_drag must settle drag_y to 0 (got {} vs rest {})",
        phys.frame().y,
        rest_y
    );
    assert!(
        !phys.is_animating(),
        "reduced-motion cancel_drag must not keep animating"
    );
}
