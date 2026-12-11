//! TUI [`TuiTableSystem`] + [`EditHandler`] leaf adapter for `nv.text_input`
//! ([`TextInputTuiSystem`]).
//!
//! Renders single-line and multiline [`TextInput`] fields onto terminal cell grids with hardware
//! cursor anchoring (`CursorShape::Bar`), horizontal/vertical caret scrolling, reverse-video
//! selection, dimmed placeholders, password bullet masking (`•`), IME preedit underline, and
//! `nv.res.text_input_spans` inline styling, backed by the shared [`TextInputEditController`].

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod paint;

use std::sync::Arc;

use nativeview_backend_tui::{
    CellMetrics, TuiBackend, TuiPaintPhase, TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::CompositorTableSystem;
use nativeview_engine::editing::TextFocusState;
use nativeview_layout::{
    EditHandler, LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Interaction, Layout, TextContent, Typography, Visual};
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
        let (cols, rows) = if effective_multiline(row) {
            (DEFAULT_MULTILINE_COLS, DEFAULT_MULTILINE_ROWS)
        } else {
            (DEFAULT_SINGLE_LINE_COLS, 1)
        };
        Some(Size {
            width: (cols as f32) * self.metrics.cell_width,
            height: (rows as f32) * self.metrics.cell_height,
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
        TableSet(
            Layout::slot().bit()
                | Typography::slot().bit()
                | TextContent::slot().bit()
                | Interaction::slot().bit()
                | Visual::slot().bit(),
        )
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
}

impl TuiTableSystem for TextInputTuiSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        self.controller
            .with_focus_state(|focus| paint::paint_text_input(store, node, focus, painter))
    }

    #[inline]
    fn edit_handler(&self) -> Option<&dyn EditHandler> {
        Some(&self.controller)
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
        CellAttrs, CursorShape, EditKeyInput, EditKeyOutcome, TuiBackend,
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
}
