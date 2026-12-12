//! Headless integration tests for [`super`] (`toast`).

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, PointerEventInput, SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer};
use nativeview_tables::TestIdExt;
use nativeview_view::{AnyView, ReactiveSurface, Text};

use super::*;

#[test]
fn toast_controller_caps_queue_ticks_duration_and_respects_paused() {
    let rt = nativeview_reactive::ReactiveRuntime::new();
    rt.run(|| {
        let ctrl = ToastController::new(2);
        let a = ctrl.push("One", None, ToastPriority::Polite, Some(500));
        let b = ctrl.push("Two", Some("details".into()), ToastPriority::Assertive, Some(1_000));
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
                                Title::builder().children(AnyView::new(Text("Archived"))).build(),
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
    let ov = surface.store().try_row::<Overlay>(tv).expect("viewport overlay row");
    assert_eq!(ov.layer(), OverlayLayer::Popover);
    assert!(ov.options().contains(OverlayFlags::OPEN | OverlayFlags::MANUAL));

    let ctrl = ctrl_slot.get().expect("captured controller");
    assert_eq!(surface.run_in_runtime(|| ctrl.len()), 1);
    assert!(!surface.run_in_runtime(|| ctrl.is_paused()));

    // Hover pauses auto-dismiss; leave resumes.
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

    batch.clear();
    batch.push_pointer(ptr(InteractionEvent::PointerLeave, 2));
    surface.dispatch_events(batch.as_validated());
    assert!(!surface.run_in_runtime(|| ctrl.is_paused()));

    // Pressing Action invokes on_action and dismisses the toast.
    let undo = surface.store().get_by_test_id("t-undo").unwrap();
    batch.clear();
    batch.push_press(SurfaceId::ROOT, undo, TimestampUs(3), 0.0, 0.0);
    surface.dispatch_events(batch.as_validated());
    assert_eq!(action_hits.get(), 1);
    assert!(surface.run_in_runtime(|| ctrl.is_empty()));
}
