//! Regression tests verifying `DesktopHostBridge::configure_backend` runs strictly once across
//! `DesktopSession::new_with_bridge`, `DesktopWindowHost::from_primary_session_with_bridge`, and
//! `DesktopWindowHost::new_with_bridge` (both cold and Frame-0 prewarmed paths).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FrameId, NodeId, SurfaceId, ValidatedEvents};
use nativeview_backend_skia_desktop::{
    CoreHostServices, DesktopApp, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    DesktopSession, DesktopWindowHost, LayoutEngineChoice, ShellSkiaBackend,
};
use nativeview_engine::{Frame0Cache, Frame0Environment, Viewport};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{register_core_tables, Layout, Visual};
use nativeview_test_support::loader_common::{compile_test_cdylib, TempDirGuard, SHARED_ABI_DEFS};

struct CountingBridge {
    core: Arc<CoreHostServices>,
    configure_calls: Arc<AtomicUsize>,
}

impl CountingBridge {
    fn new() -> (Arc<Self>, Arc<AtomicUsize>) {
        let count = Arc::new(AtomicUsize::new(0));
        let bridge = Arc::new(Self {
            core: CoreHostServices::new(),
            configure_calls: Arc::clone(&count),
        });
        (bridge, count)
    }
}

impl DesktopHostBridge for CountingBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, _backend: &mut ShellSkiaBackend) {
        self.configure_calls.fetch_add(1, Ordering::Relaxed);
    }
}

struct StubApp {
    wire: Vec<u8>,
    emitted: bool,
}

impl StubApp {
    fn new() -> Self {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            let _ = tx.create_at(NodeId::ROOT);
            tx.set(NodeId::ROOT, Layout::WIDTH, Length::points(200.0));
            tx.set(NodeId::ROOT, Layout::HEIGHT, Length::points(120.0));
            tx.set(NodeId::ROOT, Visual::BACKGROUND, Rgba::rgb(20, 30, 40));
            tx.commit_into(&mut changes);
        }
        let mut enc = WireEncoder::default();
        let mut wire = Vec::new();
        enc.encode(&store, &changes, &mut wire);
        Self { wire, emitted: false }
    }
}

impl DesktopApp for StubApp {
    fn generation(&self) -> u64 {
        1
    }
    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        if !self.emitted {
            self.emitted = true;
            &self.wire
        } else {
            &[]
        }
    }
    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }
    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
        false
    }
    fn reload(&mut self, _p: &Path, _s: SurfaceId, _g: u64, _b: u64, _r: &[u8]) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

fn compile_noop_surface_cdylib(dir: &Path) -> PathBuf {
    let src = format!(
        "{SHARED_ABI_DEFS}\n{}",
        r#"
unsafe extern "C" fn create(_sid: u32) -> *mut c_void { Box::into_raw(Box::new(1u8)) as *mut c_void }
unsafe extern "C" fn destroy(h: *mut c_void) {
    if !h.is_null() { let _ = unsafe { Box::from_raw(h as *mut u8) }; }
}
unsafe extern "C" fn render(_h: *mut c_void, _fid: u64) -> NvBufferSlice {
    NvBufferSlice::EMPTY
}
unsafe extern "C" fn dispatch_events(_h: *mut c_void, _b: NvEventBatch) -> u32 { 0 }

static SURFACE_API: NvSurfaceApi = NvSurfaceApi { create, destroy, render, dispatch_events, poll_work: None, set_wake_callback: None };

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {
    if id == NV_IFACE_SURFACE { &SURFACE_API as *const NvSurfaceApi as *const c_void } else { std::ptr::null() }
}
"#
    );
    compile_test_cdylib(dir, "noop_surface_app", &src)
}

#[test]
fn desktop_session_new_with_bridge_configures_backend_once() {
    let (bridge, count) = CountingBridge::new();
    let bridge_dyn: Arc<dyn DesktopHostBridge> = bridge;
    let session = DesktopSession::new_with_bridge(
        StubApp::new(),
        SurfaceId::ROOT,
        Viewport {
            width: 200.0,
            height: 120.0,
            scale_factor: 1.0,
        },
        ColorRgba::rgb(20, 30, 40),
        false,
        LayoutEngineChoice::Taffy,
        Some(Arc::clone(&bridge_dyn)),
    )
    .expect("create DesktopSession");
    assert_eq!(
        count.load(Ordering::Relaxed),
        1,
        "DesktopSession::new_with_bridge must invoke configure_backend exactly once"
    );

    let _host = DesktopWindowHost::from_primary_session_with_bridge(
        DesktopPreviewOptions::default(),
        session,
        bridge_dyn,
    );
    assert_eq!(
        count.load(Ordering::Relaxed),
        1,
        "from_primary_session_with_bridge must not re-invoke configure_backend"
    );
}

#[test]
fn desktop_window_host_new_with_bridge_configures_backend_once_cold_and_prewarmed() {
    let dir = TempDirGuard::new("skia-desktop-configure-once");
    let dylib = compile_noop_surface_cdylib(dir.path());

    // 1. Cold path (no Frame-0 snapshot).
    let (cold_bridge, cold_count) = CountingBridge::new();
    let cold_opts = DesktopPreviewOptions {
        width: 200.0,
        height: 120.0,
        ws_url: None,
        ..DesktopPreviewOptions::default()
    };
    let _cold_host = DesktopWindowHost::new_with_bridge(
        dylib.clone(),
        cold_opts,
        cold_bridge as Arc<dyn DesktopHostBridge>,
    )
    .expect("cold DesktopWindowHost::new_with_bridge");
    assert_eq!(
        cold_count.load(Ordering::Relaxed),
        1,
        "cold DesktopWindowHost::new_with_bridge must invoke configure_backend exactly once"
    );

    // 2. Frame-0 prewarmed path.
    let mut seed = DesktopSession::new(
        StubApp::new(),
        SurfaceId::ROOT,
        Viewport {
            width: 200.0,
            height: 120.0,
            scale_factor: 1.0,
        },
        ColorRgba::rgb(20, 30, 40),
        false,
    );
    seed.ingest_frame().expect("seed frame");
    let cache = Frame0Cache {
        path: dir.path().join("frame0.nv02"),
        environment: Frame0Environment { locale: "en-US".into(), ..Frame0Environment::default() },
    };
    seed.save_frame0(&cache.path, cache.environment.meta())
        .expect("save frame0.nv02");

    let (warm_bridge, warm_count) = CountingBridge::new();
    let warm_opts = DesktopPreviewOptions {
        width: 200.0,
        height: 120.0,
        ws_url: None,
        frame0_cache: Some(cache),
        ..DesktopPreviewOptions::default()
    };
    let _warm_host = DesktopWindowHost::new_with_bridge(
        dylib,
        warm_opts,
        warm_bridge as Arc<dyn DesktopHostBridge>,
    )
    .expect("prewarmed DesktopWindowHost::new_with_bridge");
    assert_eq!(
        warm_count.load(Ordering::Relaxed),
        1,
        "prewarmed DesktopWindowHost::new_with_bridge must invoke configure_backend exactly once"
    );
}
