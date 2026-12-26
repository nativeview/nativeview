//! Shared mock `DesktopApp` + `TextInputSkiaSystem` test session harness.

use std::path::Path;

use nativeview_abi::{
    ColorRgba, EventSet, FrameId, InteractionEvent, KeyOutcome, LayoutEvent, NodeId, SurfaceId, ValidatedEvents,
};
use nativeview_engine::InMemoryTextExchange;
use nativeview_backend_skia_desktop::{DesktopApp, DesktopHostError, DesktopSession};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{
    register_core_tables, FlexDirection, Interaction, Layout, Typography, Visual,
};
use nativeview_text_input::{text_input_event, text_input_selection, TextInput, TextInputEvent, TextSelection};
use nativeview_text_input_skia::TextInputSkiaSystem;

pub fn format_keydown_shorthand(
    key: &str,
    meta: bool,
    ctrl: bool,
    shift: bool,
    alt: bool,
) -> String {
    let mut out = String::with_capacity(key.len() + 24);
    if meta {
        out.push_str("Cmd+");
    }
    if ctrl {
        out.push_str("Ctrl+");
    }
    if shift {
        out.push_str("Shift+");
    }
    if alt {
        out.push_str("Alt+");
    }
    out.push_str(key);
    out
}

pub struct MockTextInputApp {
    pub title_value: String,
    pub password_value: String,
    pub has_custom_listener: bool,
    pub focus_log: Vec<(NodeId, &'static str)>,
    pub text_changes: Vec<(NodeId, String)>,
    pub selection_changes: Vec<(NodeId, TextSelection)>,
    pub submits: Vec<(NodeId, String)>,
    pub keydowns: Vec<(NodeId, String)>,
    /// `KeyDown` shorthands (`format_keydown_shorthand`) whose listener calls `prevent_default()`.
    pub prevent_default_keys: Vec<&'static str>,
    /// Each `KeyDown` grows the multiline input (node 12, a `LayoutEvent::Layout` subscriber) by
    /// 20 px, so the render after it dispatches a post-commit `Layout` event.
    pub grow_notes_on_key: bool,
    pub notes_height: f32,
    pub notes_max_length: Option<u16>,
    pub layout_events: Vec<(NodeId, f32)>,
    key_outcome: KeyOutcome,
    pub title_value_gen: u32,
    pub title_selection: TextSelection,
    pub title_selection_gen: u32,
    store: NodeStore,
    encoder: WireEncoder,
    changes: ChangeSet,
    initialized: bool,
    frame_buf: Vec<u8>,
}

impl MockTextInputApp {
    pub fn new(has_custom_listener: bool) -> Self {
        register_core_tables();
        Self {
            title_value: String::new(),
            password_value: "pw".to_string(),
            has_custom_listener,
            focus_log: Vec::new(),
            text_changes: Vec::new(),
            selection_changes: Vec::new(),
            submits: Vec::new(),
            keydowns: Vec::new(),
            prevent_default_keys: Vec::new(),
            grow_notes_on_key: false,
            notes_height: 36.0,
            notes_max_length: None,
            layout_events: Vec::new(),
            key_outcome: KeyOutcome::Consumed,
            title_value_gen: 0,
            title_selection: TextSelection::default(),
            title_selection_gen: 0,
            store: NodeStore::new(),
            encoder: WireEncoder::default(),
            changes: ChangeSet::default(),
            initialized: false,
            frame_buf: Vec::new(),
        }
    }
}

impl MockTextInputApp {
    /// Nodes 10 and 12 (and the column with `has_custom_listener`) listen for `KeyDown`.
    fn listens_key_down(&self, node: NodeId) -> bool {
        node == NodeId::new(10, 0)
            || node == NodeId::new(12, 0)
            || (self.has_custom_listener && node == NodeId::new(2, 0))
    }
}

impl DesktopApp for MockTextInputApp {
    fn generation(&self) -> u64 {
        1
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        let mut tx = self.store.tx();
        if !self.initialized {
            for id in [1u32, 2, 10, 11, 12] {
                let _ = tx.create_at(NodeId::new(id, 0));
            }
            tx.set(NodeId::new(2, 0), Layout::WIDTH, Length::percent(100.0));
            tx.set(NodeId::new(2, 0), Layout::HEIGHT, Length::percent(100.0));
            let p12 = Length::points(12.0);
            tx.set(NodeId::new(2, 0), Layout::PADDING_TOP, p12);
            tx.set(NodeId::new(2, 0), Layout::PADDING_RIGHT, p12);
            tx.set(NodeId::new(2, 0), Layout::PADDING_BOTTOM, p12);
            tx.set(NodeId::new(2, 0), Layout::PADDING_LEFT, p12);
            tx.set(NodeId::new(2, 0), Layout::ROW_GAP, Length::points(10.0));
            tx.set(NodeId::new(2, 0), Layout::COLUMN_GAP, Length::points(10.0));
            tx.set(
                NodeId::new(2, 0),
                Layout::FLEX_DIRECTION,
                FlexDirection::Column,
            );
            tx.set(NodeId::new(2, 0), Visual::BACKGROUND, Rgba::rgb(15, 23, 42));
            if self.has_custom_listener {
                tx.edit::<Interaction>(NodeId::new(2, 0))
                    .listeners(EventSet::one(InteractionEvent::KeyDown));
            }

            for id in [10u32, 11, 12] {
                let nid = NodeId::new(id, 0);
                tx.attach::<TextInput>(nid);
                tx.edit::<Interaction>(nid)
                    .focusable(true)
                    .captures_text_keys(true);
                tx.set(nid, Layout::WIDTH, Length::points(260.0));
                tx.set(nid, Layout::HEIGHT, Length::points(36.0));
                tx.set(nid, Layout::PADDING_LEFT, Length::points(10.0));
                tx.set(nid, Layout::PADDING_RIGHT, Length::points(10.0));
                tx.set(nid, Visual::BACKGROUND, Rgba::rgb(30, 41, 59));
                tx.set(nid, Typography::COLOR, Rgba::rgb(241, 245, 249));
                tx.set(nid, Typography::FONT_SIZE, 14.0);
            }
            tx.set(
                NodeId::new(10, 0),
                Visual::BORDER_COLOR,
                Rgba::rgb(71, 85, 105),
            );
            tx.set(NodeId::new(10, 0), Visual::BORDER_WIDTH, 1.0);
            tx.set(NodeId::new(10, 0), Visual::BORDER_RADIUS, 6.0);
            tx.set_str(NodeId::new(10, 0), TextInput::PLACEHOLDER, "Search...");
            tx.edit::<Interaction>(NodeId::new(10, 0)).listeners(
                EventSet::one(InteractionEvent::Focus)
                    .with(InteractionEvent::Blur)
                    .with(InteractionEvent::KeyDown),
            );
            tx.edit::<TextInput>(NodeId::new(10, 0)).listeners(
                EventSet::one(TextInputEvent::Change)
                    .with(TextInputEvent::Submit)
                    .with(TextInputEvent::SelectionChange),
            );

            tx.set(NodeId::new(11, 0), Visual::BORDER_RADIUS, 6.0);
            tx.set(NodeId::new(11, 0), TextInput::SECURE, true);
            tx.edit::<Interaction>(NodeId::new(11, 0))
                .listeners(EventSet::one(InteractionEvent::Focus).with(InteractionEvent::Blur));
            tx.edit::<TextInput>(NodeId::new(11, 0))
                .listeners(EventSet::one(TextInputEvent::Change));

            // Node 12: an uncontrolled multiline input (`<textarea>`) with a `KeyDown` listener.
            tx.edit::<TextInput>(NodeId::new(12, 0)).multiline(true).listeners(
                EventSet::one(TextInputEvent::Change).with(TextInputEvent::Submit),
            );
            tx.edit::<Interaction>(NodeId::new(12, 0))
                .listeners(EventSet::one(InteractionEvent::KeyDown));
            tx.edit::<Layout>(NodeId::new(12, 0)).listeners(EventSet::one(LayoutEvent::Layout));

            tx.set_children(
                NodeId::new(2, 0),
                &[NodeId::new(10, 0), NodeId::new(11, 0), NodeId::new(12, 0)],
            );
            tx.set_children(NodeId::ROOT, &[NodeId::new(2, 0)]);
            self.initialized = true;
        }
        tx.set_str(NodeId::new(10, 0), TextInput::VALUE, &self.title_value);
        tx.set(NodeId::new(10, 0), TextInput::VALUE_GEN, self.title_value_gen);
        tx.set(
            NodeId::new(10, 0),
            TextInput::SELECTION_START,
            self.title_selection.anchor,
        );
        tx.set(
            NodeId::new(10, 0),
            TextInput::SELECTION_END,
            self.title_selection.focus,
        );
        tx.set(
            NodeId::new(10, 0),
            TextInput::SELECTION_GEN,
            self.title_selection_gen,
        );
        tx.set_str(NodeId::new(11, 0), TextInput::VALUE, &self.password_value);
        tx.set(NodeId::new(12, 0), Layout::HEIGHT, Length::points(self.notes_height));
        tx.edit::<TextInput>(NodeId::new(12, 0)).max_length(self.notes_max_length);
        tx.commit_into(&mut self.changes);
        self.frame_buf.clear();
        self.encoder
            .encode(&self.store, &self.changes, &mut self.frame_buf);
        &self.frame_buf
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut handled = false;
        for ev in events.iter() {
            if ev.layout_event() == Some(LayoutEvent::Layout) {
                self.layout_events.push((ev.node(), ev.height()));
            } else if let Some(ie) = ev.interaction() {
                match ie {
                    InteractionEvent::Focus => {
                        self.focus_log.push((ev.node(), "focus"));
                        handled = true;
                    }
                    InteractionEvent::Blur => {
                        self.focus_log.push((ev.node(), "blur"));
                        handled = true;
                    }
                    InteractionEvent::KeyDown => {
                        let shorthand = format_keydown_shorthand(
                            ev.key(),
                            ev.meta(),
                            ev.ctrl(),
                            ev.shift(),
                            ev.alt(),
                        );
                        let listened = self.listens_key_down(ev.node());
                        self.key_outcome = if !listened {
                            KeyOutcome::Unconsumed
                        } else if self.prevent_default_keys.contains(&shorthand.as_str()) {
                            KeyOutcome::DefaultPrevented
                        } else {
                            KeyOutcome::Consumed
                        };
                        self.keydowns.push((ev.node(), shorthand));
                        handled |= listened;
                        if listened && self.grow_notes_on_key {
                            self.notes_height += 20.0;
                        }
                    }
                    _ => {}
                }
            } else if let Some(te) = text_input_event(&ev) {
                match te {
                    TextInputEvent::Change => {
                        let text = ev.text().to_owned();
                        if let Some(sel) = text_input_selection(&ev) {
                            self.selection_changes.push((ev.node(), sel));
                        }
                        if ev.node() == NodeId::new(10, 0) {
                            self.title_value = text.clone();
                            handled = true;
                        } else if ev.node() == NodeId::new(11, 0) {
                            self.password_value = text.clone();
                            handled = true;
                        }
                        self.text_changes.push((ev.node(), text));
                    }
                    TextInputEvent::SelectionChange => {
                        if let Some(sel) = text_input_selection(&ev) {
                            self.selection_changes.push((ev.node(), sel));
                            handled = true;
                        }
                    }
                    TextInputEvent::Submit => {
                        self.submits.push((ev.node(), ev.text().to_owned()));
                        handled = true;
                    }
                    _ => {}
                }
            }
        }
        handled
    }

    fn take_key_outcome(&mut self) -> KeyOutcome {
        std::mem::take(&mut self.key_outcome)
    }

    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
        false
    }

    fn reload(
        &mut self,
        _new_dylib_path: &Path,
        _surface_id: SurfaceId,
        _generation: u64,
        _base_generation: u64,
        _place_remap: &[u8],
    ) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

pub fn new_text_session(
    has_custom_listener: bool,
) -> (DesktopSession<MockTextInputApp>, TextInputSkiaSystem) {
    let viewport = Viewport {
        width: 320.0,
        height: 220.0,
        scale_factor: 1.0,
    };
    let ti = TextInputSkiaSystem::new();
    let mut session = DesktopSession::new(
        MockTextInputApp::new(has_custom_listener),
        SurfaceId::ROOT,
        viewport,
        ColorRgba::BLACK,
        false,
    )
    .with_text_exchange(Box::new(InMemoryTextExchange::new()));
    session.backend_mut().register_table_system(ti.clone());
    session.render_and_rasterize().expect("initial desktop render");
    (session, ti)
}
