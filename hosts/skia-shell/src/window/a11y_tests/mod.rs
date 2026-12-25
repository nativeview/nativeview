//! Headless end-to-end tests for `skia-shell` AccessKit tree sync and action dispatch
//! (`Click`, `Focus`, `Blur`, `SetValue`, `ReplaceSelectedText`, `SetTextSelection`,
//! `ScrollIntoView`, `SetScrollOffset`, `display:none`/`aria-hidden`, and `DylibReload` epoch
//! invalidation).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use accesskit::{
    Action, ActionData, ActionRequest, Affine, Point, Role, TextPosition, TextSelection, TreeId,
};
use nativeview_abi::{
    ColorRgba, FrameId, InteractionEvent, NodeId, ScrollEvent, SurfaceId, ValidatedEvents,
};
use nativeview_accessibility::{encode_text_run_id, AccessKitTreeBridge};
use nativeview_backend_skia::CompositorFrameHook;
use nativeview_engine::{HotPatchMsg, Viewport};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{
    register_core_tables, Accessibility, AriaRole, Display, FlexDirection, Interaction, Layout,
    Overflow, Position, Scroll, ScrollAxes, TextContent, Visual,
};
use nativeview_text_input::{text_input_event, InputKind, TextInput, TextInputEvent};
use nativeview_tables::transform::Transform2D;
use winit::event::Ime;
use winit::keyboard::{Key, ModifiersState};

use super::session::DesktopSession;
use super::{DesktopApp, DesktopHostError, DesktopSessionTestExt};

struct A11yTestApp {
    store: NodeStore,
    changes: ChangeSet,
    encoder: WireEncoder,
    frame_buf: Vec<u8>,
    btn_id: NodeId,
    input_id: NodeId,
    scroll_id: NodeId,
    deep_item_id: NodeId,
    hidden_id: NodeId,
    press_count: Arc<AtomicU32>,
    last_text: Arc<Mutex<String>>,
    generation: u64,
}

impl A11yTestApp {
    fn new() -> Self {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (btn_id, input_id, scroll_id, deep_item_id, hidden_id) = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(320.0))
                .height(Length::points(260.0))
                .flex_direction(FlexDirection::Column);

            let btn = tx.create();
            tx.edit::<Layout>(btn)
                .width(Length::points(120.0))
                .height(Length::points(32.0))
                .flex_shrink(0.0);
            tx.edit::<Accessibility>(btn)
                .role(Some(AriaRole::Button))
                .label("Increment");
            tx.edit::<Interaction>(btn)
                .listen(InteractionEvent::Press)
                .listen(InteractionEvent::Focus)
                .listen(InteractionEvent::Blur)
                .focusable(true);

            let input = tx.create();
            tx.edit::<Layout>(input)
                .width(Length::points(200.0))
                .height(Length::points(32.0))
                .flex_shrink(0.0);
            tx.edit::<Accessibility>(input).label("Username");
            tx.edit::<TextInput>(input)
                .value("alice")
                .listen(TextInputEvent::Change);
            tx.edit::<Interaction>(input)
                .focusable(true)
                .captures_text_keys(true)
                .listen(InteractionEvent::Focus)
                .listen(InteractionEvent::Blur);

            let scroll = tx.create();
            tx.edit::<Layout>(scroll)
                .width(Length::points(280.0))
                .height(Length::points(100.0))
                .flex_direction(FlexDirection::Column)
                .flex_shrink(0.0);
            tx.edit::<Scroll>(scroll).axes(ScrollAxes::Vertical);
            tx.edit::<Visual>(scroll).overflow_y(Overflow::Scroll);

            let mut scroll_children = Vec::new();
            for i in 0..8u32 {
                let item = tx.create();
                tx.edit::<Layout>(item)
                    .width(Length::points(260.0))
                    .height(Length::points(40.0))
                    .flex_shrink(0.0);
                tx.edit::<TextContent>(item).text(&format!("Row {i}"));
                scroll_children.push(item);
            }
            let deep_item = scroll_children[7];
            tx.set_children(scroll, &scroll_children);

            let hidden = tx.create();
            tx.edit::<Layout>(hidden)
                .display(Display::None)
                .width(Length::points(80.0))
                .height(Length::points(24.0));
            tx.edit::<TextContent>(hidden).text("Hidden node");

            tx.set_children(NodeId::ROOT, &[btn, input, scroll, hidden]);
            tx.commit_into(&mut changes);
            (btn, input, scroll, deep_item, hidden)
        };
        let mut encoder = WireEncoder::default();
        let mut frame_buf = Vec::new();
        encoder.encode_full(&store, &mut frame_buf);
        Self {
            store,
            changes,
            encoder,
            frame_buf,
            btn_id,
            input_id,
            scroll_id,
            deep_item_id,
            hidden_id,
            press_count: Arc::new(AtomicU32::new(0)),
            last_text: Arc::new(Mutex::new("alice".to_owned())),
            generation: 1,
        }
    }
}

impl DesktopApp for A11yTestApp {
    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        &self.frame_buf
    }

    fn dispatch_events(&mut self, batch: ValidatedEvents<'_>) -> bool {
        let mut changed = false;
        for ev in batch.iter() {
            if ev.node() == self.btn_id && ev.interaction() == Some(InteractionEvent::Press) {
                let count = self.press_count.fetch_add(1, Ordering::Relaxed) + 1;
                let mut tx = self.store.tx();
                tx.edit::<Accessibility>(self.btn_id)
                    .label(&format!("Clicks: {count}"));
                tx.commit_into(&mut self.changes);
                self.frame_buf.clear();
                self.encoder
                    .encode(&self.store, &self.changes, &mut self.frame_buf);
                changed = true;
            } else if ev.node() == self.input_id
                && text_input_event(&ev) == Some(TextInputEvent::Change)
            {
                let text = ev.text();
                *self.last_text.lock().expect("last_text lock") = text.to_owned();
                let mut tx = self.store.tx();
                tx.edit::<TextInput>(self.input_id).value(text);
                tx.commit_into(&mut self.changes);
                self.frame_buf.clear();
                self.encoder
                    .encode(&self.store, &self.changes, &mut self.frame_buf);
                changed = true;
            }
        }
        changed
    }

    fn apply_hot_patch(&mut self, _patch_bytes: &[u8]) -> bool {
        false
    }

    fn reload(
        &mut self,
        _dylib_path: &std::path::Path,
        _surface_id: SurfaceId,
        _generation: u64,
        _base_generation: u64,
        _place_remap: &[u8],
    ) -> Result<u64, DesktopHostError> {
        self.generation += 1;
        self.frame_buf.clear();
        self.encoder.encode_full(&self.store, &mut self.frame_buf);
        Ok(self.generation)
    }

    fn generation(&self) -> u64 {
        self.generation
    }
}


struct RecordingApp {
    frame_buf: Vec<u8>,
    presses: Arc<Mutex<Vec<NodeId>>>,
    keydowns: Arc<Mutex<Vec<(NodeId, String)>>>,
    scrolls: Arc<Mutex<Vec<(NodeId, f32, f32)>>>,
    generation: u64,
}

impl RecordingApp {
    fn from_store(store: &NodeStore) -> Self {
        let mut enc = WireEncoder::default();
        let mut frame_buf = Vec::new();
        enc.encode_full(store, &mut frame_buf);
        Self {
            frame_buf,
            presses: Arc::new(Mutex::new(Vec::new())),
            keydowns: Arc::new(Mutex::new(Vec::new())),
            scrolls: Arc::new(Mutex::new(Vec::new())),
            generation: 1,
        }
    }
}

impl DesktopApp for RecordingApp {
    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        &self.frame_buf
    }
    fn dispatch_events(&mut self, batch: ValidatedEvents<'_>) -> bool {
        for ev in batch.iter() {
            match ev.interaction() {
                Some(InteractionEvent::Press) => self.presses.lock().unwrap().push(ev.node()),
                Some(InteractionEvent::KeyDown) => self
                    .keydowns
                    .lock()
                    .unwrap()
                    .push((ev.node(), ev.key().to_owned())),
                _ => {}
            }
            if ev.scroll_event() == Some(ScrollEvent::Scroll) {
                self.scrolls
                    .lock()
                    .unwrap()
                    .push((ev.node(), ev.x(), ev.y()));
            }
        }
        false
    }
    fn apply_hot_patch(&mut self, _: &[u8]) -> bool {
        false
    }
    fn reload(&mut self, _: &std::path::Path, _: SurfaceId, _: u64, _: u64, _: &[u8]) -> Result<u64, DesktopHostError> {
        self.generation += 1;
        Ok(self.generation)
    }
    fn generation(&self) -> u64 {
        self.generation
    }
}


mod actions;
mod hover_and_inline;
mod sync;
