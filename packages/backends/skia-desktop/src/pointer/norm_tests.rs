//! P1.7: the shared `nativeview_engine::annotate_pointer_norms` gives every Skia pointer event a
//! capture-owner `TARGET_LOCAL_NORM` against the *visual* box: a track scrolled inside a scroll
//! container, a press on a listener-less thumb child (owner = capturing track), a captured drag
//! far outside the track, and a scaled + translated track.

use std::path::Path;

use nativeview_abi::{ColorRgba, EventSet, FrameId, InteractionEvent, NodeId, SurfaceId, ValidatedEvents};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{
    register_core_tables, FlexDirection, Interaction, Layout, Overflow, PointerCaptureMode, Scroll,
    Transform, Visual,
};
use winit::keyboard::ModifiersState;

use crate::{DesktopApp, DesktopHostError, DesktopSession};

const SCROLLER: NodeId = NodeId::new(2, 0);
const TRACK: NodeId = NodeId::new(11, 0);
const THUMB: NodeId = NodeId::new(12, 0);
const SCALED: NodeId = NodeId::new(20, 0);

type NormLog = Vec<(NodeId, InteractionEvent, Option<(f32, f32)>)>;

struct NormApp {
    log: NormLog,
    store: NodeStore,
    encoder: WireEncoder,
    changes: ChangeSet,
    initialized: bool,
    frame_buf: Vec<u8>,
}

impl DesktopApp for NormApp {
    fn generation(&self) -> u64 {
        1
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        let mut tx = self.store.tx();
        if !self.initialized {
            let _ = tx.create_at(NodeId::ROOT);
            tx.set(NodeId::ROOT, Layout::FLEX_DIRECTION, FlexDirection::Column);
            for (id, w, h) in [(2u32, 200.0, 100.0), (10, 200.0, 80.0), (11, 200.0, 40.0), (12, 20.0, 20.0), (13, 200.0, 200.0), (20, 100.0, 40.0)] {
                let nid = NodeId::new(id, 0);
                let _ = tx.create_at(nid);
                tx.set(nid, Layout::WIDTH, Length::points(w));
                tx.set(nid, Layout::HEIGHT, Length::points(h));
                tx.set(nid, Layout::FLEX_SHRINK, 0.0);
            }
            tx.attach::<Scroll>(SCROLLER);
            tx.set(SCROLLER, Layout::FLEX_DIRECTION, FlexDirection::Column);
            tx.set(SCROLLER, Visual::OVERFLOW_Y, Overflow::Scroll);
            let drag = EventSet::one(InteractionEvent::PointerDown)
                .with(InteractionEvent::PointerMove)
                .with(InteractionEvent::PointerUp);
            for track in [TRACK, SCALED] {
                tx.edit::<Interaction>(track)
                    .listeners(drag)
                    .capture_mode(PointerCaptureMode::OnPrimaryDown);
            }
            // Visual box of SCALED: layout 0..100 scaled 2x from its left edge, moved right 20.
            tx.edit::<Transform>(SCALED).scale_x(2.0).origin_x(0.0).translate_x(20.0);
            tx.set_children(TRACK, &[THUMB]);
            tx.set_children(SCROLLER, &[NodeId::new(10, 0), TRACK, NodeId::new(13, 0)]);
            tx.set_children(NodeId::ROOT, &[SCROLLER, SCALED]);
            self.initialized = true;
        }
        tx.commit_into(&mut self.changes);
        self.frame_buf.clear();
        self.encoder.encode(&self.store, &self.changes, &mut self.frame_buf);
        &self.frame_buf
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        for ev in events.iter() {
            if let Some(kind) = ev.interaction() {
                let norm = ev.target_norm_x().zip(ev.target_norm_y());
                self.log.push((ev.node(), kind, norm));
            }
        }
        false
    }

    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
        false
    }

    fn reload(&mut self, _path: &Path, _surface_id: SurfaceId, _g: u64, _b: u64, _r: &[u8]) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

fn last_norm(session: &DesktopSession<NormApp>, kind: InteractionEvent) -> (f32, f32) {
    session
        .app()
        .log
        .iter()
        .rev()
        .find(|(_, k, _)| *k == kind)
        .and_then(|(_, _, n)| *n)
        .unwrap_or_else(|| panic!("no normed {kind:?} in {:?}", session.app().log))
}

fn assert_close(actual: (f32, f32), expected: (f32, f32)) {
    assert!(
        (actual.0 - expected.0).abs() < 1e-4 && (actual.1 - expected.1).abs() < 1e-4,
        "norm {actual:?} != {expected:?}"
    );
}

#[test]
fn pointer_norms_follow_the_capture_owner_visual_box_under_scroll_and_transform() {
    register_core_tables();
    let app = NormApp {
        log: Vec::new(),
        store: NodeStore::new(),
        encoder: WireEncoder::default(),
        changes: ChangeSet::default(),
        initialized: false,
        frame_buf: Vec::new(),
    };
    let viewport = Viewport { width: 240.0, height: 200.0, scale_factor: 1.0 };
    let mut session = DesktopSession::new(app, SurfaceId::ROOT, viewport, ColorRgba::BLACK, false);
    session.render_and_rasterize().unwrap();
    let none = ModifiersState::empty();

    // Scroll the container by 60: TRACK (content y 80..120) is now visible at y 20..60.
    let _ = session.handle_scroll_logical(50.0, 50.0, 0.0, 60.0).unwrap();
    // Press on the listener-less THUMB child: the norm is relative to the capturing TRACK.
    let _ = session.handle_pointer_down_logical(10.0, 40.0, 0, none).unwrap();
    assert_close(last_norm(&session, InteractionEvent::PointerDown), (0.05, 0.5));
    // Captured drag far outside the track keeps mapping onto the track box (values beyond 0..1).
    let _ = session.handle_pointer_move_logical(220.0, 100.0).unwrap();
    assert_close(last_norm(&session, InteractionEvent::PointerMove), (1.1, 2.0));
    session.handle_pointer_up_logical();
    assert_close(last_norm(&session, InteractionEvent::PointerUp), (1.1, 2.0));

    // Scaled + translated track: visual box x 20..220, y 100..140 (layout box is 0..100).
    let _ = session.handle_pointer_move_logical(120.0, 110.0).unwrap();
    let _ = session.handle_pointer_down_logical(120.0, 110.0, 0, none).unwrap();
    assert_close(last_norm(&session, InteractionEvent::PointerDown), (0.5, 0.25));
    let _ = session.handle_pointer_move_logical(20.0, 140.0).unwrap();
    assert_close(last_norm(&session, InteractionEvent::PointerMove), (0.0, 1.0));
    session.handle_pointer_up_logical();
    assert!(
        session.app().log.iter().all(|(_, k, n)| !matches!(
            k,
            InteractionEvent::PointerDown | InteractionEvent::PointerMove | InteractionEvent::PointerUp
        ) || n.is_some()),
        "every positioned pointer event carries a norm: {:?}",
        session.app().log
    );
}
