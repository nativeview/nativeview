use core::task::Waker;
use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_reactive::{ScopeId, spawn_in_scope};

use crate::surface::ReactiveSurface;

#[test]
fn commit_to_warns_once_when_tasks_queued_without_poll_work() {
    let ran = Rc::new(Cell::new(false));
    let ran_task = Rc::clone(&ran);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ran_inner = Rc::clone(&ran_task);
        let _ = spawn_in_scope(ScopeId::ROOT, async move {
            ran_inner.set(true);
        });
    });

    let mut backend = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("frame 1 commit");

    assert!(surface.has_ready_tasks());
    assert!(surface.has_unpolled_work_warning_emitted());
    assert_eq!(surface.unpolled_work_warning_count, 1);
    assert!(!ran.get(), "task should still be unpolled");

    // Subsequent commits must not re-emit the warning on every frame.
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("frame 2 commit");
    surface
        .commit_to(FrameId(3), &mut backend)
        .expect("frame 3 commit");

    assert!(surface.has_unpolled_work_warning_emitted());
    assert_eq!(surface.unpolled_work_warning_count, 1);
}

#[test]
fn poll_work_before_commit_suppresses_unpolled_work_warning() {
    let ran = Rc::new(Cell::new(false));
    let ran_task = Rc::clone(&ran);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ran_inner = Rc::clone(&ran_task);
        let _ = spawn_in_scope(ScopeId::ROOT, async move {
            ran_inner.set(true);
        });
    });

    let waker = Waker::noop();
    let _ = surface.poll_work(waker);

    let mut backend = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("frame 1 commit");

    assert!(surface.has_ready_tasks());
    assert!(!surface.has_unpolled_work_warning_emitted());
    assert_eq!(surface.unpolled_work_warning_count, 0);

    // Polling now drains the queued task.
    let _ = surface.poll_work(waker);
    assert!(ran.get());
    assert!(!surface.has_ready_tasks());
    assert!(!surface.has_unpolled_work_warning_emitted());
}

#[test]
fn poll_work_after_clean_commit_suppresses_warning_for_later_tasks() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || ());
    let mut backend = HeadlessBackend::new();

    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("frame 1 commit");
    assert!(!surface.has_ready_tasks());
    assert!(!surface.has_unpolled_work_warning_emitted());
    assert_eq!(surface.unpolled_work_warning_count, 0);

    // Host begins driving poll_work, then a task is spawned before Frame 2.
    let waker = Waker::noop();
    let _ = surface.poll_work(waker);

    let ran = Rc::new(Cell::new(false));
    let ran_task = Rc::clone(&ran);
    surface.in_root_scope(|| {
        let _ = spawn_in_scope(ScopeId::ROOT, async move {
            ran_task.set(true);
        });
    });
    assert!(surface.has_ready_tasks());

    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("frame 2 commit");
    assert!(!surface.has_unpolled_work_warning_emitted());
    assert_eq!(surface.unpolled_work_warning_count, 0);

    let _ = surface.poll_work(waker);
    assert!(ran.get());
    assert!(!surface.has_ready_tasks());
}

#[test]
fn commit_to_with_no_queued_tasks_does_not_warn() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || ());
    let mut backend = HeadlessBackend::new();

    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("frame 1 commit");
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("frame 2 commit");

    assert!(!surface.has_ready_tasks());
    assert!(!surface.has_unpolled_work_warning_emitted());
    assert_eq!(surface.unpolled_work_warning_count, 0);
}

#[test]
fn commit_to_clears_and_restores_host_text_measurer_across_backends() {
    struct NoMeasurerBackend;
    impl nativeview_engine::StoreBackend for NoMeasurerBackend {
        fn name(&self) -> &'static str {
            "no-measurer"
        }
        fn set_viewport(&mut self, _: SurfaceId, _: nativeview_engine::Viewport) {}
        fn commit(
            &mut self,
            _: &nativeview_store::NodeStore,
            _: &nativeview_store::ChangeSet,
        ) -> Result<nativeview_engine::BackendApplyStats, nativeview_engine::BackendError> {
            Ok(nativeview_engine::BackendApplyStats::default())
        }
        fn reset(&mut self) {}
    }

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || ());
    let mut with_meas = HeadlessBackend::new();
    let mut without_meas = NoMeasurerBackend;

    // Some: HeadlessBackend publishes its HostTextMeasurer into ScopeId::ROOT.
    surface
        .commit_to(FrameId(1), &mut with_meas)
        .expect("frame 1");
    let first = surface.in_root_scope(|| {
        nativeview_reactive::try_use_context::<Option<nativeview_engine::HostTextMeasurer>>()
            .flatten()
    });
    assert!(
        first.is_some(),
        "expected HostTextMeasurer after HeadlessBackend commit"
    );

    // None: switching to a backend without a measurer clears the stale root context.
    surface
        .commit_to(FrameId(2), &mut without_meas)
        .expect("frame 2");
    let cleared = surface.in_root_scope(|| {
        nativeview_reactive::try_use_context::<Option<nativeview_engine::HostTextMeasurer>>()
            .flatten()
    });
    assert!(
        cleared.is_none(),
        "expected stale HostTextMeasurer cleared on None backend"
    );

    // Some again: switching back restores the measurer.
    surface
        .commit_to(FrameId(3), &mut with_meas)
        .expect("frame 3");
    let restored = surface.in_root_scope(|| {
        nativeview_reactive::try_use_context::<Option<nativeview_engine::HostTextMeasurer>>()
            .flatten()
    });
    assert!(
        restored.is_some(),
        "expected HostTextMeasurer restored after switching back"
    );
}
