//! Lifecycle tests for `SplashHandoff` (`feature = "view"`):
//! - Instant shared-element handoff: `prevent_auto_hide` -> `splash_view(metrics)` -> `hide(Instant)`
//!   once post-mount -> swap to `content_view()` on `ready = true` without calling `hide` again.
//! - Fade handoff (`SplashHandoff::fade`): holds OS splash while `!ready`, then mounts
//!   `content_view()` and calls `hide(Fade(duration_ms))` once post-mount.
//! - Ready-already-true on frame 0 for both `SplashHandoff::new` and `SplashHandoff::fade`.
//! - Idempotent hide when `ready` toggles multiple times.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_reactive::Signal;
use nativeview_splash::{
    provide_splash_backend, MemorySplash, SplashBackend, SplashExit, SplashHandoff, SplashMetrics,
    SplashState,
};
use nativeview_tables::tables::{register_core_tables, TextContent};
use nativeview_view::{Node, ReactiveSurface, Text};

fn surface_texts(surface: &ReactiveSurface) -> Vec<String> {
    surface
        .store()
        .live_nodes()
        .filter_map(|id| surface.store().try_row::<TextContent>(id).map(|t| t.text().to_owned()))
        .collect()
}

#[test]
fn instant_shared_element_handoff_lifecycle() {
    register_core_tables();
    let expected_metrics = SplashMetrics {
        visible: true,
        has_icon_rect: true,
        icon_x: 135.0,
        icon_y: 340.0,
        icon_width: 120.0,
        icon_height: 120.0,
        viewport_width: 390.0,
        viewport_height: 844.0,
    };
    let mem = Arc::new(MemorySplash::with_metrics(expected_metrics));
    let mem_mount = Arc::clone(&mem);
    let ready_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let ready_out = Rc::clone(&ready_slot);
    let seen_metrics: Rc<Cell<Option<SplashMetrics>>> = Rc::new(Cell::new(None));
    let seen_metrics_cb = Rc::clone(&seen_metrics);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_splash_backend(Arc::clone(&mem_mount));
        let ready = Signal::new(false);
        ready_out.set(Some(ready));
        let metrics_cell = Rc::clone(&seen_metrics_cb);

        SplashHandoff::new(
            ready,
            move |metrics| {
                metrics_cell.set(Some(metrics));
                Node::new().children(Text("InAppSplash"))
            },
            || Node::new().children(Text("MainContent")),
        )
    });

    // Frame 1: `prevent_auto_hide` called, `splash_view(metrics)` mounted with live OS metrics,
    // and OS splash dropped once via `Instant` post-mount.
    surface.reconcile(FrameId(1));
    assert!(mem.auto_hide_prevented());
    assert_eq!(mem.prevent_auto_hide_calls(), 1);
    assert_eq!(seen_metrics.get(), Some(expected_metrics));
    assert_eq!(surface_texts(&surface), vec!["InAppSplash"]);
    assert_eq!(mem.state(), Ok(SplashState::Hidden));
    assert_eq!(mem.hide_calls(), 1);
    assert_eq!(mem.last_exit(), Some(SplashExit::instant()));

    // Frame 2: `ready -> true` swaps `splash_view` out and mounts `content_view` without calling
    // `hide` a second time.
    {
        let _enter = surface.runtime().enter();
        ready_slot.get().unwrap().set(true);
    }
    surface.reconcile(FrameId(2));
    assert_eq!(surface_texts(&surface), vec!["MainContent"]);
    assert_eq!(mem.hide_calls(), 1);

    // Toggling `ready` back and forth must remain strictly idempotent on `hide()`.
    {
        let _enter = surface.runtime().enter();
        ready_slot.get().unwrap().set(false);
    }
    surface.reconcile(FrameId(3));
    assert_eq!(surface_texts(&surface), vec!["InAppSplash"]);
    assert_eq!(mem.hide_calls(), 1);

    {
        let _enter = surface.runtime().enter();
        ready_slot.get().unwrap().set(true);
    }
    surface.reconcile(FrameId(4));
    assert_eq!(surface_texts(&surface), vec!["MainContent"]);
    assert_eq!(mem.hide_calls(), 1);
}

#[test]
fn fade_handoff_holds_native_splash_until_ready() {
    register_core_tables();
    let mem = Arc::new(MemorySplash::new().with_deferred_settling(true));
    let mem_mount = Arc::clone(&mem);
    let ready_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let ready_out = Rc::clone(&ready_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_splash_backend(Arc::clone(&mem_mount));
        let ready = Signal::new(false);
        ready_out.set(Some(ready));

        SplashHandoff::fade(ready, 240, || Node::new().children(Text("AppHome")))
    });

    // Frame 1 (`ready == false`): native OS splash remains visible; content not mounted yet.
    surface.reconcile(FrameId(1));
    assert!(mem.auto_hide_prevented());
    assert_eq!(mem.state(), Ok(SplashState::Visible));
    assert_eq!(mem.hide_calls(), 0);
    assert!(surface_texts(&surface).is_empty());

    // Frame 2 (`ready == true`): content mounts and triggers `hide(Fade(240))` post-mount.
    {
        let _enter = surface.runtime().enter();
        ready_slot.get().unwrap().set(true);
    }
    surface.reconcile(FrameId(2));
    assert_eq!(surface_texts(&surface), vec!["AppHome"]);
    assert_eq!(mem.hide_calls(), 1);
    assert_eq!(mem.last_exit(), Some(SplashExit::fade(240)));
    assert_eq!(mem.state(), Ok(SplashState::Hiding));
    assert!(mem.finish_hide());
    assert_eq!(mem.state(), Ok(SplashState::Hidden));
}

#[test]
fn ready_already_true_on_frame_zero_for_both_modes() {
    register_core_tables();

    // Custom splash mode with `ready == true` on frame 0 mounts content directly and hides once.
    let mem_instant = Arc::new(MemorySplash::new());
    let mem_instant_mount = Arc::clone(&mem_instant);
    let splash_renders = Rc::new(Cell::new(0u32));
    let splash_renders_cb = Rc::clone(&splash_renders);

    let mut surface_a = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_splash_backend(Arc::clone(&mem_instant_mount));
        let ready = Signal::new(true);
        let renders = Rc::clone(&splash_renders_cb);

        SplashHandoff::new(
            ready,
            move |_metrics| {
                renders.set(renders.get() + 1);
                Node::new().children(Text("SkippedSplash"))
            },
            || Node::new().children(Text("ImmediateContent")),
        )
    });
    surface_a.reconcile(FrameId(1));
    assert_eq!(splash_renders.get(), 0);
    assert_eq!(surface_texts(&surface_a), vec!["ImmediateContent"]);
    assert_eq!(mem_instant.hide_calls(), 1);
    assert_eq!(mem_instant.last_exit(), Some(SplashExit::instant()));
    assert_eq!(mem_instant.state(), Ok(SplashState::Hidden));

    // Fade mode with `ready == true` (including static `true`) mounts content and fades once.
    let mem_fade = Arc::new(MemorySplash::new());
    let mem_fade_mount = Arc::clone(&mem_fade);
    let mut surface_b = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_splash_backend(Arc::clone(&mem_fade_mount));
        SplashHandoff::fade(true, 180, || Node::new().children(Text("StaticReady")))
            .prevent_auto_hide(false)
    });
    surface_b.reconcile(FrameId(1));
    assert!(!mem_fade.auto_hide_prevented());
    assert_eq!(surface_texts(&surface_b), vec!["StaticReady"]);
    assert_eq!(mem_fade.hide_calls(), 1);
    assert_eq!(mem_fade.last_exit(), Some(SplashExit::fade(180)));
    assert_eq!(mem_fade.state(), Ok(SplashState::Hidden));
}
