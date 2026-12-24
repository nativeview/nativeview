//! Zero-allocation steady-state verification (`CountingAlloc == 0`) for [`RetainedEditHost`]
//! dispatch and [`RetainedTableRegistry::prepare_commit`].

use std::sync::atomic::{AtomicBool, Ordering};

use nativeview_abi::{EventBatchBuf, EventFlags, NodeId, SurfaceId, TimestampUs};
use nativeview_compositor::{
    CompositorTableSystem, EditHostBackend, RetainedEditHost, RetainedTableRegistry,
};
use nativeview_engine::{LayoutRect, TextExchange};
use nativeview_layout::{
    A11yEditOp, EditCtx, EditHandler, EditImeEvent, EditKeyInput, EditKeyOutcome, EditOutcome,
    TextMeasurer, TextStyle,
};
use nativeview_store::{ChangeSet, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::TextContent;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

struct NoopMeasurer;
impl TextMeasurer for NoopMeasurer {
    fn measure(&self, _text: &str, style: &TextStyle<&str>, _max_width: Option<f32>) -> (f32, f32) {
        (8.0, style.font_size)
    }
}

struct NoopClipboard;
impl TextExchange for NoopClipboard {
    fn get_text(&mut self) -> Option<String> {
        None
    }
    fn set_text(&mut self, _text: &str) -> bool {
        true
    }
}

struct ZeroAllocEditor {
    slot: TableSlot,
    dragging: AtomicBool,
}

impl EditHandler for ZeroAllocEditor {
    fn handles_node(&self, store: &NodeStore, node: NodeId) -> bool {
        store.node_tables(node).contains(self.slot)
    }
    fn on_focus_changed(&self, _: &NodeStore, _: Option<NodeId>, _: Option<NodeId>) {}
    fn on_commit_sync(&self, _: &NodeStore, _: NodeId) {}
    fn reset_edit_state(&self) {}
    fn node_value(&self, _: &NodeStore, _: NodeId) -> Option<String> {
        None
    }
    fn selection_bytes(&self, _: NodeId) -> Option<(usize, usize)> {
        Some((0, 0))
    }
    fn selected_text(&self, _: &NodeStore, _: NodeId) -> Option<String> {
        None
    }
    fn is_composing(&self) -> bool {
        false
    }
    fn cancel_composition(&self, _: NodeId, _: SurfaceId, _: TimestampUs, _: &mut EventBatchBuf) -> bool {
        false
    }
    fn ime_cursor_rect(
        &self,
        _: &NodeStore,
        _: NodeId,
        visual_rect: LayoutRect,
        _: f32,
        _: &dyn TextMeasurer,
    ) -> Option<LayoutRect> {
        Some(visual_rect)
    }
    fn handle_ime(&self, _: &mut EditCtx<'_>, _: NodeId, _: EditImeEvent<'_>) -> EditOutcome {
        EditOutcome { handled: true, visual_changed: true }
    }
    fn handle_key(
        &self,
        _: &mut EditCtx<'_>,
        _: NodeId,
        _: LayoutRect,
        _: EditKeyInput<'_>,
        _: &mut dyn TextExchange,
    ) -> EditKeyOutcome {
        EditKeyOutcome::Consumed { visual_changed: true }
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
        true
    }
    fn handle_pointer_move(
        &self,
        _: &mut EditCtx<'_>,
        focused: Option<NodeId>,
        _: f32,
        _: f32,
        _: Option<LayoutRect>,
    ) -> Option<NodeId> {
        self.dragging.load(Ordering::Relaxed).then_some(focused?)
    }
    fn clear_pointer_drag(&self) {
        self.dragging.store(false, Ordering::Relaxed);
    }
    fn is_dragging_selection(&self) -> bool {
        self.dragging.load(Ordering::Relaxed)
    }
    fn handle_a11y_edit(
        &self,
        _: &mut EditCtx<'_>,
        _: NodeId,
        _: A11yEditOp<'_>,
    ) -> Option<EditOutcome> {
        Some(EditOutcome { handled: true, visual_changed: true })
    }
}

impl CompositorTableSystem for ZeroAllocEditor {
    fn slot(&self) -> TableSlot {
        self.slot
    }
    fn edit_handler(&self) -> Option<&dyn EditHandler> {
        Some(self)
    }
}

struct WarmHost {
    focused: Option<NodeId>,
    registry: RetainedTableRegistry<ZeroAllocEditor>,
    measurer: NoopMeasurer,
    rect: LayoutRect,
    invalidations: u32,
}

impl EditHostBackend for WarmHost {
    type System = ZeroAllocEditor;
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
        Some(self.rect)
    }
    fn invalidate_edit_node_paint(&mut self, _: &NodeStore, _: NodeId) {
        self.invalidations += 1;
    }
}

#[test]
fn retained_edit_host_and_prepare_commit_allocate_zero_in_steady_state() {
    let (_, probe) = count_allocs(|| std::hint::black_box(Vec::<u64>::with_capacity(8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe heap allocs");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<TextContent>(node).text("warm");
        tx.commit_into(&mut changes);
        node
    };
    let mut registry = RetainedTableRegistry::new();
    registry.register(ZeroAllocEditor {
        slot: TextContent::slot(),
        dragging: AtomicBool::new(false),
    });

    let mut host = WarmHost {
        focused: Some(node),
        registry,
        measurer: NoopMeasurer,
        rect: LayoutRect { x: 0.0, y: 0.0, width: 120.0, height: 28.0 },
        invalidations: 0,
    };
    let mut clip = NoopClipboard;
    let mut events = EventBatchBuf::with_capacity(8, 128);
    let mut epochs = vec![0u64; node.index() + 4];
    let mut dirty = Vec::with_capacity(16);

    // Warm one pass.
    host.registry
        .prepare_commit(&store, &changes, &mut epochs, &mut dirty, true);
    dirty.clear();

    let (_, allocs) = count_allocs(|| {
        assert!(host.is_editable_node(&store, node));
        assert!(host.ime_cursor_rect(&store).is_some());
        let _ = host.handle_focused_key(
            &store,
            SurfaceId::ROOT,
            TimestampUs(1),
            EditKeyInput { key: "a", code: "KeyA", text: Some("a"), flags: EventFlags::EMPTY },
            &mut clip,
            &mut events,
        );
        let _ = host.handle_focused_ime(
            &store,
            SurfaceId::ROOT,
            TimestampUs(2),
            EditImeEvent::Commit("b"),
            &mut events,
        );
        let _ = host.handle_focused_pointer_down(
            &store,
            SurfaceId::ROOT,
            TimestampUs(3),
            Some(node),
            12.0,
            10.0,
            1,
            &mut events,
        );
        let _ = host.handle_focused_pointer_move(
            &store,
            SurfaceId::ROOT,
            TimestampUs(4),
            24.0,
            10.0,
            &mut events,
        );
        host.clear_focused_pointer_drag();
        let _ = host.handle_a11y_edit(
            &store,
            SurfaceId::ROOT,
            TimestampUs(5),
            node,
            A11yEditOp::SetValue("x"),
            &mut events,
        );
        dirty.clear();
        host.registry
            .prepare_commit(&store, &changes, &mut epochs, &mut dirty, true);
    });
    assert_eq!(allocs, 0, "steady-state RetainedEditHost + prepare_commit must allocate 0 bytes");
    assert_eq!(host.invalidations, 5);
}
