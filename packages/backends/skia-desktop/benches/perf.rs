use std::hint::black_box;
use std::path::Path;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::{ColorRgba, FrameId, NodeId, SurfaceId, SurfaceToken, ValidatedEvents};
use nativeview_backend_skia_desktop::{
    resolve_surface_token, scale_to_x100, DesktopApp, DesktopHostError, DesktopSession,
};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{register_core_tables, FlexDirection, Layout, Visual};
use winit::keyboard::{Key, ModifiersState, NamedKey};

struct StaticSceneApp {
    wire: Vec<u8>,
    emitted: bool,
}

impl StaticSceneApp {
    fn new(node_count: u32) -> Self {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            let _ = tx.create_at(NodeId::ROOT);
            tx.set(NodeId::ROOT, Layout::FLEX_DIRECTION, FlexDirection::Column);
            tx.set(NodeId::ROOT, Layout::WIDTH, Length::points(420.0));
            tx.set(NodeId::ROOT, Layout::HEIGHT, Length::points(780.0));
            tx.set(NodeId::ROOT, Visual::BACKGROUND, Rgba::rgb(15, 23, 42));
            let mut children = Vec::with_capacity(node_count as usize);
            for i in 0..node_count {
                let id = NodeId::new(i + 2, 0);
                let _ = tx.create_at(id);
                tx.set(id, Layout::WIDTH, Length::points(380.0));
                tx.set(id, Layout::HEIGHT, Length::points(24.0));
                let shade = ((i * 7) % 180) as u8;
                tx.set(id, Visual::BACKGROUND, Rgba::rgb(shade, 60, 120));
                children.push(id);
            }
            tx.set_children(NodeId::ROOT, &children);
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

impl DesktopApp for StaticSceneApp {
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

fn bench_skia_desktop_hot_paths(c: &mut Criterion) {
    let vp = Viewport {
        width: 420.0,
        height: 780.0,
        scale_factor: 2.0,
    };
    let mut session = DesktopSession::new(
        StaticSceneApp::new(48),
        SurfaceId::ROOT,
        vp,
        ColorRgba::rgb(15, 23, 42),
        false,
    );
    session.ingest_frame().expect("ingest initial frame");

    c.bench_function("skia_desktop/pointer_move_logical", |b| {
        let mut y = 12.0_f32;
        b.iter(|| {
            y = if y > 700.0 { 12.0 } else { y + 17.0 };
            let _ = black_box(session.handle_pointer_move_logical(black_box(120.0), black_box(y)));
        });
    });

    c.bench_function("skia_desktop/keydown_unhandled_fast_path", |b| {
        let key = Key::Named(NamedKey::ArrowDown);
        b.iter(|| {
            let _ = black_box(session.handle_keyboard_input(
                black_box(&key),
                None,
                ModifiersState::empty(),
            ));
        });
    });

    c.bench_function("skia_desktop/scale_and_token_helpers", |b| {
        b.iter(|| {
            let x100 = scale_to_x100(black_box(2.0));
            let tok = resolve_surface_token(black_box(SurfaceId::ROOT), black_box(SurfaceToken::NULL));
            black_box((x100, tok))
        });
    });
}

criterion_group!(benches, bench_skia_desktop_hot_paths);
criterion_main!(benches);
