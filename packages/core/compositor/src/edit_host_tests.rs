//! Unit tests for [`RetainedEditHost`] and [`RetainedTableRegistry::prepare_commit`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use nativeview_abi::{EventBatchBuf, EventFlags, NodeId, SurfaceId, TimestampUs};
use nativeview_engine::{LayoutRect, TextExchange};
use nativeview_layout::{
    A11yEditOp, EditCtx, EditHandler, EditImeEvent, EditKeyInput, EditKeyOutcome, EditOutcome,
    TextMeasurer, TextStyle,
};
use nativeview_store::{ChangeSet, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{BoxShadows, Layout, TextContent, Visual};

use super::{EditHostBackend, RetainedEditHost};
use crate::table_registry::{CompositorTableSystem, RetainedTableRegistry};

struct DummyMeasurer;
impl TextMeasurer for DummyMeasurer {
    fn measure(&self, text: &str, style: &TextStyle<&str>, _max_width: Option<f32>) -> (f32, f32) {
        (text.len() as f32 * style.font_size * 0.5, style.font_size)
    }
}

struct MemClipboard(String);
impl TextExchange for MemClipboard {
    fn get_text(&mut self) -> Option<String> {
        Some(self.0.clone())
    }
    fn set_text(&mut self, text: &str) -> bool {
        self.0 = text.to_owned();
        true
    }
}

/// Records what it was asked, and answers `changes` as the visual outcome of every edit.
struct MockEditor {
    slot: TableSlot,
    watched: TableSet,
    on_children: bool,
    wants_removals: bool,
    changes: AtomicBool,
    value: Mutex<String>,
    composing: AtomicBool,
    dragging: AtomicBool,
    prepared: Mutex<Vec<NodeId>>,
    removed: Mutex<Vec<NodeId>>,
}

impl MockEditor {
    fn new(slot: TableSlot) -> Self {
        Self {
            slot,
            watched: TableSet::default(),
            on_children: false,
            wants_removals: true,
            changes: AtomicBool::new(true),
            value: Mutex::new("hi".to_owned()),
            composing: AtomicBool::new(false),
            dragging: AtomicBool::new(false),
            prepared: Mutex::new(Vec::new()),
            removed: Mutex::new(Vec::new()),
        }
    }

    fn visual_changed(&self) -> bool {
        self.changes.load(Ordering::Relaxed)
    }

    fn outcome(&self) -> EditOutcome {
        EditOutcome { handled: true, visual_changed: self.visual_changed() }
    }
}

impl EditHandler for MockEditor {
    fn handles_node(&self, store: &NodeStore, node: NodeId) -> bool {
        store.node_tables(node).contains(self.slot)
    }
    fn on_focus_changed(&self, _: &NodeStore, _: Option<NodeId>, _: Option<NodeId>) {}
    fn on_commit_sync(&self, _: &NodeStore, _: NodeId) {}
    fn reset_edit_state(&self) {
        self.composing.store(false, Ordering::Relaxed);
        self.dragging.store(false, Ordering::Relaxed);
    }
    fn node_value(&self, _: &NodeStore, _: NodeId) -> Option<String> {
        Some(self.value.lock().unwrap().clone())
    }
    fn selection_bytes(&self, _: NodeId) -> Option<(usize, usize)> {
        Some((0, self.value.lock().unwrap().len()))
    }
    fn selected_text(&self, _: &NodeStore, _: NodeId) -> Option<String> {
        Some(self.value.lock().unwrap().clone())
    }
    fn is_composing(&self) -> bool {
        self.composing.load(Ordering::Relaxed)
    }
    fn cancel_composition(
        &self,
        _: NodeId,
        _: SurfaceId,
        _: TimestampUs,
        _: &mut EventBatchBuf,
    ) -> bool {
        self.composing.swap(false, Ordering::Relaxed)
    }
    fn ime_cursor_rect(
        &self,
        _: &NodeStore,
        _: NodeId,
        visual_rect: LayoutRect,
        scale_factor: f32,
        _: &dyn TextMeasurer,
    ) -> Option<LayoutRect> {
        Some(LayoutRect {
            x: visual_rect.x + scale_factor,
            y: visual_rect.y,
            width: 2.0,
            height: 16.0,
        })
    }
    fn handle_ime(&self, _: &mut EditCtx<'_>, _: NodeId, event: EditImeEvent<'_>) -> EditOutcome {
        match event {
            EditImeEvent::Preedit { .. } => self.composing.store(true, Ordering::Relaxed),
            EditImeEvent::Commit(text) => {
                self.composing.store(false, Ordering::Relaxed);
                self.value.lock().unwrap().push_str(text);
            }
            _ => {}
        }
        self.outcome()
    }
    fn handle_key(
        &self,
        _: &mut EditCtx<'_>,
        _: NodeId,
        _: LayoutRect,
        key: EditKeyInput<'_>,
        clipboard: &mut dyn TextExchange,
    ) -> EditKeyOutcome {
        match key.key {
            "c" => {
                clipboard.set_text(&self.value.lock().unwrap());
                EditKeyOutcome::Consumed { visual_changed: self.visual_changed() }
            }
            "Enter" => EditKeyOutcome::EmitOrFallbackKeydown { key: "Enter", visual_changed: self.visual_changed() },
            "Tab" => EditKeyOutcome::ForwardKeydown,
            _ => EditKeyOutcome::Ignored,
        }
    }
    fn handle_pointer_down(
        &self,
        _: &mut EditCtx<'_>,
        _: NodeId,
        _: f32,
        _: f32,
        _: LayoutRect,
        _: u32,
    ) -> bool {
        self.dragging.store(true, Ordering::Relaxed);
        self.visual_changed()
    }
    fn handle_pointer_move(
        &self,
        _: &mut EditCtx<'_>,
        focused: Option<NodeId>,
        _: f32,
        _: f32,
        visual_rect: Option<LayoutRect>,
    ) -> Option<NodeId> {
        visual_rect?;
        focused.filter(|_| self.dragging.load(Ordering::Relaxed))
    }
    fn clear_pointer_drag(&self) {
        self.dragging.store(false, Ordering::Relaxed);
    }
    fn is_dragging_selection(&self) -> bool {
        self.dragging.load(Ordering::Relaxed)
    }
    fn handle_a11y_edit(&self, _: &mut EditCtx<'_>, _: NodeId, op: A11yEditOp<'_>) -> Option<EditOutcome> {
        if let A11yEditOp::SetValue(v) | A11yEditOp::ReplaceSelectedText(v) = op {
            v.clone_into(&mut self.value.lock().unwrap());
        }
        Some(self.outcome())
    }
}

impl CompositorTableSystem for MockEditor {
    fn slot(&self) -> TableSlot {
        self.slot
    }
    fn watched_slots(&self) -> TableSet {
        self.watched
    }
    fn invalidates_on_children(&self) -> bool {
        self.on_children
    }
    fn may_handle_remove_node(&self) -> bool {
        self.wants_removals
    }
    fn prepare_batch(&self, _: &NodeStore, dirty: &[NodeId], _: &[NodeId]) {
        self.prepared.lock().unwrap().extend_from_slice(dirty);
    }
    fn remove_node(&self, node: NodeId) {
        self.removed.lock().unwrap().push(node);
    }
    fn edit_handler(&self) -> Option<&dyn EditHandler> {
        Some(self)
    }
}

struct MockHost {
    focused: Option<NodeId>,
    registry: RetainedTableRegistry<MockEditor>,
    measurer: DummyMeasurer,
    rect: Option<LayoutRect>,
    invalidated: Vec<NodeId>,
}

impl EditHostBackend for MockHost {
    type System = MockEditor;
    fn edit_focused_node(&self) -> Option<NodeId> {
        self.focused
    }
    fn edit_table_registry(&self) -> &RetainedTableRegistry<Self::System> {
        &self.registry
    }
    fn edit_text_measurer(&self) -> &dyn TextMeasurer {
        &self.measurer
    }
    fn edit_scale_factor(&self) -> f32 {
        2.0
    }
    fn edit_visual_rect_of(&self, _: &NodeStore, _: NodeId) -> Option<LayoutRect> {
        self.rect
    }
    fn invalidate_edit_node_paint(&mut self, _: &NodeStore, node: NodeId) {
        self.invalidated.push(node);
    }
}

const TS: TimestampUs = TimestampUs(1);
const ROOT: SurfaceId = SurfaceId::ROOT;

/// A focused editable node and a plain sibling.
struct Fixture {
    store: NodeStore,
    host: MockHost,
    editable: NodeId,
    plain: NodeId,
    events: EventBatchBuf,
}

impl Fixture {
    fn new() -> Self {
        let mut store = NodeStore::new();
        let (editable, plain) = {
            let mut tx = store.tx();
            let (editable, plain) = (tx.create(), tx.create());
            tx.set_children(NodeId::ROOT, &[editable, plain]);
            tx.edit::<TextContent>(editable).text("hi");
            tx.commit_into(&mut ChangeSet::default());
            (editable, plain)
        };
        let mut registry = RetainedTableRegistry::new();
        registry.register(MockEditor::new(TextContent::slot()));
        let host = MockHost {
            focused: Some(editable),
            registry,
            measurer: DummyMeasurer,
            rect: Some(LayoutRect { x: 10.0, y: 20.0, width: 100.0, height: 30.0 }),
            invalidated: Vec::new(),
        };
        Self { store, host, editable, plain, events: EventBatchBuf::new() }
    }

    fn editor(&self) -> &MockEditor {
        self.host.registry.get(TextContent::slot()).unwrap()
    }

    /// Runs `f` once with edits that change the visual and once without: only the first repaints
    /// the editable.
    fn repaints_only_on_change(&mut self, f: impl Fn(&mut Self)) {
        for changes in [true, false] {
            self.editor().changes.store(changes, Ordering::Relaxed);
            self.host.invalidated.clear();
            f(self);
            let expected: &[NodeId] = if changes { &[self.editable] } else { &[] };
            assert_eq!(self.host.invalidated, expected, "visual_changed = {changes}");
        }
    }

    fn key(&mut self, key: &str, clip: &mut MemClipboard) -> Option<EditKeyOutcome> {
        let input = EditKeyInput { key, code: "", text: None, flags: EventFlags::EMPTY };
        self.host.handle_focused_key(&self.store, ROOT, TS, input, clip, &mut self.events)
    }

    fn ime(&mut self, event: EditImeEvent<'_>) -> EditOutcome {
        self.host.handle_focused_ime(&self.store, ROOT, TS, event, &mut self.events)
    }

    fn paste(&mut self, text: &str) -> EditOutcome {
        self.host.handle_focused_paste(&self.store, ROOT, TS, text, &mut self.events)
    }

    fn a11y(&mut self, node: NodeId, op: A11yEditOp<'_>) -> Option<EditOutcome> {
        self.host.handle_a11y_edit(&self.store, ROOT, TS, node, op, &mut self.events)
    }

    fn down(&mut self, next_focus: Option<NodeId>) -> bool {
        self.host.handle_focused_pointer_down(&self.store, ROOT, TS, next_focus, 15.0, 25.0, 1, &mut self.events)
    }

    fn drag(&mut self) -> Option<NodeId> {
        self.host.handle_focused_pointer_move(&self.store, ROOT, TS, 25.0, 25.0, &mut self.events)
    }
}

#[test]
fn queries_answer_for_the_editable_only() {
    let f = Fixture::new();
    let (host, store) = (&f.host, &f.store);
    assert!(host.is_editable_node(store, f.editable) && !host.is_editable_node(store, f.plain));
    assert_eq!(host.editable_node_value(store, f.editable).as_deref(), Some("hi"));
    assert_eq!(host.editable_node_value(store, f.plain), None);
    assert_eq!(host.editable_selection_bytes(f.editable), Some((0, 2)));
    assert_eq!(host.editable_selection_bytes(f.plain), None);
    assert_eq!(host.focused_selected_text(store).as_deref(), Some("hi"));
    assert_eq!(host.ime_cursor_rect(store).unwrap().x, 12.0, "10 px rect + 2x scale factor");
}

#[test]
fn keys_repaint_on_visual_change_and_report_the_handlers_outcome() {
    let mut f = Fixture::new();
    f.repaints_only_on_change(|f| {
        let mut clip = MemClipboard(String::new());
        assert!(matches!(f.key("c", &mut clip), Some(EditKeyOutcome::Consumed { .. })));
        assert_eq!(clip.0, "hi");
    });
    f.repaints_only_on_change(|f| {
        let out = f.key("Enter", &mut MemClipboard(String::new()));
        assert!(matches!(out, Some(EditKeyOutcome::EmitOrFallbackKeydown { key: "Enter", .. })));
    });
    f.editor().changes.store(true, Ordering::Relaxed);
    f.host.invalidated.clear();
    let mut clip = MemClipboard(String::new());
    assert_eq!(f.key("Tab", &mut clip), Some(EditKeyOutcome::ForwardKeydown));
    assert_eq!(f.key("F5", &mut clip), Some(EditKeyOutcome::Ignored));
    assert!(f.host.invalidated.is_empty(), "a key the control did not take repaints nothing");
}

#[test]
fn ime_and_paste_repaint_on_visual_change() {
    let mut f = Fixture::new();
    f.repaints_only_on_change(|f| {
        assert!(f.ime(EditImeEvent::Preedit { text: "n", cursor: Some((0, 1)) }).handled);
        assert!(f.host.is_composing());
    });
    assert!(f.host.cancel_focused_composition(f.editable, ROOT, TS, &mut f.events));
    assert!(!f.host.is_composing());
    assert!(!f.host.cancel_focused_composition(f.editable, ROOT, TS, &mut f.events));
    f.repaints_only_on_change(|f| assert!(f.ime(EditImeEvent::Commit("!")).handled));
    assert_eq!(f.host.editable_node_value(&f.store, f.editable).as_deref(), Some("hi!!"));
    f.repaints_only_on_change(|f| assert!(f.paste("pasted").handled));
    assert_eq!(f.host.editable_node_value(&f.store, f.editable).as_deref(), Some("pasted"));
}

#[test]
fn accessibility_edits_reach_an_unfocused_control_and_no_other_node() {
    let mut f = Fixture::new();
    f.host.focused = None;
    f.repaints_only_on_change(|f| assert!(f.a11y(f.editable, A11yEditOp::SetValue("set")).unwrap().handled));
    assert_eq!(f.host.editable_node_value(&f.store, f.editable).as_deref(), Some("set"));
    f.host.invalidated.clear();
    assert_eq!(f.a11y(f.plain, A11yEditOp::SetValue("no")), None);
    assert!(f.host.invalidated.is_empty());
}

#[test]
fn pointer_drag_starts_on_the_focused_control_and_ends_on_a_miss() {
    let mut f = Fixture::new();
    assert_eq!(f.drag(), None, "no press yet");
    f.repaints_only_on_change(|f| {
        let _ = f.down(Some(f.editable));
    });
    assert!(f.host.is_dragging_selection());
    f.host.invalidated.clear();
    assert_eq!(f.drag(), Some(f.editable));
    assert_eq!(f.host.invalidated, [f.editable]);

    for (focused, next) in [(f.editable, Some(f.plain)), (f.editable, None), (f.plain, Some(f.plain))] {
        f.host.focused = Some(f.editable);
        let _ = f.down(Some(f.editable));
        f.host.focused = Some(focused);
        f.host.invalidated.clear();
        assert!(!f.down(next), "press on {next:?} while {focused:?} has focus");
        assert!(!f.host.is_dragging_selection(), "press on {next:?} ends the drag");
        assert!(f.host.invalidated.is_empty());
    }

    f.host.focused = Some(f.editable);
    let _ = f.down(Some(f.editable));
    f.host.clear_focused_pointer_drag();
    assert!(!f.host.is_dragging_selection());
}

#[test]
fn a_control_without_a_visual_rect_takes_no_pointer_and_keeps_its_drag() {
    let mut f = Fixture::new();
    let _ = f.down(Some(f.editable));
    f.host.rect = None;
    f.host.invalidated.clear();
    assert_eq!(f.host.ime_cursor_rect(&f.store), None);
    assert!(!f.down(Some(f.editable)));
    assert_eq!(f.drag(), None);
    assert!(f.host.is_dragging_selection(), "a frame without layout does not end the drag");
    assert!(f.host.invalidated.is_empty());
}

#[test]
fn nothing_happens_without_focus_or_with_a_removed_focused_node() {
    let mut f = Fixture::new();
    let mut tx = f.store.tx();
    tx.remove(f.editable);
    tx.commit_into(&mut ChangeSet::default());
    for focused in [None, Some(f.editable)] {
        f.host.focused = focused;
        assert!(!f.host.is_editable_node(&f.store, f.editable));
        assert_eq!(f.host.editable_node_value(&f.store, f.editable), None);
        assert_eq!(f.host.focused_selected_text(&f.store), None);
        assert_eq!(f.host.ime_cursor_rect(&f.store), None);
        assert_eq!(f.key("c", &mut MemClipboard(String::new())), None);
        assert_eq!(f.ime(EditImeEvent::Commit("x")), EditOutcome::default());
        assert_eq!(f.paste("x"), EditOutcome::default());
        assert_eq!(f.a11y(f.editable, A11yEditOp::SetValue("x")), None);
        assert!(!f.down(focused));
        assert_eq!(f.drag(), None);
        assert!(f.host.invalidated.is_empty(), "focused = {focused:?}");
    }
}

/// Runs `edit`, then `prepare_commit`; returns the sorted invalidated nodes.
fn prepare(
    store: &mut NodeStore,
    registry: &RetainedTableRegistry<MockEditor>,
    lifecycle: bool,
    edit: impl FnOnce(&mut nativeview_store::Transaction<'_>),
) -> Vec<NodeId> {
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    edit(&mut tx);
    tx.commit_into(&mut changes);
    let (mut epochs, mut dirty) = (Vec::new(), Vec::new());
    registry.prepare_commit(store, &changes, &mut epochs, &mut dirty, lifecycle);
    for id in &dirty {
        assert_ne!(epochs[id.index()], 0, "{id:?} is invalidated without a new epoch");
    }
    dirty.sort_unstable_by_key(|id| id.index());
    dirty.dedup();
    dirty
}

#[test]
fn a_commit_prepares_changed_rows_and_releases_detached_and_removed_nodes() {
    let mut f = Fixture::new();
    let (editable, plain, registry) = (f.editable, f.plain, &f.host.registry);
    let editor = registry.get(TextContent::slot()).unwrap();
    let dirty = prepare(&mut f.store, registry, false, |tx| {
        tx.edit::<TextContent>(editable).text("new");
    });
    assert_eq!(dirty, [editable]);
    assert_eq!(*editor.prepared.lock().unwrap(), [editable]);

    let dirty = prepare(&mut f.store, registry, false, |tx| tx.detach::<TextContent>(editable));
    assert_eq!(dirty, [editable]);
    assert_eq!(*editor.removed.lock().unwrap(), [editable]);

    assert!(prepare(&mut f.store, registry, false, |tx| tx.remove(plain)).is_empty());
    assert_eq!(*editor.removed.lock().unwrap(), [editable, plain]);
}

#[test]
fn created_and_removed_nodes_are_invalidated_only_on_request() {
    for lifecycle in [false, true] {
        let mut f = Fixture::new();
        let plain = f.plain;
        let mut created = NodeId::NULL;
        let dirty = prepare(&mut f.store, &f.host.registry, lifecycle, |tx| {
            created = tx.create();
            tx.remove(plain);
        });
        assert_eq!(dirty.contains(&created), lifecycle);
        assert_eq!(dirty.contains(&plain), lifecycle);
    }
}

#[test]
fn watched_tables_children_and_resources_invalidate_their_live_owners() {
    let mut store = NodeStore::new();
    let (owner, other) = {
        let mut tx = store.tx();
        let (owner, other) = (tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[owner, other]);
        for id in [owner, other] {
            tx.edit::<Layout>(id).flex_grow(1.0);
        }
        tx.set_resource(owner, Visual::BOX_SHADOWS, Some(&BoxShadows::new(Vec::new())));
        tx.commit_into(&mut ChangeSet::default());
        (owner, other)
    };
    let mut registry = RetainedTableRegistry::new();
    let mut editor = MockEditor::new(Visual::slot());
    editor.watched = TableSet::of([Layout::slot()]);
    editor.on_children = true;
    editor.wants_removals = false;
    registry.register(editor);

    let dirty = prepare(&mut store, &registry, false, |tx| {
        for id in [owner, other] {
            tx.edit::<Layout>(id).flex_grow(2.0);
        }
    });
    assert_eq!(dirty, [owner], "only a node of the plugin follows its watched table");

    let mut child = NodeId::NULL;
    let dirty = prepare(&mut store, &registry, false, |tx| {
        child = tx.create();
        tx.set_children(owner, &[child]);
    });
    assert_eq!(dirty, [owner]);
    let dirty = prepare(&mut store, &registry, false, |tx| {
        let grandchild = tx.create();
        tx.set_children(other, &[grandchild]);
    });
    assert!(dirty.is_empty(), "a parent without the plugin's table is left alone");

    let rid = store.row::<Visual>(owner).box_shadows();
    let mut changes = ChangeSet::default();
    changes.resources_defined.push(rid);
    let (mut epochs, mut dirty) = (Vec::new(), Vec::new());
    registry.prepare_commit(&store, &changes, &mut epochs, &mut dirty, false);
    assert_eq!(dirty, [owner], "an in-place resource update repaints its owner");

    assert!(prepare(&mut store, &registry, false, |tx| tx.remove(owner)).is_empty());
    let editor = registry.get(Visual::slot()).unwrap();
    assert!(editor.removed.lock().unwrap().is_empty(), "the plugin did not ask for removals");
}

#[test]
fn an_empty_registry_invalidates_nothing() {
    let mut f = Fixture::new();
    let editable = f.editable;
    let dirty = prepare(&mut f.store, &RetainedTableRegistry::new(), true, |tx| {
        tx.create();
        tx.edit::<TextContent>(editable).text("x");
    });
    assert!(dirty.is_empty());
}
