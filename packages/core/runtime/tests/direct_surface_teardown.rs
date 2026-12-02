//! Verifies that `DirectSurfaceBinding::deactivate_and_invalidate()` invokes registered
//! `surface_scoped = true` teardown callbacks strictly outside locks and only for the deactivated
//! surface.

use core::ffi::c_void;
use core::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nve_abi::{
    DirectHostRegistry, DirectOpsHeader, FrameId, InterfaceId, NveDirectHostEnv,
    NveDirectSurfaceTeardownFn, NveModStatus, OwnedHostOps, SurfaceId, SurfaceToken,
    ValidatedEvents, NVE_DIRECT_ABI_VERSION, NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED,
};
use nve_runtime::{AppFrame, DirectSurfaceBinding, RuntimeApp, RuntimeBuilder, WakeBridge};

#[repr(C)]
struct TestSurfaceScopedOps {
    header: DirectOpsHeader,
    host_ctx: *mut c_void,
    on_surface_teardown: Option<NveDirectSurfaceTeardownFn>,
}

struct SpyState {
    torn_down: Mutex<Vec<SurfaceToken>>,
    reentered_ok: AtomicBool,
}

unsafe extern "C" fn spy_teardown(host_ctx: *mut c_void, surface: SurfaceToken) {
    // SAFETY: `host_ctx` is a live `Box<Arc<SpyState>>` pinned by `OwnedHostOps`.
    let state = unsafe { &*host_ctx.cast::<Arc<SpyState>>() };
    // Proves teardown runs outside `DirectHostRegistry` locks (acquiring a write lock succeeds).
    let _ = DirectHostRegistry::global().unregister(
        InterfaceId(0x6EED_DEAD),
        0,
        core::ptr::null(),
    );
    state.reentered_ok.store(true, Ordering::Release);
    state
        .torn_down
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(surface);
}

unsafe fn drop_spy_ctx(ctx: *mut c_void) {
    // SAFETY: `ctx` was allocated via `Box::into_raw` and is dropped once.
    drop(unsafe { Box::from_raw(ctx.cast::<Arc<SpyState>>()) });
}

#[test]
fn deactivate_and_invalidate_invokes_teardown_once_outside_locks_only_for_that_surface() {
    let iface = InterfaceId(0x6EED_0001);
    let hash = 0x5150_CAFE_BABE_0001u64;
    let spy = Arc::new(SpyState {
        torn_down: Mutex::new(Vec::new()),
        reentered_ok: AtomicBool::new(false),
    });
    let ctx = Box::into_raw(Box::new(Arc::clone(&spy))).cast::<c_void>();
    let ops = TestSurfaceScopedOps {
        header: DirectOpsHeader {
            abi_version: NVE_DIRECT_ABI_VERSION,
            struct_size: size_of::<TestSurfaceScopedOps>() as u32,
            interface_id: iface,
            reserved: NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED,
            schema_hash: hash,
        },
        host_ctx: ctx,
        on_surface_teardown: Some(spy_teardown),
    };
    // SAFETY: `ops` starts with a valid `DirectOpsHeader` and `ctx` matches `drop_spy_ctx`.
    let owned = unsafe { OwnedHostOps::new(ops, iface, hash, ctx, drop_spy_ctx) };
    assert_eq!(owned.register_global(), NveModStatus::Ok);

    let tok_a = SurfaceToken::new(SurfaceId::from_raw_or_null(41), 1);
    let tok_b = SurfaceToken::new(SurfaceId::from_raw_or_null(42), 1);
    let (binding_a, _) = DirectSurfaceBinding::new(tok_a, Arc::new(WakeBridge::new()));
    let (binding_b, _) = DirectSurfaceBinding::new(tok_b, Arc::new(WakeBridge::new()));

    binding_a.deactivate_and_invalidate();
    // Second call + Drop must be idempotent and never fire twice.
    binding_a.deactivate_and_invalidate();
    drop(binding_a);

    let own_tokens = || -> Vec<SurfaceToken> {
        spy.torn_down
            .lock()
            .unwrap()
            .iter()
            .copied()
            .filter(|t| t.surface_id == tok_a.surface_id || t.surface_id == tok_b.surface_id)
            .collect()
    };
    assert_eq!(own_tokens(), vec![tok_a], "only surface A must be torn down");
    assert!(spy.reentered_ok.load(Ordering::Acquire));

    // Unrelated surface B is still active and has not received teardown until it is deactivated.
    drop(binding_b);
    assert_eq!(own_tokens(), vec![tok_a, tok_b]);
}

#[repr(C)]
struct PlainLinkingModelOps {
    header: DirectOpsHeader,
    host_ctx: *mut c_void,
}

struct CameraModelState {
    sessions: Mutex<Vec<(SurfaceToken, u32)>>,
    torn_down: Mutex<Vec<SurfaceToken>>,
}

unsafe extern "C" fn camera_model_teardown(host_ctx: *mut c_void, surface: SurfaceToken) {
    // SAFETY: `host_ctx` is a live `Box<Arc<CameraModelState>>` pinned by `OwnedHostOps`.
    let state = unsafe { &*host_ctx.cast::<Arc<CameraModelState>>() };
    state
        .torn_down
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(surface);
    state
        .sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|(owner, _)| *owner != surface);
}

unsafe fn drop_camera_model_ctx(ctx: *mut c_void) {
    // SAFETY: `ctx` was allocated via `Box::into_raw` and is dropped once.
    drop(unsafe { Box::from_raw(ctx.cast::<Arc<CameraModelState>>()) });
}

struct TokenCaptureApp {
    bound_tokens: Arc<Mutex<Vec<Option<SurfaceToken>>>>,
}

impl RuntimeApp for TokenCaptureApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        AppFrame::Clean
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }

    fn bind_direct_host(&mut self, env: Option<NveDirectHostEnv>) {
        self.bound_tokens
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(env.map(|e| e.surface));
    }
}

#[test]
fn attach_app_hot_reload_tears_down_surface_scoped_sessions_while_preserving_linking_queue() {
    let cam_iface = InterfaceId(0x6EED_0010);
    let cam_hash = 0x5150_CAFE_BABE_0010u64;
    let cam_state = Arc::new(CameraModelState {
        sessions: Mutex::new(Vec::new()),
        torn_down: Mutex::new(Vec::new()),
    });
    let cam_ctx = Box::into_raw(Box::new(Arc::clone(&cam_state))).cast::<c_void>();
    let cam_ops = TestSurfaceScopedOps {
        header: DirectOpsHeader {
            abi_version: NVE_DIRECT_ABI_VERSION,
            struct_size: size_of::<TestSurfaceScopedOps>() as u32,
            interface_id: cam_iface,
            reserved: NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED,
            schema_hash: cam_hash,
        },
        host_ctx: cam_ctx,
        on_surface_teardown: Some(camera_model_teardown),
    };
    // SAFETY: `cam_ops` starts with a valid `DirectOpsHeader` and `cam_ctx` matches dropper.
    let owned_cam =
        unsafe { OwnedHostOps::new(cam_ops, cam_iface, cam_hash, cam_ctx, drop_camera_model_ctx) };
    assert_eq!(owned_cam.register_global(), NveModStatus::Ok);

    // Non-`surface_scoped` linking model (`reserved == 0`): incoming URLs are keyed by OS
    // `surface_id` (not `reload_gen`) so hot reload never wipes undrained deep links.
    let link_iface = InterfaceId(0x6EED_0011);
    let link_hash = 0x5150_CAFE_BABE_0011u64;
    let link_queue: Arc<Mutex<Vec<(SurfaceId, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let link_ops = PlainLinkingModelOps {
        header: DirectOpsHeader {
            abi_version: NVE_DIRECT_ABI_VERSION,
            struct_size: size_of::<PlainLinkingModelOps>() as u32,
            interface_id: link_iface,
            reserved: 0,
            schema_hash: link_hash,
        },
        host_ctx: core::ptr::null_mut(),
    };
    // SAFETY: `link_ops` starts with a valid `DirectOpsHeader` and uses a no-op dropper.
    let owned_link = unsafe {
        OwnedHostOps::new(link_ops, link_iface, link_hash, core::ptr::null_mut(), |_| {})
    };
    assert_eq!(owned_link.register_global(), NveModStatus::Ok);

    let surface_id = SurfaceId::from_raw_or_null(55);
    let mut rt = RuntimeBuilder::new().surface_id(surface_id).build();
    let seen = Arc::new(Mutex::new(Vec::new()));

    // Attach Gen 1 app, open a camera session for Gen 1, and enqueue an undrained deep link.
    rt.attach_app(Box::new(TokenCaptureApp {
        bound_tokens: Arc::clone(&seen),
    }))
    .expect("attach gen 1");
    let gen1 = rt.direct_surface_token().expect("gen1 token");
    assert_eq!(gen1.surface_id, surface_id);
    assert_ne!(gen1.reload_gen, 0);

    cam_state.sessions.lock().unwrap().push((gen1, 101));
    link_queue
        .lock()
        .unwrap()
        .push((surface_id, "nve://deep/link-before-reload".to_owned()));

    // Hot-reload Gen 2 on the same `surface_id`: `reload_gen` rotates.
    rt.attach_app(Box::new(TokenCaptureApp {
        bound_tokens: Arc::clone(&seen),
    }))
    .expect("attach gen 2");
    let gen2 = rt.direct_surface_token().expect("gen2 token");
    assert_eq!(gen2.surface_id, surface_id);
    assert_ne!(gen2.reload_gen, gen1.reload_gen);

    let own_torn_down = || -> Vec<SurfaceToken> {
        cam_state
            .torn_down
            .lock()
            .unwrap()
            .iter()
            .copied()
            .filter(|t| t.surface_id == surface_id)
            .collect()
    };

    // Gen 1's `surface_scoped` camera session is torn down immediately; linking's `surface_id`
    // incoming URL queue stays completely intact for Gen 2 to drain.
    assert_eq!(own_torn_down(), vec![gen1]);
    assert!(
        cam_state.sessions.lock().unwrap().is_empty(),
        "gen1 camera session must be closed on reload_gen rotation"
    );
    assert_eq!(
        *link_queue.lock().unwrap(),
        vec![(surface_id, "nve://deep/link-before-reload".to_owned())],
        "undrained linking deep links must survive hot reload"
    );

    // Gen 2 opens its own session; dropping the runtime tears down Gen 2 cleanly.
    cam_state.sessions.lock().unwrap().push((gen2, 202));
    drop(rt);
    assert_eq!(own_torn_down(), vec![gen1, gen2]);
    assert!(cam_state.sessions.lock().unwrap().is_empty());
    assert_eq!(
        *link_queue.lock().unwrap(),
        vec![(surface_id, "nve://deep/link-before-reload".to_owned())]
    );
}
