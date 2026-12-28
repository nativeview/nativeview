//! End-to-end verification of `register_lazy_web_systems`, `StoreBackend::apply_extension`,
//! `ReactiveRuntimeApp::commit_to`, and lazy `WebDirectState::register_ops` / `from_env` /
//! `retain_guard`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{DirectOpsHeader, FrameId, InterfaceId, OwnedHostOps, SurfaceId, SurfaceToken};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::{register_lazy_web_systems, WebBackend};
use nativeview_backend_web_runtime::{next_web_surface_gen, WebDirectState};
use nativeview_view::{define_split_view, ReactiveSurface, Text};

#[test]
fn lazy_web_systems_and_direct_ops_register_on_split_mount_same_frame() {
    static REGISTERED_SYSTEMS: AtomicUsize = AtomicUsize::new(0);
    define_split_view!(
        lazy_web_panel,
        "lazy_web_panel",
        || Text("Lazy Web Panel"),
        setup: |cx| {
            register_lazy_web_systems(cx, "test_lazy_web_sys", |_reg| {
                REGISTERED_SYSTEMS.fetch_add(1, Ordering::Relaxed);
            });
        }
    );

    let mut app = ReactiveRuntimeApp::new(ReactiveSurface::new(SurfaceId::ROOT, lazy_web_panel));
    let mut backend = WebBackend::new();
    app.commit_to(FrameId(1), &mut backend).expect("frame 1");
    assert!(app.mounted_split_chunks().contains("lazy_web_panel"));
    assert_eq!(REGISTERED_SYSTEMS.load(Ordering::Relaxed), 1);

    #[repr(C)]
    struct DummyOps {
        header: DirectOpsHeader,
        host_ctx: *mut core::ffi::c_void,
    }
    // SAFETY: `DummyOps` stores only a plain header and a null test pointer.
    unsafe impl Send for DummyOps {}
    // SAFETY: `DummyOps` is never mutated after construction in this test.
    unsafe impl Sync for DummyOps {}
    unsafe fn noop_drop(_: *mut core::ffi::c_void) {}

    let events = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    struct GuardRecorder(Arc<Mutex<Vec<&'static str>>>);
    impl Drop for GuardRecorder {
        fn drop(&mut self) {
            self.0.lock().unwrap().push("guard_dropped");
        }
    }

    let state = WebDirectState::new(
        SurfaceToken::new(SurfaceId::ROOT, next_web_surface_gen()),
        Vec::new(),
    );
    let env = state.direct_env();
    let resolved = WebDirectState::from_env(env).expect("resolve live state from env");
    let iface = InterfaceId(9099);
    let hash = 0x1234_5678_9abc_def0;
    // SAFETY: `DummyOps` starts with a matching `DirectOpsHeader` and `noop_drop` is a valid no-op destructor for null `host_ctx`.
    let ops = unsafe {
        OwnedHostOps::new(
            DummyOps {
                header: DirectOpsHeader {
                    abi_version: nativeview_abi::NV_DIRECT_ABI_VERSION,
                    struct_size: core::mem::size_of::<DummyOps>() as u32,
                    interface_id: iface,
                    reserved: 0,
                    schema_hash: hash,
                },
                host_ctx: core::ptr::null_mut(),
            },
            iface,
            hash,
            core::ptr::null_mut(),
            noop_drop,
        )
    };
    resolved.register_op(Box::new(ops));
    resolved.retain_guard(Box::new(GuardRecorder(Arc::clone(&events))));

    // SAFETY: `env` was created from live `state` and `DummyOps` matches the registered `iface`/`hash` size.
    let ptr = unsafe {
        (env.get_host_ops.unwrap())(env.env_ctx, iface, hash, core::mem::size_of::<DummyOps>())
    };
    assert!(
        !ptr.is_null(),
        "lazily registered Direct-FFI ops must resolve immediately"
    );

    resolved.teardown();
    assert_eq!(*events.lock().unwrap(), vec!["guard_dropped"]);
}
