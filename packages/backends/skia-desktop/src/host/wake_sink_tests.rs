//! Regression guards for `DesktopWindowHost` plugin wake-sink lifecycle cleanup, dynamic headless
//! surface binding, and `DesktopSession::has_direct_paint_ops` redraw gating.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, FrameId, NodeId, SurfaceId, ValidatedEvents};
use nativeview_backend_skia::{CompositorTableSystem, DirectPaintCtx, PluginCanvas, SkiaTableSystem};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{register_core_tables, Layout};

use crate::host_bridge::{CoreHostServices, DesktopHostBridge};
use crate::window::DesktopWindowHost;
use crate::{
    DesktopApp, DesktopHostError, DesktopPreviewOptions, DesktopSession, LayoutEngineChoice,
    ShellSkiaBackend,
};

#[derive(NvTable)]
#[nv_table(name = "nv.test.desktop_wake_direct_plugin", storage = "sparse")]
#[allow(dead_code)]
struct SpyDirectTable {
    #[effect(paint)]
    tag: u32,
}

type WakeSink = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Default)]
struct SharedWakeState {
    installed: Arc<AtomicBool>,
    set_calls: Arc<AtomicUsize>,
    clear_calls: Arc<AtomicUsize>,
    sink: Arc<Mutex<Option<WakeSink>>>,
}

struct SpyDirectSystem {
    state: SharedWakeState,
}

impl CompositorTableSystem for SpyDirectSystem {
    fn slot(&self) -> TableSlot {
        SpyDirectTable::slot()
    }
}

impl SkiaTableSystem for SpyDirectSystem {
    fn paints_directly(&self) -> bool {
        true
    }

    fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool {
        false
    }

    fn draw_direct(&self, store: &NodeStore, node: NodeId, _ctx: &mut DirectPaintCtx<'_>) {
        let _ = store.try_row::<SpyDirectTable>(node).map(|r| r.tag());
    }

    fn set_wake_sink(&self, sink: Option<Arc<dyn Fn() + Send + Sync>>) {
        let is_some = sink.is_some();
        self.state.installed.store(is_some, Ordering::SeqCst);
        if is_some {
            self.state.set_calls.fetch_add(1, Ordering::SeqCst);
        } else {
            self.state.clear_calls.fetch_add(1, Ordering::SeqCst);
        }
        *self.state.sink.lock().unwrap_or_else(|e| e.into_inner()) = sink;
    }
}

struct SpyBridge {
    core: Arc<CoreHostServices>,
    state: SharedWakeState,
}

impl DesktopHostBridge for SpyBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        backend.register_table_system(SpyDirectSystem {
            state: self.state.clone(),
        });
    }
}

struct WireStubApp {
    frames: Vec<Vec<u8>>,
    next: usize,
}

impl WireStubApp {
    fn with_frames(frames: Vec<Vec<u8>>) -> Self {
        Self { frames, next: 0 }
    }
}

impl DesktopApp for WireStubApp {
    fn generation(&self) -> u64 {
        1
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        if self.next < self.frames.len() {
            let idx = self.next;
            self.next += 1;
            &self.frames[idx]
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

    fn reload(&mut self, _path: &Path, _surface_id: SurfaceId, _g: u64, _b: u64, _r: &[u8]) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

fn make_session(
    bridge: Arc<dyn DesktopHostBridge>,
    surface_id: SurfaceId,
    frames: Vec<Vec<u8>>,
) -> DesktopSession<WireStubApp> {
    register_core_tables();
    let mut session = DesktopSession::new_with_bridge(
        WireStubApp::with_frames(frames),
        surface_id,
        Viewport {
            width: 120.0,
            height: 80.0,
            scale_factor: 1.0,
        },
        ColorRgba::BLACK,
        false,
        LayoutEngineChoice::Taffy,
        Some(bridge),
    )
    .expect("desktop session");
    session.ingest_frame().expect("initial frame");
    session
}

#[test]
fn headless_surface_binds_wake_sink_and_exit_clears_before_drop() {
    let state = SharedWakeState::default();
    let bridge: Arc<dyn DesktopHostBridge> = Arc::new(SpyBridge {
        core: CoreHostServices::new(),
        state: state.clone(),
    });
    let primary = make_session(Arc::clone(&bridge), SurfaceId::ROOT, Vec::new());
    let mut host = DesktopWindowHost::from_primary_session_with_bridge(
        DesktopPreviewOptions::default(),
        primary,
        Arc::clone(&bridge),
    );

    // Arm a plugin wake sink (matching DesktopWindowHost::run) and drop primary_session as if
    // resumed moved it into a live surface.
    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_cb = Arc::clone(&wakes);
    let sink: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        wakes_cb.fetch_add(1, Ordering::SeqCst);
    });
    host.plugin_wake_sink = Some(Arc::clone(&sink));
    host.primary_session = None;

    // Dynamically inserting a headless surface MUST install `plugin_wake_sink`.
    let headless_id = SurfaceId::new(2, 1);
    let headless = make_session(Arc::clone(&bridge), headless_id, Vec::new());
    host.insert_headless_surface(headless_id, headless);
    assert!(
        state.installed.load(Ordering::SeqCst),
        "insert_headless_surface must install active plugin_wake_sink"
    );
    assert_eq!(state.set_calls.load(Ordering::SeqCst), 1);

    // Invoking the installed sink fires through to the host waker.
    if let Some(cb) = state.sink.lock().unwrap().as_ref() {
        cb();
    }
    assert_eq!(wakes.load(Ordering::SeqCst), 1);

    // Exit teardown (shared by `finalize_closed_surfaces` and `RequestAppQuit`) MUST clear the
    // plugin wake sink BEFORE dropping `windows` / `headless_surfaces`.
    host.clear_for_exit();
    assert!(host.plugin_wake_sink.is_none());
    assert!(host.headless_surfaces.is_empty());
    assert!(
        !state.installed.load(Ordering::SeqCst),
        "clear_for_exit must clear plugin wake sinks before dropping surfaces"
    );
    assert!(state.clear_calls.load(Ordering::SeqCst) >= 1);
    assert!(state.sink.lock().unwrap().is_none());
}

#[test]
fn has_direct_paint_ops_tracks_direct_paint_table_attachment() {
    let state = SharedWakeState::default();
    let bridge: Arc<dyn DesktopHostBridge> = Arc::new(SpyBridge {
        core: CoreHostServices::new(),
        state,
    });

    let mut store = NodeStore::new();
    let mut c1 = ChangeSet::default();
    let child = {
        let mut tx = store.tx();
        let _ = tx.create_at(NodeId::ROOT);
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(120.0))
            .height(Length::points(80.0));
        let n = tx.create();
        tx.edit::<Layout>(n)
            .width(Length::points(40.0))
            .height(Length::points(40.0));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut c1);
        n
    };
    let mut enc = WireEncoder::default();
    let mut f1 = Vec::new();
    enc.encode(&store, &c1, &mut f1);

    let mut c2 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<SpyDirectTable>(child).tag(1);
        tx.commit_into(&mut c2);
    }
    let mut f2 = Vec::new();
    enc.encode(&store, &c2, &mut f2);

    let mut c3 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.detach::<SpyDirectTable>(child);
        tx.commit_into(&mut c3);
    }
    let mut f3 = Vec::new();
    enc.encode(&store, &c3, &mut f3);

    let mut session = make_session(bridge, SurfaceId::ROOT, vec![f1, f2, f3]);
    assert!(
        !session.has_direct_paint_ops(),
        "window with no direct-paint nodes must not spuriously redraw on PluginInvalidated"
    );

    session.ingest_frame().expect("frame 2");
    assert!(
        session.has_direct_paint_ops(),
        "attaching a direct-paint table must enable PluginInvalidated redraws"
    );

    session.ingest_frame().expect("frame 3");
    assert!(
        !session.has_direct_paint_ops(),
        "detaching the last direct-paint table must disable PluginInvalidated redraws"
    );
}
