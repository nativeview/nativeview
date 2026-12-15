use core::task::Waker;
use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_reactive::{spawn_in_scope, ScopeId};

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
