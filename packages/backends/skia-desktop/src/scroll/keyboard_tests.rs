//! Soft-keyboard occlusion on the desktop session: host values are sanitized before dedup, and the
//! focused field is revealed against the layout the app produced in reaction to the keyboard.
use std::path::Path;

use nativeview_abi::keyboard::{
    AnimationDurationMs, KeyboardInsetFlags, KeyboardInsets, KEYBOARD_REVEAL_MARGIN_PX,
};
use nativeview_abi::{ColorRgba, FrameId, NodeId, SurfaceId, ValidatedEvents};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{
    register_core_tables, FlexDirection, Interaction, Layout, Overflow, Scroll, Visual,
};

use crate::{DesktopApp, DesktopHostError, DesktopSession};

const SCROLLER: NodeId = NodeId::new(2, 0);
const HEADER: NodeId = NodeId::new(9, 0);
const FIELD: NodeId = NodeId::new(11, 0);
const VIEWPORT_H: f32 = 400.0;

/// Scroller holding `[spacer 300, field 40, filler 600]`; the first keyboard batch makes the app
/// insert a 100pt header above them, as keyboard-aware layouts do. Host batches sent while the
/// session starts up (before `armed`) are not keyboard batches.
struct KeyboardAwareApp {
    armed: bool,
    store: NodeStore,
    encoder: WireEncoder,
    changes: ChangeSet,
    frame_buf: Vec<u8>,
    initialized: bool,
    keyboard_batches: u32,
    header_added: bool,
}

impl KeyboardAwareApp {
    fn new() -> Self {
        register_core_tables();
        Self {
            armed: false,
            store: NodeStore::new(),
            encoder: WireEncoder::default(),
            changes: ChangeSet::default(),
            frame_buf: Vec::new(),
            initialized: false,
            keyboard_batches: 0,
            header_added: false,
        }
    }
}

impl DesktopApp for KeyboardAwareApp {
    fn generation(&self) -> u64 {
        1
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        let mut tx = self.store.tx();
        let block = |tx: &mut nativeview_store::Transaction<'_>, id: NodeId, h: f32| {
            let _ = tx.create_at(id);
            tx.set(id, Layout::WIDTH, Length::points(240.0));
            tx.set(id, Layout::HEIGHT, Length::points(h));
            tx.set(id, Layout::FLEX_SHRINK, 0.0);
        };
        if !self.initialized {
            let _ = tx.create_at(NodeId::ROOT);
            block(&mut tx, SCROLLER, VIEWPORT_H);
            tx.attach::<Scroll>(SCROLLER);
            tx.set(SCROLLER, Layout::FLEX_DIRECTION, FlexDirection::Column);
            tx.set(SCROLLER, Visual::OVERFLOW_Y, Overflow::Scroll);
            block(&mut tx, NodeId::new(10, 0), 300.0);
            block(&mut tx, FIELD, 40.0);
            tx.edit::<Interaction>(FIELD).focusable(true);
            block(&mut tx, NodeId::new(12, 0), 600.0);
            tx.set_children(SCROLLER, &[NodeId::new(10, 0), FIELD, NodeId::new(12, 0)]);
            tx.set_children(NodeId::ROOT, &[SCROLLER]);
            self.initialized = true;
        }
        if self.keyboard_batches > 0 && !self.header_added {
            block(&mut tx, HEADER, 100.0);
            tx.set_children(SCROLLER, &[HEADER, NodeId::new(10, 0), FIELD, NodeId::new(12, 0)]);
            self.header_added = true;
        }
        tx.commit_into(&mut self.changes);
        self.frame_buf.clear();
        self.encoder.encode(&self.store, &self.changes, &mut self.frame_buf);
        &self.frame_buf
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }

    fn dispatch_host_batch(&mut self, _batch: &[u8]) -> bool {
        self.keyboard_batches += u32::from(self.armed);
        self.armed
    }

    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
        false
    }

    fn reload(&mut self, _: &Path, _: SurfaceId, _: u64, _: u64, _: &[u8]) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

fn session() -> DesktopSession<KeyboardAwareApp> {
    let viewport = Viewport { width: 240.0, height: VIEWPORT_H, scale_factor: 1.0 };
    let mut session = DesktopSession::new(KeyboardAwareApp::new(), SurfaceId::ROOT, viewport, ColorRgba::BLACK, false);
    session.render_and_rasterize().unwrap();
    session.app_mut().armed = true;
    session
}

/// An unsanitized host value, as a platform callback might produce it.
fn raw(height: f32, flags: KeyboardInsetFlags) -> KeyboardInsets {
    KeyboardInsets { height, animation_duration_ms: AnimationDurationMs(0), flags }
}

#[test]
fn reveal_targets_layout_the_app_produced_for_the_keyboard() {
    let mut session = session();
    let _ = session.focus_node(Some(FIELD)).unwrap();
    assert_eq!(session.focused_node(), Some(FIELD));
    assert!(session.set_keyboard_insets(KeyboardInsets::new(200.0, 250, KeyboardInsetFlags::VISIBLE)));
    assert_eq!(session.app().keyboard_batches, 1);
    // The header moves the field to 400..440; a stale layout would only lift 300..340.
    let limit = VIEWPORT_H - 200.0 - KEYBOARD_REVEAL_MARGIN_PX;
    let (_, sy) = session.backend().scroll_offset(SCROLLER);
    assert!((sy - (440.0 - limit)).abs() < 1e-2, "scroll_y={sy}, expected {}", 440.0 - limit);
}

#[test]
fn non_finite_or_negative_heights_are_a_hidden_keyboard() {
    let mut session = session();
    assert!(session.set_keyboard_insets(KeyboardInsets::HIDDEN));
    assert_eq!(session.app().keyboard_batches, 1);
    for height in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -40.0, 0.0] {
        assert!(!session.set_keyboard_insets(raw(height, KeyboardInsetFlags::VISIBLE)), "height {height}");
        assert_eq!(session.last_keyboard_insets.map(|k| k.height), Some(0.0));
        assert!(!session.last_keyboard_insets.is_some_and(KeyboardInsets::visible));
    }
    assert_eq!(session.app().keyboard_batches, 1, "sanitized repeats of a hidden keyboard must not reach the app");
    // Unknown flag bits are dropped too, so they cannot defeat dedup either.
    let unknown = KeyboardInsetFlags(0x8000);
    assert!(!session.set_keyboard_insets(raw(0.0, unknown)));
    assert_eq!(session.app().keyboard_batches, 1);
}
