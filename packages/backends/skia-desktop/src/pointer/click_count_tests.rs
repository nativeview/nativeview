//! A press on a control without an edit handler must not break the W3C click count of the next one.

use std::path::Path;

use nativeview_abi::{ColorRgba, EventSet, FrameId, InteractionEvent, NodeId, SurfaceId, ValidatedEvents};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{Interaction, Layout};

use crate::{DesktopApp, DesktopHostError, DesktopSession};

#[derive(Default)]
struct ButtonApp {
    store: NodeStore,
    encoder: WireEncoder,
    built: bool,
    buf: Vec<u8>,
    presses: Vec<u32>,
}

impl DesktopApp for ButtonApp {
    fn generation(&self) -> u64 {
        1
    }
    fn render(&mut self, _: FrameId) -> &[u8] {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        if !self.built {
            self.built = true;
            let button = tx.create();
            tx.edit::<Layout>(button).width(Length::points(80.0)).height(Length::points(30.0));
            tx.edit::<Interaction>(button).listeners(EventSet::one(InteractionEvent::Press));
            tx.set_children(NodeId::ROOT, &[button]);
        }
        tx.commit_into(&mut changes);
        self.buf.clear();
        self.encoder.encode(&self.store, &changes, &mut self.buf);
        &self.buf
    }
    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let presses = events.iter().filter(|ev| ev.interaction() == Some(InteractionEvent::Press));
        self.presses.extend(presses.map(|ev| ev.click_count()));
        false
    }
    fn apply_hot_patch(&mut self, _: &[u8]) -> bool {
        false
    }
    fn reload(&mut self, _: &Path, _: SurfaceId, _: u64, _: u64, _: &[u8]) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

#[test]
fn double_click_on_a_button_reports_a_click_count_of_two() {
    let viewport = Viewport { width: 200.0, height: 100.0, scale_factor: 1.0 };
    let mut session = DesktopSession::new(ButtonApp::default(), SurfaceId::ROOT, viewport, ColorRgba::BLACK, false);
    session.render_and_rasterize().expect("initial rasterize");
    for _ in 0..2 {
        session.handle_click_logical(20.0, 15.0).expect("click");
    }
    assert_eq!(session.app().presses, [1, 2]);
}
