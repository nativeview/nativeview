//! TUI [`TuiTableSystem`] + [`EditHandler`] leaf adapter for `nv.text_input`
//! ([`TextInputTuiSystem`]).
//!
//! Renders single-line and multiline [`TextInput`] fields onto terminal cell grids with hardware
//! cursor anchoring (`CursorShape::Bar`), horizontal/vertical caret scrolling, reverse-video
//! selection, dimmed placeholders, password bullet masking (`•`), IME preedit underline, and
//! `nv.res.text_input_spans` inline styling, backed by the shared [`TextInputEditController`].
//!
//! ## Registration
//!
//! ```rust,no_run
//! use nativeview_backend_tui::TuiBackend;
//!
//! let mut backend = TuiBackend::new(80, 24);
//! nativeview_text_input_tui::register_on(&mut backend);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod paint;

use std::sync::Arc;

use nativeview_backend_tui::{
    default_control_watched_slots, CellMetrics, TuiBackend, TuiPaintPhase, TuiPainter,
    TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::CompositorTableSystem;
use nativeview_engine::editing::TextFocusState;
use nativeview_layout::{
    EditHandler, LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::TextContent;
use nativeview_text_input::editing::TextInputEditController;
use nativeview_text_input::{effective_multiline, InputKind, TextInput};

const DEFAULT_SINGLE_LINE_COLS: usize = 20;
const DEFAULT_MULTILINE_COLS: usize = 24;
const DEFAULT_MULTILINE_ROWS: usize = 4;

/// Cell-multiple [`LeafMeasureHook`] for `nv.text_input` on terminal grids.
pub struct TextInputTuiMeasureHook {
    metrics: CellMetrics,
}

impl Default for TextInputTuiMeasureHook {
    fn default() -> Self {
        Self::new(CellMetrics::default())
    }
}

impl TextInputTuiMeasureHook {
    /// Creates a text-input measure hook aligned to `metrics`.
    #[inline]
    pub const fn new(metrics: CellMetrics) -> Self {
        Self { metrics }
    }
}

impl LeafMeasureHook for TextInputTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let row = ctx.store.try_row::<TextInput>(ctx.node)?;
        if row.input_kind() == InputKind::Hidden {
            return Some(Size {
                width: 0.0,
                height: 0.0,
            });
        }
        let metrics = self.metrics.resolve_from_measurer(ctx.text_measurer);
        let (cols, rows) = if effective_multiline(row) {
            (DEFAULT_MULTILINE_COLS, DEFAULT_MULTILINE_ROWS)
        } else {
            (DEFAULT_SINGLE_LINE_COLS, 1)
        };
        Some(Size {
            width: (cols as f32) * metrics.cell_width,
            height: (rows as f32) * metrics.cell_height,
        })
    }
}

/// [`TuiTableSystem`] + [`EditHandler`] plugin for [`TextInput`] (`nv.text_input`).
///
/// Cloning shares the underlying [`TextInputEditController`] (`Arc<Mutex<...>>`) so callers and
/// tests can inspect focus/caret/selection state while registering the system on [`TuiBackend`].
#[derive(Debug, Clone, Default)]
pub struct TextInputTuiSystem {
    controller: TextInputEditController,
}

impl TextInputTuiSystem {
    /// Creates a new [`TextInputTuiSystem`] with empty initial focus and IME state.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the shared renderer-neutral [`TextInputEditController`].
    #[inline]
    pub fn controller(&self) -> &TextInputEditController {
        &self.controller
    }

    /// Snapshot of the current [`TextFocusState`].
    pub fn focus_state(&self) -> TextFocusState {
        self.controller.focus_state()
    }

    /// Effective text value of `node` (including uncommitted uncontrolled edits while focused).
    pub fn value(&self, store: &NodeStore, node: NodeId) -> Option<String> {
        self.controller.value(store, node)
    }
}

impl CompositorTableSystem for TextInputTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        TextInput::slot()
    }

    #[inline]
    fn paint_phase(&self) -> TuiPaintPhase {
        TuiPaintPhase::Foreground
    }

    #[inline]
    fn suppresses_text_content(&self) -> bool {
        true
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(default_control_watched_slots().raw() | TextContent::slot().bit())
    }

    fn prepare_batch(&self, store: &NodeStore, dirty: &[NodeId], _detached: &[NodeId]) {
        self.controller.prepare_batch(store, dirty);
    }

    #[inline]
    fn may_handle_remove_node(&self) -> bool {
        true
    }

    fn remove_node(&self, node: NodeId) {
        self.controller.forget_node(node);
    }

    fn reset(&self) {
        self.controller.reset_edit_state();
    }

    #[inline]
    fn edit_handler(&self) -> Option<&dyn EditHandler> {
        Some(&self.controller)
    }
}

impl TuiTableSystem for TextInputTuiSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        self.controller
            .with_focus_state(|focus| paint::paint_text_input(store, node, focus, painter))
    }
}

/// Registers a fresh [`TextInputTuiSystem`] on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(TextInputTuiSystem::new());
}

/// Registers both [`TextInputTuiSystem`] and [`TextInputTuiMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    let metrics = backend.metrics();
    backend.register_table_system(TextInputTuiSystem::new());
    backend.register_measure_hook(
        TextInput::slot(),
        Arc::new(TextInputTuiMeasureHook::new(metrics)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::{ColorRgba, EventBatchBuf, EventFlags, SurfaceId, TimestampUs};
    use nativeview_backend_tui::{
        CellAttrs, CursorShape, EditKeyInput, EditKeyOutcome, RetainedEditHost, TuiBackend,
    };
    use nativeview_engine::{InMemoryTextExchange, StoreBackend};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{FlexDirection, Interaction, Layout, Visual};
    use nativeview_tables::FocusModality;
    use nativeview_text_input::{TextInputSpan, TextInputSpans};

    fn make_input_scene(
        cols: u16,
        rows: u16,
        configure: impl FnOnce(&mut nativeview_store::Transaction<'_>, NodeId),
    ) -> (NodeStore, NodeId, TuiBackend, TextInputTuiSystem) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let id;
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(f32::from(cols) * 8.0))
                .height(Length::points(f32::from(rows) * 16.0));
            id = tx.create();
            tx.edit::<Interaction>(id).focusable(true);
            configure(&mut tx, id);
            tx.set_children(NodeId::ROOT, &[id]);
            tx.commit_into(&mut changes);
        }
        let mut backend = TuiBackend::new(cols, rows);
        let sys = TextInputTuiSystem::new();
        backend.register_table_system(sys.clone());
        backend.register_measure_hook(
            TextInput::slot(),
            Arc::new(TextInputTuiMeasureHook::new(backend.metrics())),
        );
        backend.commit(&store, &changes).expect("commit");
        (store, id, backend, sys)
    }

    #[test]
    fn placeholder_typing_backspace_arrows_selection_paste_and_cursor_anchor() {
        let (store, id, mut backend, sys) = make_input_scene(24, 3, |tx, id| {
            tx.edit::<Layout>(id)
                .width(Length::points(20.0 * 8.0))
                .height(Length::points(3.0 * 16.0));
            tx.edit::<Visual>(id).border_width(1.0);
            tx.edit::<TextInput>(id).placeholder("Search...");
        });

        // Blurred: placeholder visible, hardware cursor hidden.
        assert!(backend.snapshot_text().contains("Search..."));
        assert!(backend.hardware_cursor().is_none());

        // Focus: hardware cursor anchored inside border at (1, 1) with Bar shape.
        backend.set_focus(&store, Some(id), FocusModality::Keyboard);
        let cur = backend.hardware_cursor().expect("focused cursor");
        assert_eq!((cur.col, cur.row, cur.shape, cur.visible), (1, 1, CursorShape::Bar, true));

        // Type "hi!" through EditHandler.
        let mut clip = InMemoryTextExchange::default();
        let mut events = EventBatchBuf::new();
        for ch in ["h", "i", "!"] {
            let out = backend.handle_focused_key(
                &store,
                SurfaceId::ROOT,
                TimestampUs(10),
                EditKeyInput {
                    key: ch,
                    code: "",
                    text: Some(ch),
                    flags: EventFlags::EMPTY,
                },
                &mut clip,
                &mut events,
            );
            assert!(matches!(out, Some(EditKeyOutcome::Consumed { visual_changed: true })));
        }
        assert_eq!(sys.value(&store, id).as_deref(), Some("hi!"));
        assert!(backend.snapshot_text().contains("hi!"));
        assert_eq!(backend.hardware_cursor().map(|c| (c.col, c.row)), Some((4, 1)));

        // Backspace removes "!" -> "hi", caret moves back to col 3.
        let _ = backend.handle_focused_key(
            &store,
            SurfaceId::ROOT,
            TimestampUs(20),
            EditKeyInput {
                key: "Backspace",
                code: "Backspace",
                text: None,
                flags: EventFlags::EMPTY,
            },
            &mut clip,
            &mut events,
        );
        assert_eq!(sys.value(&store, id).as_deref(), Some("hi"));
        assert_eq!(backend.hardware_cursor().map(|c| (c.col, c.row)), Some((3, 1)));

        // Shift+ArrowLeft selects "i" -> cell at (2, 1) has REVERSE attribute.
        let _ = backend.handle_focused_key(
            &store,
            SurfaceId::ROOT,
            TimestampUs(30),
            EditKeyInput {
                key: "ArrowLeft",
                code: "ArrowLeft",
                text: None,
                flags: EventFlags::MOD_SHIFT,
            },
            &mut clip,
            &mut events,
        );
        let sel_cell = backend.grid().get(2, 1).expect("selected cell");
        assert!(sel_cell.attrs.contains(CellAttrs::REVERSE));

        // Paste replaces selected "i" with "ello" (sanitizing newline in single-line input).
        let paste_out = backend.handle_focused_paste(
            &store,
            SurfaceId::ROOT,
            TimestampUs(40),
            "ello\nworld",
            &mut events,
        );
        assert!(paste_out.handled);
        assert_eq!(sys.value(&store, id).as_deref(), Some("hello world"));

        // Blur hides cursor.
        backend.set_focus(&store, None, FocusModality::Programmatic);
        assert!(backend.hardware_cursor().is_none());
    }

    #[test]
    fn password_masks_to_bullets_and_readonly_hides_hardware_cursor() {
        let (store, id, mut backend, _sys) = make_input_scene(20, 1, |tx, id| {
            tx.edit::<TextInput>(id)
                .value("secret")
                .secure(true)
                .read_only(true);
        });
        assert!(backend.snapshot_text().contains("••••••"));
        assert!(!backend.snapshot_text().contains("secret"));

        backend.set_focus(&store, Some(id), FocusModality::Keyboard);
        assert!(
            backend.hardware_cursor().is_none(),
            "read-only inputs must hide the hardware cursor"
        );
    }

    #[test]
    fn multiline_wraps_and_spans_apply_foreground_and_bold() {
        let (_store, _id, backend, _sys) = make_input_scene(16, 4, |tx, id| {
            let mut spans = TextInputSpans::new();
            spans.push(
                TextInputSpan::new(0, 3)
                    .with_color(ColorRgba::rgb(255, 80, 80))
                    .with_font_weight(700),
            );
            tx.edit::<Layout>(id)
                .width(Length::points(12.0 * 8.0))
                .height(Length::points(4.0 * 16.0));
            tx.edit::<TextInput>(id)
                .value("let x = 1\nnext line")
                .multiline(true);
            tx.set_resource(id, TextInput::SPANS, Some(&spans));
        });
        let text = backend.snapshot_text();
        assert!(text.contains("let x = 1"));
        assert!(text.contains("next line"));
        let first_cell = backend.grid().get(0, 0).expect("cell (0,0)");
        assert!(first_cell.attrs.contains(CellAttrs::BOLD));
    }

    #[test]
    fn horizontal_scroll_tracks_caret_past_viewport_width() {
        let (store, id, mut backend, _sys) = make_input_scene(10, 1, |tx, id| {
            tx.edit::<Layout>(id)
                .width(Length::points(8.0 * 8.0))
                .height(Length::points(16.0));
            tx.edit::<TextInput>(id).value("abcdefghijklmno");
        });
        backend.set_focus(&store, Some(id), FocusModality::Keyboard);
        // Caret starts at end (15), inner width 8 -> scrolled to show tail and cursor at col 7.
        let text = backend.snapshot_text();
        assert!(text.contains("ijklmno"), "expected scrolled tail in {text:?}");
        let cur = backend.hardware_cursor().expect("cursor");
        assert_eq!((cur.col, cur.row), (7, 0));
    }

    #[test]
    fn multiline_trailing_newline_multispace_wrap_and_pointer_xy() {
        // 1. Trailing `\n` must place caret on row 1 (not phantom row 2).
        let (store, id, mut backend, sys) = make_input_scene(12, 4, |tx, id| {
            tx.edit::<Layout>(id)
                .width(Length::points(10.0 * 8.0))
                .height(Length::points(4.0 * 16.0));
            tx.edit::<TextInput>(id).value("a\n").multiline(true);
        });
        backend.set_focus(&store, Some(id), FocusModality::Keyboard);
        let cur = backend.hardware_cursor().expect("cursor after trailing newline");
        assert_eq!((cur.col, cur.row), (0, 1), "trailing \\n caret must be on row 1 col 0");

        // 2. Caret inside trimmed multi-space soft wrap stays on row 0 end, not doc end.
        let (store2, id2, mut backend2, sys2) = make_input_scene(10, 4, |tx, id| {
            tx.edit::<Layout>(id)
                .width(Length::points(5.0 * 8.0))
                .height(Length::points(4.0 * 16.0));
            tx.edit::<TextInput>(id)
                .value("hello   world\nline3")
                .multiline(true);
        });
        backend2.set_focus(&store2, Some(id2), FocusModality::Keyboard);
        sys2.controller().set_caret_and_selection(&store2, 6, 6);
        backend2.paint_with_store(&store2);
        let cur_ws = backend2.hardware_cursor().expect("cursor in trimmed spaces");
        assert_eq!(cur_ws.row, 0, "caret in trimmed wrap spaces must not jump to doc end");

        // 3. Clicking row 1 col 2 in multiline places caret on line 1 ("world", byte 10 = "hello   wo").
        let mut events = EventBatchBuf::new();
        let (px, py) = backend2.metrics().cell_center_points(2, 1);
        let changed = backend2.handle_focused_pointer_down(
            &store2,
            SurfaceId::ROOT,
            TimestampUs(10),
            Some(id2),
            px,
            py,
            1,
            &mut events,
        );
        assert!(changed);
        let (_, caret_after_click) = sys2.controller().selection_bytes(id2).expect("selection");
        assert_eq!(caret_after_click, 10, "row 1 col 2 click must land on 'r' of 'world'");

        // 4. Dragging to row 2 col 4 extends selection across rows.
        let (dx, dy) = backend2.metrics().cell_center_points(4, 2);
        let dragged = backend2.handle_focused_pointer_move(
            &store2,
            SurfaceId::ROOT,
            TimestampUs(20),
            dx,
            dy,
            &mut events,
        );
        assert_eq!(dragged, Some(id2));
        let (anchor, focus_b) = sys2.controller().selection_bytes(id2).expect("drag sel");
        assert_eq!(anchor, 10);
        assert_eq!(focus_b, "hello   world\nline".len());
        let _ = (sys, id);
    }

    #[test]
    fn cjk_wide_glyph_scroll_edges_and_additive_border_padding_click() {
        // 1. `"a世界"` in 4-col box with caret on `'界'` (byte 4, col 3): must scroll so `'界'` is visible!
        let (store, id, mut backend, sys) = make_input_scene(6, 1, |tx, id| {
            tx.edit::<Layout>(id)
                .width(Length::points(4.0 * 8.0))
                .height(Length::points(16.0));
            tx.edit::<TextInput>(id).value("a世界");
        });
        backend.set_focus(&store, Some(id), FocusModality::Keyboard);
        sys.controller().set_caret_and_selection(&store, 4, 4);
        backend.paint_with_store(&store);
        let snap = backend.snapshot_text();
        assert!(snap.contains('界'), "wide glyph under caret must remain visible, got {snap:?}");
        let cur = backend.hardware_cursor().expect("cursor on wide glyph");
        assert_eq!(backend.grid().glyph_str(cur.col, cur.row), "界");

        // Caret at end of `"a世界"` (col 5): scroll aligns past half-clipped `'世'` so `'界'` starts at col 0.
        sys.controller().set_caret_and_selection(&store, "a世界".len(), "a世界".len());
        backend.paint_with_store(&store);
        assert_eq!(backend.grid().glyph_str(0, 0), "界");
        let cur_end = backend.hardware_cursor().expect("cursor at end");
        assert_eq!(cur_end.col, 2);

        // 2. Border (1 cell) + padding_x(8pt = 1 cell) -> text starts at col 2, click at col 2 lands at byte 0!
        let (store_p, id_p, mut backend_p, sys_p) = make_input_scene(12, 1, |tx, id| {
            tx.edit::<Layout>(id)
                .width(Length::points(12.0 * 8.0))
                .height(Length::points(16.0))
                .padding_left(Length::points(8.0))
                .padding_right(Length::points(8.0));
            tx.edit::<Visual>(id).border_width(1.0);
            tx.edit::<TextInput>(id).value("hello");
        });
        backend_p.set_focus(&store_p, Some(id_p), FocusModality::Keyboard);
        assert_eq!(backend_p.grid().glyph_str(2, 0), "h", "border+padding_x must inset text to col 2");
        let mut events = EventBatchBuf::new();
        let (px, py) = backend_p.metrics().cell_center_points(2, 0);
        backend_p.handle_focused_pointer_down(
            &store_p,
            SurfaceId::ROOT,
            TimestampUs(10),
            Some(id_p),
            px,
            py,
            1,
            &mut events,
        );
        assert_eq!(sys_p.controller().selection_bytes(id_p), Some((0, 0)));
    }

    #[test]
    fn selection_rect_query_and_geometry_events_cover_caret_range_and_explicit_gen() {
        use nativeview_compositor::EditHostBackend;
        use nativeview_text_input::{
            text_input_selection_rect, TextInputEvent, TextRectQuery,
        };

        let (mut store, id, mut backend, sys) = make_input_scene(20, 4, |tx, id| {
            tx.edit::<Layout>(id)
                .width(Length::points(18.0 * 8.0))
                .height(Length::points(3.0 * 16.0));
            tx.edit::<TextInput>(id)
                .multiline(true)
                .value("hello @alice\nsecond")
                .listen(TextInputEvent::SelectionRect);
        });
        backend.set_focus(&store, Some(id), FocusModality::Keyboard);
        sys.controller().set_caret_and_selection(&store, 12, 12);

        // 1. Live collapsed caret rect emitted via sync_edit_geometry_events.
        let mut events = EventBatchBuf::new();
        assert!(backend.sync_edit_geometry_events(&store, SurfaceId::ROOT, TimestampUs(1), &mut events));
        let view = events.as_validated();
        let caret = text_input_selection_rect(&view.get(0).expect("live event")).expect("live caret rect");
        assert!(!caret.is_range);
        assert_eq!(caret.query_gen, 0);
        assert!(caret.width > 0.0 && caret.height > 0.0);

        // Steady-state dedupe emits nothing when caret hasn't moved.
        events.clear();
        assert!(!backend.sync_edit_geometry_events(&store, SurfaceId::ROOT, TimestampUs(2), &mut events));

        // 2. Multi-line ranged selection union spans both lines.
        let vrect = backend.layout_of(id).expect("layout");
        let ranged = sys
            .controller()
            .selection_rect(
                &store,
                backend.edit_text_measurer(),
                id,
                vrect,
                TextRectQuery::Range { start: 6, end: 17 },
                1.0,
            )
            .expect("ranged rect");
        assert!(ranged.is_range);
        assert!(ranged.height > caret.height, "multi-line union height must exceed single-line height");

        // 3. Explicit rect_query_gen targeting '@' at byte 6 echoes query_gen=3.
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<TextInput>(id)
                .rect_query_start(6)
                .rect_query_end(6)
                .rect_query_gen(3);
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("commit query");
        events.clear();
        assert!(backend.sync_edit_geometry_events(&store, SurfaceId::ROOT, TimestampUs(3), &mut events));
        let qv = events.as_validated();
        let queried = text_input_selection_rect(&qv.get(0).expect("query event")).expect("queried rect");
        assert_eq!(queried.query_gen, 3);
        assert!(!queried.is_range);
        assert!(queried.x < caret.x, "'@' at byte 6 must lie to the left of end of line at byte 12");
    }

    #[test]
    fn selection_rect_matches_hardware_cursor_for_rtl_cjk_and_mid_preedit() {
        use nativeview_compositor::EditHostBackend;
        use nativeview_tables::tables::Direction;
        use nativeview_text_input::TextRectQuery;

        // 1. RTL field (empty caret + non-empty ranged selection): right-aligned coords and `rtl == true`.
        let (store_rtl, id_rtl, mut backend_rtl, sys_rtl) = make_input_scene(12, 1, |tx, id| {
            tx.edit::<Layout>(id).width(Length::points(12.0 * 8.0)).height(Length::points(16.0)).direction(Direction::Rtl);
            tx.edit::<TextInput>(id).value("");
        });
        backend_rtl.set_focus(&store_rtl, Some(id_rtl), FocusModality::Keyboard);
        backend_rtl.paint_with_store(&store_rtl);
        let hw_rtl = backend_rtl.hardware_cursor().expect("rtl hardware cursor");
        let rect_rtl = sys_rtl.controller().selection_rect(&store_rtl, backend_rtl.edit_text_measurer(), id_rtl, backend_rtl.layout_of(id_rtl).expect("rtl layout"), TextRectQuery::LiveSelection, 1.0).expect("rtl rect");
        assert_eq!((rect_rtl.x / 8.0).round() as u16, hw_rtl.col);
        assert!(rect_rtl.rtl, "empty TUI RTL caret rect must propagate rtl=true");

        let (store_rtl_r, id_rtl_r, backend_rtl_r, sys_rtl_r) = make_input_scene(12, 1, |tx, id| {
            tx.edit::<Layout>(id).width(Length::points(12.0 * 8.0)).height(Length::points(16.0)).direction(Direction::Rtl);
            tx.edit::<TextInput>(id).value("abc");
        });
        let rect_rtl_range = sys_rtl_r.controller().selection_rect(&store_rtl_r, backend_rtl_r.edit_text_measurer(), id_rtl_r, backend_rtl_r.layout_of(id_rtl_r).expect("rtl range layout"), TextRectQuery::Range { start: 0, end: 3 }, 1.0).expect("rtl range rect");
        assert!(rect_rtl_range.is_range && rect_rtl_range.rtl, "TUI RTL range must report is_range and rtl=true");
        assert_eq!((rect_rtl_range.x / 8.0).round() as u16, 9, "3-col RTL text in 12-col box starts at col 9");

        // 2. Wide CJK glyphs in a narrow single-line field: scroll & caret match hardware cursor.
        let (store_cjk, id_cjk, mut backend_cjk, sys_cjk) = make_input_scene(6, 1, |tx, id| {
            tx.edit::<Layout>(id).width(Length::points(6.0 * 8.0)).height(Length::points(16.0));
            tx.edit::<TextInput>(id).value("日本語テスト");
        });
        backend_cjk.set_focus(&store_cjk, Some(id_cjk), FocusModality::Keyboard);
        sys_cjk.controller().set_caret_and_selection(&store_cjk, "日本語テスト".len(), "日本語テスト".len());
        backend_cjk.paint_with_store(&store_cjk);
        let hw_cjk = backend_cjk.hardware_cursor().expect("cjk hardware cursor");
        let rect_cjk = sys_cjk.controller().selection_rect(&store_cjk, backend_cjk.edit_text_measurer(), id_cjk, backend_cjk.layout_of(id_cjk).expect("cjk layout"), TextRectQuery::LiveSelection, 1.0).expect("cjk rect");
        assert_eq!((rect_cjk.x / 8.0).round() as u16, hw_cjk.col);

        // 3. Mid-preedit IME cursor (single-line + narrow multiline wrapping across right edge).
        let (store_ime, id_ime, mut backend_ime, sys_ime) = make_input_scene(16, 1, |tx, id| {
            tx.edit::<Layout>(id).width(Length::points(16.0 * 8.0)).height(Length::points(16.0));
            tx.edit::<TextInput>(id).value("a");
        });
        backend_ime.set_focus(&store_ime, Some(id_ime), FocusModality::Keyboard);
        sys_ime.controller().set_caret_and_selection(&store_ime, 1, 1);
        sys_ime.controller().set_ime_preedit(Some("日本語".to_owned()), Some((3, 3)));
        backend_ime.paint_with_store(&store_ime);
        let hw_ime = backend_ime.hardware_cursor().expect("ime hardware cursor");
        let rect_ime = sys_ime.controller().selection_rect(&store_ime, backend_ime.edit_text_measurer(), id_ime, backend_ime.layout_of(id_ime).expect("ime layout"), TextRectQuery::LiveSelection, 1.0).expect("ime rect");
        assert_eq!((rect_ime.x / 8.0).round() as u16, hw_ime.col);
        assert_eq!(hw_ime.col, 3, "'a'(1 col) + '日'(2 cols) = col 3");

        let (store_ml, id_ml, mut backend_ml, sys_ml) = make_input_scene(6, 2, |tx, id| {
            tx.edit::<Layout>(id).width(Length::points(6.0 * 8.0)).height(Length::points(2.0 * 16.0));
            tx.edit::<TextInput>(id).multiline(true).value("abcd");
        });
        backend_ml.set_focus(&store_ml, Some(id_ml), FocusModality::Keyboard);
        sys_ml.controller().set_caret_and_selection(&store_ml, 4, 4);
        sys_ml.controller().set_ime_preedit(Some("efgh".to_owned()), Some((4, 4)));
        backend_ml.paint_with_store(&store_ml);
        let hw_ml = backend_ml.hardware_cursor().expect("multiline wrapped ime cursor");
        let rect_ml = sys_ml.controller().selection_rect(&store_ml, backend_ml.edit_text_measurer(), id_ml, backend_ml.layout_of(id_ml).expect("ml layout"), TextRectQuery::LiveSelection, 1.0).expect("ml rect");
        assert_eq!(((rect_ml.x / 8.0).round() as u16, (rect_ml.y / 16.0).round() as u16), (hw_ml.col, hw_ml.row));
        assert_eq!((hw_ml.col, hw_ml.row), (2, 1), "4-col text + 4-col preedit wraps into row 1 col 2");

        // Preedit cursor right at the exact soft-wrap boundary (byte 6 = col 0 of row 1).
        sys_ml.controller().set_ime_preedit(Some("efgh".to_owned()), Some((2, 2)));
        backend_ml.paint_with_store(&store_ml);
        let hw_wrap = backend_ml.hardware_cursor().expect("wrap-boundary ime cursor");
        let rect_wrap = sys_ml.controller().selection_rect(&store_ml, backend_ml.edit_text_measurer(), id_ml, backend_ml.layout_of(id_ml).expect("ml layout"), TextRectQuery::LiveSelection, 1.0).expect("wrap rect");
        assert_eq!(((rect_wrap.x / 8.0).round() as u16, (rect_wrap.y / 16.0).round() as u16), (hw_wrap.col, hw_wrap.row));
        assert_eq!((hw_wrap.col, hw_wrap.row), (0, 1), "soft-wrap boundary sits at start of wrapped row 1");
    }
}
