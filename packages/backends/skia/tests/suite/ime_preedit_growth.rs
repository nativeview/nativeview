//! Integration tests for Skia rich-field IME composition growth and cleanup across
//! cancel -> blur, `on_commit_sync` composition reset, and removed composing child nodes.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_skia::{
    CompositorTableSystem, PluginCanvas, SceneDirtyKind, SkiaBackend, SkiaTableSystem,
};
use nativeview_compositor::RetainedEditHost;
use nativeview_engine::{LayoutRect, StoreBackend, TextExchange, Viewport};
use nativeview_layout::{
    A11yEditOp, AvailableSpace, EditCtx, EditHandler, EditImeEvent, EditKeyInput, EditKeyOutcome,
    EditOutcome, LeafMeasureContext, LeafMeasureHook, Size, TextMeasurer, TextStyle,
};
use nativeview_store::{ChangeSet, Length, NodeStore, NvTable, TableSlot};
use nativeview_tables::interaction::FocusModality;
use nativeview_tables::tables::{
    register_core_tables, Interaction, Layout, OverflowWrap, Visual, WhiteSpace,
};
use nativeview_store::Rgba;

struct MockRichFieldHook {
    committed: &'static str,
}

impl LeafMeasureHook for MockRichFieldHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let style = TextStyle {
            font_size: 16.0,
            white_space: WhiteSpace::PreWrap,
            overflow_wrap: OverflowWrap::BreakWord,
            ..TextStyle::default()
        };
        let room = match ctx.available_space.width {
            AvailableSpace::Definite(w) => Some(w.max(1.0)),
            _ => ctx.known_dimensions.width.map(|w| w.max(1.0)),
        };
        let layout = ctx.text_measurer.text_layout(self.committed, &style, &[], room);
        let width = layout
            .clusters
            .iter()
            .map(|c| c.x + c.width)
            .fold(0.0f32, f32::max)
            .ceil()
            + 2.0;
        let height = layout
            .lines
            .last()
            .map_or(20.0, |l| (l.y + l.height).ceil());
        Some(Size {
            width: room.map_or(width, |r| width.min(r)),
            height,
        })
    }
}

struct MockImeEditHandler {
    owner: NodeId,
    caret_child: Option<NodeId>,
    composing: AtomicBool,
    reset_on_commit_sync: AtomicBool,
    caret: Mutex<usize>,
}

impl EditHandler for MockImeEditHandler {
    fn handles_node(&self, _store: &NodeStore, node: NodeId) -> bool {
        node == self.owner
    }
    fn caret_node(&self, node: NodeId) -> Option<NodeId> {
        (node == self.owner).then_some(self.caret_child.unwrap_or(self.owner))
    }
    fn on_focus_changed(&self, _: &NodeStore, _: Option<NodeId>, _: Option<NodeId>) {
        self.composing.store(false, Ordering::Relaxed);
    }
    fn on_commit_sync(&self, _: &NodeStore, _: NodeId) {
        if self.reset_on_commit_sync.swap(false, Ordering::Relaxed) {
            self.composing.store(false, Ordering::Relaxed);
        }
    }
    fn reset_edit_state(&self) {
        self.composing.store(false, Ordering::Relaxed);
    }
    fn node_value(&self, _: &NodeStore, _: NodeId) -> Option<String> { None }
    fn selection_bytes(&self, node: NodeId) -> Option<(usize, usize)> {
        let target = self.caret_child.unwrap_or(self.owner);
        let c = *self.caret.lock().expect("caret lock");
        (node == target).then_some((c, c))
    }
    fn selected_text(&self, _: &NodeStore, _: NodeId) -> Option<String> { None }
    fn is_composing(&self) -> bool {
        self.composing.load(Ordering::Relaxed)
    }
    fn cancel_composition(&self, node: NodeId, _: SurfaceId, _: TimestampUs, _: &mut EventBatchBuf) -> bool {
        node == self.owner && self.composing.swap(false, Ordering::Relaxed)
    }
    fn ime_cursor_rect(&self, _: &NodeStore, _: NodeId, r: LayoutRect, _: f32, _: &dyn TextMeasurer) -> Option<LayoutRect> {
        Some(r)
    }
    fn handle_ime(&self, _: &mut EditCtx<'_>, node: NodeId, event: EditImeEvent<'_>) -> EditOutcome {
        if node != self.owner {
            return EditOutcome::default();
        }
        match event {
            EditImeEvent::Preedit { text, .. } => {
                self.composing.store(!text.is_empty(), Ordering::Relaxed);
                EditOutcome { handled: true, visual_changed: true }
            }
            EditImeEvent::Commit(_) | EditImeEvent::Disabled => {
                self.composing.store(false, Ordering::Relaxed);
                EditOutcome { handled: true, visual_changed: true }
            }
            EditImeEvent::Enabled => EditOutcome { handled: true, visual_changed: false },
        }
    }
    fn handle_key(&self, _: &mut EditCtx<'_>, _: NodeId, _: LayoutRect, _: EditKeyInput<'_>, _: &mut dyn TextExchange) -> EditKeyOutcome {
        EditKeyOutcome::Ignored
    }
    fn handle_pointer_down(&self, _: &mut EditCtx<'_>, _: NodeId, _: f32, _: f32, _: LayoutRect, _: u32) -> bool { false }
    fn handle_pointer_move(&self, _: &mut EditCtx<'_>, _: Option<NodeId>, _: f32, _: f32, _: Option<LayoutRect>) -> Option<NodeId> { None }
    fn clear_pointer_drag(&self) {}
    fn is_dragging_selection(&self) -> bool { false }
    fn handle_a11y_edit(&self, _: &mut EditCtx<'_>, _: NodeId, _: A11yEditOp<'_>) -> Option<EditOutcome> { None }
}

struct MockRichSystem {
    slot: TableSlot,
    handler: Arc<MockImeEditHandler>,
}

impl CompositorTableSystem for MockRichSystem {
    fn slot(&self) -> TableSlot { self.slot }
    fn edit_handler(&self) -> Option<&dyn EditHandler> {
        Some(self.handler.as_ref())
    }
}

impl SkiaTableSystem for MockRichSystem {
    fn paint(&self, _: &NodeStore, _: NodeId, _: &PluginCanvas<'_>) -> bool { false }
    fn measure_hook(&self) -> Option<Arc<dyn LeafMeasureHook>> {
        Some(Arc::new(MockRichFieldHook { committed: "Hi" }))
    }
}

const LONG_CJK_PREEDIT: &str = " これは複数行に折り返される長い日本語の未確定テキストです";

#[test]
fn skia_rich_field_grows_during_ime_preedit_and_shrinks_on_disabled_blur_commit_sync_and_child_removal() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut ch = ChangeSet::default();
    let (owner, field) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(120.0))
            .height(Length::points(300.0));
        let owner = tx.create();
        let f = tx.create();
        tx.set_children(NodeId::ROOT, &[owner]);
        tx.set_children(owner, &[f]);
        tx.edit::<Layout>(owner).width(Length::points(100.0));
        tx.edit::<Layout>(f).width(Length::points(100.0));
        tx.edit::<Interaction>(owner).focusable(true);
        tx.edit::<Interaction>(f);
        tx.commit_into(&mut ch);
        (owner, f)
    };
    let handler = Arc::new(MockImeEditHandler {
        owner,
        caret_child: Some(field),
        composing: AtomicBool::new(false),
        reset_on_commit_sync: AtomicBool::new(false),
        caret: Mutex::new(2),
    });
    let mut backend = SkiaBackend::new();
    backend.register_table_system(MockRichSystem {
        slot: Interaction::slot(),
        handler: Arc::clone(&handler),
    });
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 120.0, height: 300.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &ch).expect("initial commit");
    backend.set_focused_node(&store, Some(owner));

    let base_h = backend.layout_of(field).expect("base rect").height;
    assert!(base_h > 0.0);

    // 1. Preedit wraps -> grows immediately without any NodeStore commit, Disabled -> shrinks.
    let mut events = EventBatchBuf::new();
    let out = backend.handle_focused_ime(
        &store,
        SurfaceId::ROOT,
        TimestampUs(100),
        EditImeEvent::Preedit { text: LONG_CJK_PREEDIT, cursor: None },
        &mut events,
    );
    assert!(out.handled);
    let composing_h = backend.layout_of(field).expect("composing rect").height;
    assert!(composing_h > base_h + 10.0, "base={base_h}, composing={composing_h}");

    let _ = backend.handle_focused_ime(
        &store,
        SurfaceId::ROOT,
        TimestampUs(150),
        EditImeEvent::Disabled,
        &mut events,
    );
    let restored_h = backend.layout_of(field).expect("restored rect").height;
    assert!((restored_h - base_h).abs() < 1.0, "base={base_h}, restored={restored_h}");

    // 2. cancel_focused_composition(&self) followed by blur must shrink field back to base_h!
    let _ = backend.handle_focused_ime(
        &store,
        SurfaceId::ROOT,
        TimestampUs(200),
        EditImeEvent::Preedit { text: LONG_CJK_PREEDIT, cursor: None },
        &mut events,
    );
    assert!(backend.layout_of(field).expect("grown 2").height > base_h + 10.0);
    assert!(backend.cancel_focused_composition(owner, SurfaceId::ROOT, TimestampUs(210), &mut events));
    backend.set_focused_node_with_modality(&store, None, FocusModality::Pointer);
    let after_blur_h = backend.layout_of(field).expect("after blur").height;
    assert!(
        (after_blur_h - base_h).abs() < 1.0,
        "cancel_focused_composition -> blur must shrink field (base={base_h}, got={after_blur_h})"
    );

    // 3. on_commit_sync resetting composition state must shrink field during commit()!
    backend.set_focused_node(&store, Some(owner));
    let _ = backend.handle_focused_ime(
        &store,
        SurfaceId::ROOT,
        TimestampUs(300),
        EditImeEvent::Preedit { text: LONG_CJK_PREEDIT, cursor: None },
        &mut events,
    );
    assert!(backend.layout_of(field).expect("grown 3").height > base_h + 10.0);
    handler.reset_on_commit_sync.store(true, Ordering::Relaxed);
    let mut empty_ch = ChangeSet::default();
    {
        let tx = store.tx();
        tx.commit_into(&mut empty_ch);
    }
    let sync_stats = backend.commit(&store, &empty_ch).expect("commit sync reset");
    assert_eq!(backend.focused_node(), Some(owner), "owner must remain focused across Unchanged commit");
    assert_eq!(
        backend.last_commit_dirty_kind(),
        SceneDirtyKind::LayoutOrTree,
        "empty-changeset preedit shrink must promote commit dirty kind to LayoutOrTree"
    );
    assert!(
        sync_stats.mutation_count > 0,
        "empty-changeset preedit shrink must report non-zero mutation_count"
    );
    let after_sync_h = backend.layout_of(field).expect("after commit_sync").height;
    assert!(
        (after_sync_h - base_h).abs() < 1.0,
        "on_commit_sync clearing composition must shrink field (base={base_h}, got={after_sync_h})"
    );

    // 4. Removing the composing caret child while owner stays focused cleans up preedit cleanly.
    let out4 = backend.handle_focused_ime(
        &store,
        SurfaceId::ROOT,
        TimestampUs(400),
        EditImeEvent::Preedit { text: LONG_CJK_PREEDIT, cursor: None },
        &mut events,
    );
    assert!(out4.handled);
    assert!(backend.layout_of(field).expect("grown 4").height > base_h + 10.0);
    let mut rm_ch = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.set_children(owner, &[]);
        tx.remove(field);
        tx.commit_into(&mut rm_ch);
    }
    backend.commit(&store, &rm_ch).expect("commit remove child");
    assert_eq!(backend.focused_node(), Some(owner), "owner must stay focused when caret child is removed");
    assert!(backend.layout_of(field).is_none(), "removed field should no longer have layout");
}

#[test]
fn skia_commit_preserves_concurrent_sibling_chunk_shift_when_preedit_clears() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut ch = ChangeSet::default();
    let (owner, field, sibling) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(240.0))
            .height(Length::points(300.0));
        let owner = tx.create();
        let f = tx.create();
        let sib = tx.create();
        tx.set_children(NodeId::ROOT, &[owner, sib]);
        tx.set_children(owner, &[f]);
        tx.edit::<Layout>(owner).width(Length::points(100.0));
        tx.edit::<Layout>(f).width(Length::points(100.0));
        tx.edit::<Interaction>(owner).focusable(true);
        tx.edit::<Interaction>(f);
        tx.edit::<Layout>(sib)
            .width(Length::points(40.0))
            .height(Length::points(24.0))
            .margin_left(Length::points(0.0));
        tx.edit::<Visual>(sib).background(Rgba::rgb(20, 120, 220));
        tx.commit_into(&mut ch);
        (owner, f, sib)
    };
    let handler = Arc::new(MockImeEditHandler {
        owner,
        caret_child: Some(field),
        composing: AtomicBool::new(false),
        reset_on_commit_sync: AtomicBool::new(false),
        caret: Mutex::new(2),
    });
    let mut backend = SkiaBackend::new();
    backend.register_table_system(MockRichSystem {
        slot: Interaction::slot(),
        handler: Arc::clone(&handler),
    });
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 240.0, height: 300.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &ch).expect("initial commit");
    backend.set_focused_node(&store, Some(owner));

    let base_h = backend.layout_of(field).expect("base rect").height;
    let sib_x_before = backend
        .scene()
        .chunk_visual_bounds(sibling)
        .expect("sibling chunk before")
        .x;

    // Grow field with active IME preedit.
    let mut events = EventBatchBuf::new();
    let out = backend.handle_focused_ime(
        &store,
        SurfaceId::ROOT,
        TimestampUs(100),
        EditImeEvent::Preedit { text: LONG_CJK_PREEDIT, cursor: None },
        &mut events,
    );
    assert!(out.handled);
    assert!(backend.layout_of(field).expect("grown rect").height > base_h + 10.0);

    // In ONE commit, shift sibling's margin_left by +40 AND clear composition via on_commit_sync.
    // sync_scene_for_commit must see the sibling's changed_rects() BEFORE preedit relayout runs!
    handler.reset_on_commit_sync.store(true, Ordering::Relaxed);
    let mut sib_ch = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(sibling).margin_left(Length::points(40.0));
        tx.commit_into(&mut sib_ch);
    }
    let stats = backend.commit(&store, &sib_ch).expect("concurrent shift + preedit clear");
    assert_eq!(backend.last_commit_dirty_kind(), SceneDirtyKind::LayoutOrTree);
    assert!(stats.mutation_count > 0);
    let after_h = backend.layout_of(field).expect("shrunk field").height;
    assert!((after_h - base_h).abs() < 1.0, "field must shrink back (base={base_h}, got={after_h})");
    let sib_bounds = backend
        .scene()
        .chunk_visual_bounds(sibling)
        .expect("sibling chunk after");
    assert!(
        (sib_bounds.x - (sib_x_before + 40.0)).abs() < 1.0,
        "concurrent sibling chunk must move by +40 (before={sib_x_before}, got={})",
        sib_bounds.x
    );
}
