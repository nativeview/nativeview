//! Regression tests for `DesktopSession` post-relayout `LayoutEvent::Layout` delivery:
//! - `resize()` when the app ignores root resize delivers fresh post-relayout child rects (never
//!   stale pre-layout rects) and re-ingests if an observer dirties app state;
//! - `pass == 1` newly mounted nodes receive their initial `LayoutEvent::Layout` rect.

use std::path::Path;

use nativeview_abi::{
    ColorRgba, EventSet, FrameId, LayoutEvent, NodeId, SurfaceId, ValidatedEvents,
};
use nativeview_backend_skia_desktop::{DesktopApp, DesktopHostError, DesktopSession};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{register_core_tables, FlexDirection, Layout};

struct ResizeAndPass1App {
    store: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    wire: Vec<u8>,
    child_a: NodeId,
    child_b: Option<NodeId>,
    dirty: bool,
    mount_b_on_a_layout: bool,
    dirty_on_a_resize: bool,
    render_count: u32,
    seen_layouts: Vec<(NodeId, f32, f32)>,
}

impl ResizeAndPass1App {
    fn new(mount_b_on_a_layout: bool, dirty_on_a_resize: bool) -> Self {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let child_a = {
            let mut tx = store.tx();
            let _ = tx.create_at(NodeId::ROOT);
            let a = tx.create();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::percent(100.0))
                .height(Length::percent(100.0))
                .flex_direction(FlexDirection::Column);
            tx.edit::<Layout>(a)
                .width(Length::percent(50.0))
                .height(Length::points(40.0))
                .listeners(EventSet::one(LayoutEvent::Layout));
            tx.set_children(NodeId::ROOT, &[a]);
            tx.commit_into(&mut changes);
            a
        };
        let mut enc = WireEncoder::default();
        let mut wire = Vec::new();
        enc.encode(&store, &changes, &mut wire);
        Self {
            store,
            changes,
            enc,
            wire,
            child_a,
            child_b: None,
            dirty: true,
            mount_b_on_a_layout,
            dirty_on_a_resize,
            render_count: 0,
            seen_layouts: Vec::new(),
        }
    }
}

impl DesktopApp for ResizeAndPass1App {
    fn generation(&self) -> u64 {
        1
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        if !self.dirty {
            return &[];
        }
        self.dirty = false;
        self.render_count += 1;
        &self.wire
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut handled = false;
        for ev in events.iter() {
            if ev.layout_event() == Some(LayoutEvent::Layout) {
                let id = ev.node();
                if id != NodeId::ROOT {
                    self.seen_layouts.push((id, ev.width(), ev.height()));
                }
                if id == self.child_a && self.mount_b_on_a_layout && self.child_b.is_none() {
                    let b = {
                        let mut tx = self.store.tx();
                        let b = tx.create();
                        tx.edit::<Layout>(b)
                            .width(Length::points(123.0))
                            .height(Length::points(45.0))
                            .listeners(EventSet::one(LayoutEvent::Layout));
                        tx.set_children(NodeId::ROOT, &[self.child_a, b]);
                        tx.commit_into(&mut self.changes);
                        b
                    };
                    self.child_b = Some(b);
                    self.wire.clear();
                    self.enc.encode(&self.store, &self.changes, &mut self.wire);
                    self.dirty = true;
                    handled = true;
                } else if id == self.child_a && self.dirty_on_a_resize && ev.width() >= 400.0 {
                    // Observer reacts to the post-relayout width by updating height.
                    let mut tx = self.store.tx();
                    tx.edit::<Layout>(self.child_a).height(Length::points(88.0));
                    tx.commit_into(&mut self.changes);
                    self.wire.clear();
                    self.enc.encode(&self.store, &self.changes, &mut self.wire);
                    self.dirty = true;
                    handled = true;
                }
            }
        }
        // Deliberately ignore ROOT viewport resize events (`handled == false`) to exercise the
        // empty-delta relayout branch of `DesktopSession::resize`.
        handled
    }

    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
        false
    }

    fn reload(&mut self, _p: &Path, _s: SurfaceId, _g: u64, _b: u64, _r: &[u8]) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

#[test]
fn resize_delivers_post_relayout_rects_and_reingests_when_observer_dirties_state() {
    let app = ResizeAndPass1App::new(false, true);
    let child_a = app.child_a;
    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        },
        ColorRgba::rgb(0, 0, 0),
        false,
    );
    session.ingest_frame().expect("initial ingest");
    assert_eq!(session.app().seen_layouts, vec![(child_a, 200.0, 40.0)]);
    session.app_mut().seen_layouts.clear();

    // Resize viewport from 400x300 -> 800x600. App ignores root resize (`app_handled_resize=false`),
    // so `DesktopSession::resize` must relayout FIRST, deliver `child_a`'s NEW width (400.0, NEVER
    // stale 200.0!), and re-ingest when `child_a`'s observer updates its height to 88.0.
    session.resize(800, 600, 1.0).expect("resize");
    assert!(
        !session
            .app()
            .seen_layouts
            .iter()
            .any(|&(id, w, _)| id == child_a && (w - 200.0).abs() < 0.5),
        "resize must NEVER dispatch stale pre-layout rect (200.0): {:?}",
        session.app().seen_layouts
    );
    assert!(
        session
            .app()
            .seen_layouts
            .iter()
            .any(|&(id, w, _)| id == child_a && (w - 400.0).abs() < 0.5),
        "resize must dispatch post-relayout rect (400.0): {:?}",
        session.app().seen_layouts
    );
    assert_eq!(
        session.replica().backend().layout_tree().layout_of(child_a).expect("child_a").height,
        88.0,
        "observer state update during resize must be re-ingested before returning"
    );
}

#[test]
fn pass_one_mounted_layout_observer_receives_initial_layout_event() {
    let app = ResizeAndPass1App::new(true, false);
    let child_a = app.child_a;
    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        },
        ColorRgba::rgb(0, 0, 0),
        false,
    );
    session.ingest_frame().expect("initial ingest");
    let child_b = session
        .app()
        .child_b
        .expect("child_a layout handler should mount child_b for pass == 1");
    assert!(
        session
            .app()
            .seen_layouts
            .contains(&(child_a, 200.0, 40.0)),
        "pass 0 must deliver child_a layout: {:?}",
        session.app().seen_layouts
    );
    assert!(
        session
            .app()
            .seen_layouts
            .contains(&(child_b, 123.0, 45.0)),
        "pass 1 must deliver initial LayoutEvent::Layout to newly mounted child_b: {:?}",
        session.app().seen_layouts
    );
}
