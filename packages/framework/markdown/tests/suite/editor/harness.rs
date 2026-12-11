//! Headless `MarkdownInput` harness: host events in, text-input row and a11y state out.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, NV_POINTER_TYPE_MOUSE,
    NodeId, PointerEventInput, SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_markdown::{MarkdownInput, TextSelection, markdown_shortcut_modifier};
use nativeview_store::NodeStore;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Accessibility, AccessibilityRef, AriaRelations, TextContent};
use nativeview_text_input::{TextInput as TextInputTable, TextInputEventBufExt};
use nativeview_ui::{AppBrand, Appearance, ThemeConfig, ThemeProvider};
use nativeview_view::{ReactiveSurface, View};

pub(super) type Log = Rc<RefCell<Vec<String>>>;

pub(super) struct Harness {
    surface: ReactiveSurface,
    backend: HeadlessBackend,
    frame: u64,
    ts: u64,
}

impl Harness {
    pub(super) fn new<V: View + 'static>(build: impl Fn() -> V + 'static) -> Self {
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::LIGHT);
            ThemeProvider::new().theme(theme).children(build())
        });
        let mut h = Self {
            surface,
            backend: HeadlessBackend::new(),
            frame: 0,
            ts: 0,
        };
        h.commit();
        h
    }

    pub(super) fn commit(&mut self) {
        self.frame += 1;
        self.surface
            .commit_to(FrameId(self.frame), &mut self.backend)
            .expect("commit");
    }

    pub(super) fn run<R>(&self, f: impl FnOnce() -> R) -> R {
        self.surface.run_in_runtime(f)
    }

    pub(super) fn store(&self) -> &NodeStore {
        self.surface.store()
    }

    pub(super) fn id(&self, test_id: &str) -> NodeId {
        let id = self.store().get_by_test_id(test_id);
        assert!(id.is_ok(), "missing test_id `{test_id}`");
        id.expect("checked above")
    }

    pub(super) fn dispatch(&mut self, fill: impl FnOnce(&mut EventBatchBuf, NodeId, TimestampUs)) {
        self.ts += 10;
        let ta = self.id("ed-textarea");
        let mut batch = EventBatchBuf::with_capacity(2, 128);
        fill(&mut batch, ta, TimestampUs(self.ts));
        self.surface.dispatch_events(batch.as_validated());
        self.commit();
    }

    pub(super) fn select(&mut self, s: TextSelection) {
        self.dispatch(|b, n, ts| b.push_selection_change(SurfaceId::ROOT, n, ts, s));
    }

    pub(super) fn type_text(&mut self, text: &str, s: TextSelection) {
        self.dispatch(|b, n, ts| {
            b.push_text_change_with_selection(SurfaceId::ROOT, n, ts, text, s)
        });
    }

    pub(super) fn key(&mut self, key: &'static str, flags: EventFlags) {
        self.dispatch(|b, node, timestamp| {
            b.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node,
                timestamp,
                key,
                code: key,
                flags,
                key_code: 0,
            });
        });
    }

    /// A mouse pointer entering `test_id`.
    pub(super) fn pointer_enter(&mut self, test_id: &str) {
        self.pointer(
            test_id,
            NV_POINTER_TYPE_MOUSE,
            &[InteractionEvent::PointerEnter],
            false,
        );
    }

    /// A complete `pointer_type` tap on `test_id` across host frames: enter, down, then up with
    /// the host-recognized press.
    pub(super) fn tap(&mut self, test_id: &str, pointer_type: u8) {
        use InteractionEvent::{PointerDown, PointerEnter, PointerUp};
        self.pointer(
            test_id,
            pointer_type,
            &[PointerEnter, PointerDown, PointerUp],
            true,
        );
    }

    /// `events` from a `pointer_type` pointer on `test_id`, one host frame each, all targeting
    /// the node resolved up front (as a host keeps the native view under the pointer); `press`
    /// joins the last event's frame.
    pub(super) fn pointer(
        &mut self,
        test_id: &str,
        pointer_type: u8,
        events: &[InteractionEvent],
        press: bool,
    ) {
        let node = self.id(test_id);
        for (i, &event) in events.iter().enumerate() {
            let mut batch = EventBatchBuf::with_capacity(2, 0);
            batch.push_pointer(PointerEventInput {
                surface: SurfaceId::ROOT,
                node,
                timestamp: TimestampUs::ZERO,
                event,
                x: 2.0,
                y: 2.0,
                pointer_id: 1,
                buttons: u16::from(event == InteractionEvent::PointerDown),
                pointer_type,
                primary: true,
                flags: EventFlags::EMPTY,
                norm: None,
            });
            if press && i + 1 == events.len() {
                batch.push_press(SurfaceId::ROOT, node, TimestampUs::ZERO, 2.0, 2.0);
            }
            self.surface.dispatch_events(batch.as_validated());
            self.commit();
        }
    }

    pub(super) fn press(&mut self, test_id: &str) {
        let id = self.id(test_id);
        let mut batch = EventBatchBuf::with_capacity(1, 0);
        batch.push_press(SurfaceId::ROOT, id, TimestampUs::ZERO, 2.0, 2.0);
        self.surface.dispatch_events(batch.as_validated());
        self.commit();
    }

    pub(super) fn row(&self) -> (String, TextSelection, u32, u32) {
        let r = self
            .store()
            .try_row::<TextInputTable>(self.id("ed-textarea"))
            .expect("text input row");
        (
            r.value().to_owned(),
            TextSelection::new(r.selection_start(), r.selection_end()),
            r.value_gen(),
            r.selection_gen(),
        )
    }

    pub(super) fn a11y(&self, test_id: &str) -> AccessibilityRef<'_> {
        self.store()
            .try_row::<Accessibility>(self.id(test_id))
            .expect("a11y row")
    }

    /// The node's `aria-controls` ID list (`None` when unset).
    pub(super) fn controls(&self, test_id: &str) -> Option<String> {
        let rel = self.a11y(test_id).relations();
        if rel.is_none() {
            return None;
        }
        let ids = self
            .store()
            .resource::<AriaRelations>(rel)?
            .controls()
            .to_owned();
        (!ids.is_empty()).then_some(ids)
    }

    /// Laid-out `(width, height)` of the node with `test_id` (or its parent with `parent`).
    pub(super) fn size(&self, test_id: &str, parent: bool) -> (f32, f32) {
        let mut id = self.id(test_id);
        if parent {
            id = self.store().parent(id).expect("parent");
        }
        let r = self.backend.layout_of(id).expect("laid out");
        (r.width, r.height)
    }

    pub(super) fn text_of(&self, test_id: &str) -> String {
        let mut out = String::new();
        let mut stack = vec![self.id(test_id)];
        while let Some(id) = stack.pop() {
            if let Some(t) = self.store().try_row::<TextContent>(id) {
                out.push_str(t.text());
                out.push('|');
            }
            stack.extend(self.store().children(id).iter().rev());
        }
        out
    }
}

pub(super) fn editor(initial: &str, log: &Log) -> MarkdownInput {
    let log = Rc::clone(log);
    MarkdownInput::new()
        .initial_value(initial.to_owned())
        .id_prefix("ed".to_owned())
        .on_change(move |v: String| log.borrow_mut().push(v))
}

/// An editor suggesting `alice`, `bob` and `carol` for `@` queries they start with.
pub(super) fn mention_editor(log: &Log) -> MarkdownInput {
    editor("", log).mention_provider(Some(Rc::new(|q: &str| {
        ["alice", "bob", "carol"]
            .into_iter()
            .filter(|n| n.starts_with(q))
            .map(str::to_owned)
            .collect()
    })))
}

pub(super) fn last(log: &Log) -> String {
    log.borrow().last().cloned().unwrap_or_default()
}

pub(super) fn primary() -> EventFlags {
    markdown_shortcut_modifier()
}
