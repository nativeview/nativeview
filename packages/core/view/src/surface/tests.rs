use core::task::Waker;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_reactive::{ScopeId, Signal, create_effect, spawn_in_scope, throw_ui_error};

use crate::surface::{ReactiveSurface, set_surface_warning_sink};

thread_local! {
    static SAID: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// What was said since the last time.
fn said() -> Vec<String> {
    SAID.take()
}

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

/// Somebody has to know of it: all that can be seen is a part of the screen that does not follow any more.
#[test]
fn an_effect_without_an_end_is_reported_once_and_stops_nothing_else() {
    set_surface_warning_sink(|message| SAID.with_borrow_mut(|said| said.push(message.to_string())));
    let made = Rc::new(Cell::new(None));
    let line = Rc::new(Cell::new(0));
    let (make, at) = (Rc::clone(&made), Rc::clone(&line));
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let (is_on, first, count) = (Signal::new(false), Signal::new(0_u32), Signal::new(0_u32));
        create_effect(move || if is_on.get() { count.set(count.get() + 1) });
        at.set(line!() - 1);
        // Something else that has a long way to go.
        let last = (0..40).fold(first, |from, _| {
            let to = Signal::new(0_u32);
            create_effect(move || to.set(from.get()));
            to
        });
        make.set(Some((is_on, first, last)));
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1 commit");
    let (is_on, first, last) = made.get().expect("they are made");
    surface.runtime().run(|| first.set(3));
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2 commit");
    assert_eq!((surface.runtime().run(|| last.peek()), said()), (3, Vec::new()));

    surface.runtime().run(|| {
        is_on.set(true);
        first.set(4);
    });
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3 commit");
    assert_eq!(surface.runtime().run(|| last.peek()), 4);
    let said_now = said();
    assert_eq!(said_now.len(), 1, "{said_now:?}");
    if cfg!(debug_assertions) {
        assert!(said_now[0].contains(&format!("tests.rs:{}:", line.get())), "{said_now:?}");
    }
    surface.runtime().run(|| is_on.set(false));
    surface.commit_to(FrameId(4), &mut backend).expect("frame 4 commit");
    surface.runtime().run(|| is_on.set(true));
    surface.commit_to(FrameId(5), &mut backend).expect("frame 5 commit");
    assert_eq!(said(), Vec::<String>::new(), "once is enough");
}

#[test]
fn an_error_that_no_boundary_takes_is_reported() {
    set_surface_warning_sink(|message| SAID.with_borrow_mut(|said| said.push(message.to_string())));
    let made = Rc::new(Cell::new(None));
    let make = Rc::clone(&made);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let is_broken = Signal::new(false);
        create_effect(move || if is_broken.get() { throw_ui_error("no deals today") });
        make.set(Some(is_broken));
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1 commit");
    assert_eq!(said(), Vec::<String>::new());
    let is_broken = made.get().expect("it is made");
    surface.runtime().run(|| is_broken.set(true));
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2 commit");
    let said_now = said();
    assert_eq!(said_now.len(), 1, "{said_now:?}");
    assert!(said_now[0].contains("no deals today"), "{said_now:?}");
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3 commit");
    assert_eq!(said(), Vec::<String>::new());
}
