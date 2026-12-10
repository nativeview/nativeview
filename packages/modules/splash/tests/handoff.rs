//! Lifecycle tests for `SplashHandoff` (`feature = "view"`):
//! - Post-paint dismissal: `reconcile(FrameId(1))` mounts the view and requests
//!   `TickDemand::NextFrame` WITHOUT calling `hide()` mid-reconcile; `surface.tick(now_ms)` after
//!   Frame 1 paints invokes `hide(exit)` once and drops demand back to `TickDemand::Idle`.
//! - Direct-FFI resolution: `SplashHandoff` and `use_splash()` automatically resolve a bound
//!   `NV_MOD_SPLASH_SERVICE_ID` host via `ReactiveRuntimeApp::bind_direct_host_sync` with zero
//!   manual `provide_splash_backend` call.
//! - Fade handoff (`SplashHandoff::fade`): holds OS splash while `!ready`, then mounts
//!   `content_view()` and calls `hide(Fade(duration_ms))` post-paint.
//! - Ready-already-true on frame 0 for both modes, and strict idempotency on `ready` toggles.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{
    FrameId, InterfaceId, NvDirectHostEnv, OwnedHostOps, SurfaceId, SurfaceToken,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::RuntimeApp;
use nativeview_reactive::Signal;
use nativeview_splash::{
    box_splash_host_ops, provide_splash_backend, MemorySplash, NvModSplashHostOps, SplashBackend,
    SplashExit, SplashHandoff, SplashMetrics, SplashState,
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

struct TestDirectHost {
    ops: OwnedHostOps<NvModSplashHostOps>,
}

unsafe extern "C" fn test_get_host_ops(
    env_ctx: *mut core::ffi::c_void,
    interface_id: InterfaceId,
    schema_hash: u64,
    expected_size: usize,
) -> *const core::ffi::c_void {
    if env_ctx.is_null() {
        return core::ptr::null();
    }
    let host = unsafe { &*(env_ctx as *const TestDirectHost) };
    let ops = host.ops.as_ref();
    if interface_id == ops.interface_id
        && schema_hash == ops.schema_hash
        && expected_size <= ops.struct_size as usize
    {
        return (ops as *const NvModSplashHostOps).cast();
    }
    core::ptr::null()
}

#[test]
fn instant_shared_element_handoff_dismisses_post_paint_not_mid_reconcile() {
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

    // Frame 1 reconcile: `prevent_auto_hide` runs, `splash_view(metrics)` mounts, and `hide()` is
    // NOT called yet (still Visible before Frame 1 layout & paint); NextFrame tick is requested.
    surface.reconcile(FrameId(1));
    assert!(mem.auto_hide_prevented());
    assert_eq!(mem.prevent_auto_hide_calls(), 1);
    assert_eq!(seen_metrics.get(), Some(expected_metrics));
    assert_eq!(surface_texts(&surface), vec!["InAppSplash"]);
    assert_eq!(mem.state(), Ok(SplashState::Visible));
    assert_eq!(mem.hide_calls(), 0);
    assert_eq!(surface.tick_demand(0), TickDemand::NextFrame);

    // Post-Frame-1 tick (after Frame 1 painted): fires `hide(Instant)` once and returns to Idle.
    assert!(surface.tick(16));
    assert_eq!(mem.state(), Ok(SplashState::Hidden));
    assert_eq!(mem.hide_calls(), 1);
    assert_eq!(mem.last_exit(), Some(SplashExit::instant()));
    assert_eq!(surface.tick_demand(16), TickDemand::Idle);
    assert!(!surface.tick(32));

    // Frame 2: `ready -> true` swaps `splash_view` out and mounts `content_view` without calling
    // `hide` a second time or requesting another tick.
    {
        let _enter = surface.runtime().enter();
        ready_slot.get().unwrap().set(true);
    }
    surface.reconcile(FrameId(2));
    assert_eq!(surface_texts(&surface), vec!["MainContent"]);
    assert_eq!(surface.tick_demand(32), TickDemand::Idle);
    assert_eq!(mem.hide_calls(), 1);

    // Toggling `ready` back and forth remains strictly idempotent on `hide()`.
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
fn fade_handoff_holds_native_splash_until_ready_then_hides_post_paint() {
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

    // Frame 1 (`ready == false`): native OS splash remains visible; no tick requested.
    surface.reconcile(FrameId(1));
    assert!(mem.auto_hide_prevented());
    assert_eq!(mem.state(), Ok(SplashState::Visible));
    assert_eq!(mem.hide_calls(), 0);
    assert_eq!(surface.tick_demand(0), TickDemand::Idle);
    assert!(surface_texts(&surface).is_empty());

    // Frame 2 (`ready == true`): content mounts; `hide(Fade(240))` deferred to post-paint tick.
    {
        let _enter = surface.runtime().enter();
        ready_slot.get().unwrap().set(true);
    }
    surface.reconcile(FrameId(2));
    assert_eq!(surface_texts(&surface), vec!["AppHome"]);
    assert_eq!(mem.hide_calls(), 0);
    assert_eq!(surface.tick_demand(16), TickDemand::NextFrame);

    assert!(surface.tick(32));
    assert_eq!(mem.hide_calls(), 1);
    assert_eq!(mem.last_exit(), Some(SplashExit::fade(240)));
    assert_eq!(mem.state(), Ok(SplashState::Hiding));
    assert_eq!(surface.tick_demand(32), TickDemand::Idle);
    assert!(mem.finish_hide());
    assert_eq!(mem.state(), Ok(SplashState::Hidden));
}

#[test]
fn ready_already_true_on_frame_zero_for_both_modes() {
    register_core_tables();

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
    assert_eq!(mem_instant.hide_calls(), 0);
    assert!(surface_a.tick(16));
    assert_eq!(mem_instant.hide_calls(), 1);
    assert_eq!(mem_instant.last_exit(), Some(SplashExit::instant()));
}

#[test]
fn splash_handoff_resolves_direct_ffi_host_without_manual_context_provider() {
    register_core_tables();
    let expected_metrics = SplashMetrics {
        visible: true,
        has_icon_rect: true,
        icon_x: 100.0,
        icon_y: 200.0,
        icon_width: 120.0,
        icon_height: 120.0,
        viewport_width: 320.0,
        viewport_height: 520.0,
    };
    let mem = Arc::new(MemorySplash::with_metrics(expected_metrics));
    let host = Box::new(TestDirectHost {
        ops: box_splash_host_ops(Arc::clone(&mem)),
    });
    let seen_metrics: Rc<Cell<Option<SplashMetrics>>> = Rc::new(Cell::new(None));
    let seen_metrics_cb = Rc::clone(&seen_metrics);

    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let ready = Signal::new(false);
        let metrics_cell = Rc::clone(&seen_metrics_cb);
        SplashHandoff::new(
            ready,
            move |metrics| {
                metrics_cell.set(Some(metrics));
                Node::new().children(Text("DirectFfiSplash"))
            },
            || Node::new().children(Text("DirectFfiContent")),
        )
    });

    let env = NvDirectHostEnv {
        abi_version: nativeview_abi::NV_DIRECT_ABI_VERSION,
        struct_size: core::mem::size_of::<NvDirectHostEnv>() as u32,
        surface: SurfaceToken::new(SurfaceId::ROOT, 1),
        env_ctx: (&*host as *const TestDirectHost).cast_mut().cast(),
        get_host_ops: Some(test_get_host_ops),
        alloc_async_slot: None,
        cancel_async_slot: None,
        async_done: None,
        wake: None,
    };
    app.bind_direct_host_sync(Some(env));

    let _ = app.render_frame(FrameId(1));
    assert!(mem.auto_hide_prevented());
    assert_eq!(seen_metrics.get(), Some(expected_metrics));
    assert_eq!(mem.hide_calls(), 0);
    assert_eq!(app.tick_demand(0), TickDemand::NextFrame);

    assert!(app.tick(16));
    assert_eq!(mem.hide_calls(), 1);
    assert_eq!(mem.state(), Ok(SplashState::Hidden));
    assert_eq!(app.tick_demand(16), TickDemand::Idle);

    app.bind_direct_host_sync(None);
}
