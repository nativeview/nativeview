//! Hot-path allocation guard (`[INV:bench-and-alloc-guards]`) for `nativeview-backend-skia-desktop`.

use std::path::Path;

use nativeview_abi::{ColorRgba, FrameId, NodeId, SurfaceId, SurfaceToken, ValidatedEvents};
use nativeview_backend_skia_desktop::physical_size::{scale_change_extent, Extent, ScaleReconcile};
use nativeview_backend_skia_desktop::{
    resolve_surface_token, scale_to_x100, DesktopApp, DesktopHostError, DesktopSession,
};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{register_core_tables, FlexDirection, Layout, Visual};
use winit::keyboard::{Key, ModifiersState, NamedKey};

nativeview_test_support::install_counting_allocator!();

struct CleanSceneApp {
    wire: Vec<u8>,
    emitted: bool,
}

impl CleanSceneApp {
    fn new() -> Self {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            let _ = tx.create_at(NodeId::ROOT);
            tx.set(NodeId::ROOT, Layout::FLEX_DIRECTION, FlexDirection::Column);
            tx.set(NodeId::ROOT, Layout::WIDTH, Length::points(400.0));
            tx.set(NodeId::ROOT, Layout::HEIGHT, Length::points(400.0));
            tx.set(NodeId::ROOT, Visual::BACKGROUND, Rgba::rgb(15, 23, 42));
            tx.commit_into(&mut changes);
        }
        let mut enc = WireEncoder::default();
        let mut wire = Vec::new();
        enc.encode(&store, &changes, &mut wire);
        Self {
            wire,
            emitted: false,
        }
    }
}

impl DesktopApp for CleanSceneApp {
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
    fn reload(&mut self, _p: &Path, _s: SurfaceId) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

#[test]
fn hot_path_helpers_and_warm_keydown_dispatch_zero_alloc() {
    let mut session = DesktopSession::new(
        CleanSceneApp::new(),
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 400.0,
            scale_factor: 1.0,
        },
        ColorRgba::rgb(15, 23, 42),
        false,
    );
    session.ingest_frame().expect("initial ingest");

    // Warm up once before measuring.
    let key = Key::Named(NamedKey::ArrowDown);
    let _ = session
        .handle_keyboard_input(&key, None, ModifiersState::empty())
        .expect("warm keydown");
    let _ = session
        .handle_pointer_move_logical(20.0, 20.0)
        .expect("warm pointer move");
    let _ = session.sync_a11y_with(false, false, |_, _, _, _, _, _| ());

    let ((), stats) = nativeview_test_support::measure_allocs(|| {
        let _ = scale_to_x100(2.0);
        let _ = resolve_surface_token(SurfaceId::ROOT, SurfaceToken::NULL);
        let mut r = ScaleReconcile::armed();
        let _ = r.on_redraw();
        let _ = r.on_redraw();
        assert_eq!(scale_change_extent((800, 600), (400, 300)), Extent::Physical(800, 600));
        let handled = session
            .handle_keyboard_input(&key, None, ModifiersState::empty())
            .expect("keydown");
        assert!(!handled);
        let moved = session
            .handle_pointer_move_logical(24.0, 28.0)
            .expect("warm pointer move");
        assert!(!moved);
        assert!(session.sync_a11y_with(false, false, |_, _, _, _, _, _| ()).is_none());
        session.ingest_frame().expect("clean ingest");
    });
    assert_eq!(
        stats.allocs, 0,
        "warm keydown + warm pointer move + inactive sync_a11y_with + clean ingest + scale helpers must be 0-alloc (got {} allocs / {} bytes)",
        stats.allocs, stats.bytes
    );
}
