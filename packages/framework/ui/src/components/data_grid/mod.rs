//! Spreadsheet-grade dual-axis virtualized [`DataGrid`] component with frozen leading columns,
//! sticky header row, interactive column resizing, sorting, multi-cell range selection, and
//! TSV/CSV clipboard codecs.

pub mod clipboard;
pub mod state;
pub mod types;

pub use clipboard::{
    encode_range_csv, encode_range_delimited, encode_range_tsv, parse_csv_grid,
    parse_delimited_grid, parse_tsv_grid,
};
pub use state::DataGridState;
pub use types::{
    CellCoord, CellRange, DataGridAction, DataGridColumn, DataGridSort, DataGridViewportSlice,
    DEFAULT_DATA_GRID_COL_WIDTH, DEFAULT_DATA_GRID_ROW_HEIGHT, MAX_DATA_GRID_COL_WIDTH,
    MIN_DATA_GRID_COL_WIDTH,
};

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, InteractionEvent};
use nativeview_accessibility::TableSemantics;
use nativeview_reactive::{batch, untrack, Callback, LocalSignal, Memo, Signal, StoredValue};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind, Overflow, Scroll, ScrollAxes};
use nativeview_tables::transform::Transform2D;
use nativeview_view::{
    component, table_effect, table_fn, AnyView, AriaProps, ForKeyed, ModifierList, Node, OptProp,
    OptTextProp, Prop, ScrollProps, Text, View,
};

use crate::components::interactive::{use_instance_id, with_pressable_states, InteractionProps};
use crate::components::pan::{PanNodeExt, PanPhase};
use crate::theme::use_theme;

/// Copyable reactive handle owning a [`DataGridState`] with three-tier fine-grained revision
/// signals (`viewport_rev`, `selection_rev`, `schema_rev`).
#[derive(Clone, Copy)]
pub struct DataGridHandle {
    state: LocalSignal<Rc<RefCell<DataGridState>>>,
    viewport_rev: Signal<u64>,
    selection_rev: Signal<u64>,
    schema_rev: Signal<u64>,
    scroll_seq: Signal<u32>,
}

/// Allocates a scope-owned [`DataGridHandle`] initialized from `initial`.
pub fn use_data_grid(initial: DataGridState) -> DataGridHandle {
    DataGridHandle {
        state: LocalSignal::new(Rc::new(RefCell::new(initial))),
        viewport_rev: Signal::new(0),
        selection_rev: Signal::new(0),
        schema_rev: Signal::new(0),
        scroll_seq: Signal::new(0),
    }
}

impl DataGridHandle {
    #[inline]
    fn with_state<Out>(&self, f: impl FnOnce(&DataGridState) -> Out) -> Out {
        let rc = self.state.with_untracked(Rc::clone);
        let borrowed = rc.borrow();
        f(&borrowed)
    }

    #[inline]
    fn with_state_mut<Out>(&self, f: impl FnOnce(&mut DataGridState) -> Out) -> Out {
        let rc = self.state.with_untracked(Rc::clone);
        let mut borrowed = rc.borrow_mut();
        f(&mut borrowed)
    }

    fn bump_viewport(&self) {
        self.viewport_rev
            .set(self.viewport_rev.peek().wrapping_add(1));
    }

    fn bump_selection(&self) {
        self.selection_rev
            .set(self.selection_rev.peek().wrapping_add(1));
    }

    fn bump_schema(&self) {
        batch(|| {
            self.schema_rev.set(self.schema_rev.peek().wrapping_add(1));
            self.viewport_rev
                .set(self.viewport_rev.peek().wrapping_add(1));
        });
    }

    fn bump_scroll_seq(&self) {
        let next = self.scroll_seq.peek().wrapping_add(1).max(1);
        self.scroll_seq.set(next);
    }

    /// Returns the current [`DataGridViewportSlice`].
    pub fn visible_slice(&self) -> DataGridViewportSlice {
        self.with_state(DataGridState::visible_slice)
    }

    /// Returns the active [`CellRange`] selection, if any.
    pub fn selection(&self) -> Option<CellRange> {
        self.with_state(DataGridState::selection)
    }

    /// Returns the active [`DataGridSort`], if any.
    pub fn sort(&self) -> Option<DataGridSort> {
        self.with_state(DataGridState::sort)
    }

    /// Returns `(row_count, col_count)`.
    pub fn dimensions(&self) -> (usize, usize) {
        self.with_state(|s| (s.row_count(), s.col_count()))
    }

    /// Updates `(scroll_x, scroll_y)` from scroll events.
    pub fn set_scroll(&self, scroll_x: f64, scroll_y: f64) -> bool {
        let changed = self.with_state_mut(|s| s.set_scroll(scroll_x, scroll_y));
        if changed {
            self.bump_viewport();
        }
        changed
    }

    /// Updates `(viewport_width, viewport_height)`.
    pub fn set_viewport(&self, width: f64, height: f64) -> bool {
        let changed = self.with_state_mut(|s| s.set_viewport(width, height));
        if changed {
            self.bump_viewport();
        }
        changed
    }

    /// Selects `coord` (extending the rectangular range when `extend == true`).
    pub fn select_cell(&self, coord: CellCoord, extend: bool) -> Option<CellRange> {
        let res = self.with_state_mut(|s| s.select_cell(coord, extend));
        if res.is_some() {
            self.bump_selection();
        }
        res
    }

    /// Resizes column `col` to `width_px`.
    pub fn resize_column(&self, col: usize, width_px: u32) -> bool {
        let changed = self.with_state_mut(|s| s.resize_column(col, width_px));
        if changed {
            self.bump_schema();
        }
        changed
    }

    /// Toggles sort on `col`.
    pub fn toggle_sort(&self, col: usize) -> Option<DataGridSort> {
        let next = self.with_state_mut(|s| s.toggle_sort(col));
        self.bump_schema();
        next
    }

    /// Handles a keyboard navigation / clipboard shortcut and syncs programmatic scroll when needed.
    pub fn handle_key(
        &self,
        key: &str,
        shift: bool,
        primary_mod: bool,
    ) -> Option<DataGridAction> {
        let (action, scrolled) = self.with_state_mut(|s| {
            let prev_x = s.scroll_x();
            let prev_y = s.scroll_y();
            let act = s.handle_key(key, shift, primary_mod);
            let moved = (s.scroll_x() - prev_x).abs() > 1e-4
                || (s.scroll_y() - prev_y).abs() > 1e-4;
            (act, moved)
        });
        if matches!(action, Some(DataGridAction::Selected(_))) {
            self.bump_selection();
        }
        if scrolled {
            batch(|| {
                self.bump_viewport();
                self.bump_scroll_seq();
            });
        }
        action
    }
}

/// Callback rendering the content view of a single data cell `(row, col)`.
///
/// The enclosing [`DataGrid`] cell wrapper applies reactive selection fill, focus ring, and
/// `aria-selected` automatically without remounting cell content.
pub type DataGridCellRenderer = Callback<(usize, usize), AnyView>;

/// Spreadsheet-grade dual-axis virtualized [`DataGrid`] rendering O(visible rows × visible cols)
/// nodes even for 1,000,000 × 10,000 datasets, with frozen leading columns, sticky column headers,
/// interactive column resize, sorting, multi-cell selection, and sparse `TableSemantics`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DataGrid(
    grid: DataGridHandle,
    #[prop(into)] render_cell: DataGridCellRenderer,
    #[prop(default = 36u32)] header_height: Prop<u32>,
    #[prop(optional, strip_option, into)] on_action: Option<Callback<DataGridAction>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default = "Data grid")] accessibility_label: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let header_height = header_height.into_copy();
    let nv_style = nv_style.into_copy();
    let a11y_label = untrack(|| accessibility_label.get())
        .map(std::borrow::Cow::into_owned)
        .unwrap_or_else(|| "Data grid".to_owned());
    let tid_str = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let base_id = use_instance_id("nv-data-grid", tid_str.as_deref());

    let slice_memo = Memo::new(move || {
        let _ = grid.viewport_rev.get();
        grid.visible_slice()
    });
    let row_range_memo = Memo::new(move || {
        let s = slice_memo.get();
        s.row_start..s.row_end
    });
    let col_range_memo = Memo::new(move || {
        let s = slice_memo.get();
        s.col_start..s.col_end
    });
    let frozen_range_memo = Memo::new(move || {
        let _ = grid.schema_rev.get();
        0..grid.visible_slice().frozen_cols
    });

    let emit = move |act: DataGridAction| {
        if let Some(cb) = on_action {
            cb.call(act);
        }
    };

    let header_base = base_id.clone();
    let render_header_cell = move |col: usize| -> AnyView {
        let hdr_id = format!("{header_base}-hdr-{col}");
        let resize_id = format!("{header_base}-resize-{col}");
        let drag_start_w = StoredValue::new(DEFAULT_DATA_GRID_COL_WIDTH);

        let title = grid.with_state(|s| {
            s.columns()
                .get(col)
                .map(|c| c.title.clone())
                .unwrap_or_default()
        });
        let resizable = grid.with_state(|s| s.columns().get(col).is_some_and(|c| c.resizable));

        let mut cell = Node::new()
            .debug_id(hdr_id.clone())
            .test_id(hdr_id)
            .aria(AriaProps::new().role(AriaRole::ColumnHeader))
            .with(table_effect(
                move || {
                    let _ = grid.schema_rev.get();
                    grid.sort().filter(|s| s.col == col).map(|s| s.direction)
                },
                move |tx, node, sort_dir| {
                    tx.edit::<TableSemantics>(node)
                        .row_index(1)
                        .col_index((col + 1) as u32)
                        .sort(*sort_dir);
                },
            ))
            .style(move || {
                let _ = grid.schema_rev.get();
                let theme = use_theme();
                let w = grid.with_state(|s| s.col_width(col)) as f32;
                let h = header_height.get().max(24) as f32;
                with_pressable_states(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .width_px(w)
                        .height_px(h)
                        .flex_shrink(0.0)
                        .padding_xy(theme.spacing.sm, 0.0)
                        .overflow_mode(Overflow::Hidden)
                        .background(theme.surface.subtle)
                        .border_width(1.0)
                        .border_color(theme.border.subtle)
                        .cursor(CursorKind::Pointer),
                    &theme,
                    theme.surface.subtle,
                    false,
                )
            })
            .on_press(move |_| {
                let next = grid.toggle_sort(col);
                emit(DataGridAction::Sorted(next));
            })
            .child(
                Node::new()
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .flex_grow(1.0)
                            .font_size(theme.typography.label.size)
                            .color(theme.text.primary)
                    })
                    .child(Text(title)),
            );

        if resizable {
            let handle = Node::new()
                .debug_id(resize_id.clone())
                .test_id(resize_id)
                .aria(AriaProps::new().role(AriaRole::Separator).label("Resize column"))
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_px(6.0)
                        .height_pct(100.0)
                        .flex_shrink(0.0)
                        .capture_on_primary_down()
                        .cursor(CursorKind::ColResize)
                        .background(theme.border.subtle)
                })
                .on_press(|ev_cx| {
                    ev_cx.stop_propagation();
                })
                .on_pan(move |ev| match ev.phase {
                    PanPhase::Start => {
                        drag_start_w.set(grid.with_state(|s| s.col_width(col)));
                    }
                    PanPhase::Move => {
                        let next_w = (drag_start_w.get() as f32 + ev.total_dx).round().max(1.0) as u32;
                        if grid.resize_column(col, next_w) {
                            let actual = grid.with_state(|s| s.col_width(col));
                            emit(DataGridAction::ColumnResized {
                                col,
                                width_px: actual,
                            });
                        }
                    }
                    PanPhase::End | PanPhase::Cancel => {}
                });
            cell = cell.child(handle);
        }
        AnyView::new(cell)
    };

    let header_row = Node::new()
        .aria(AriaProps::new().role(AriaRole::Row))
        .with(table_fn(|tx, node| {
            tx.edit::<TableSemantics>(node).row_index(1);
        }))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Stretch)
                .flex_shrink(0.0)
                .overflow_mode(Overflow::Hidden)
                .background(theme.surface.subtle)
        })
        .child(
            Node::new()
                .style(move || {
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Stretch)
                        .flex_shrink(0.0)
                        .z_index(2)
                })
                .child(ForKeyed::range(frozen_range_memo, render_header_cell.clone())),
        )
        .child(
            Node::new()
                .style(move || {
                    TypedStyle::new()
                        .flex_row()
                        .flex_grow(1.0)
                        .min_width_px(0.0)
                        .overflow_mode(Overflow::Hidden)
                })
                .child(
                    Node::new()
                        .style(move || {
                            let _ = grid.viewport_rev.get();
                            let sx = grid.with_state(DataGridState::scroll_x) as f32;
                            let mut s = TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Stretch)
                                .flex_shrink(0.0);
                            if sx > 0.0 {
                                s = s.transform(Transform2D::translate(-sx, 0.0));
                            }
                            s
                        })
                        .child(Node::new().style(move || {
                            TypedStyle::new()
                                .width_px(slice_memo.get().left_spacer_px as f32)
                                .flex_shrink(0.0)
                        }))
                        .child(ForKeyed::range(col_range_memo, render_header_cell))
                        .child(Node::new().style(move || {
                            TypedStyle::new()
                                .width_px(slice_memo.get().right_spacer_px as f32)
                                .flex_shrink(0.0)
                        })),
                ),
        );

    let cell_base = base_id.clone();
    let render_body_row = move |row: usize| -> AnyView {
        let row_id = format!("{cell_base}-row-{row}");
        let row_base = cell_base.clone();
        let make_cell = move |col: usize| -> AnyView {
            let cid = format!("{row_base}-cell-{row}-{col}");
            let sel_state = Memo::new(move || {
                let _ = grid.selection_rev.get();
                match grid.selection() {
                    Some(range) => (
                        range.contains(row, col),
                        range.focus == CellCoord::new(row, col),
                    ),
                    None => (false, false),
                }
            });

            AnyView::new(
                Node::new()
                    .debug_id(cid.clone())
                    .test_id(cid)
                    .aria(AriaProps::new().role(AriaRole::GridCell).selected(move || {
                        Some(if sel_state.get().0 {
                            AriaTriState::True
                        } else {
                            AriaTriState::False
                        })
                    }))
                    .with(table_fn(move |tx, node| {
                        tx.edit::<TableSemantics>(node)
                            .row_index((row + 2) as u32)
                            .col_index((col + 1) as u32);
                    }))
                    .style(move || {
                        let _ = grid.schema_rev.get();
                        let theme = use_theme();
                        let (selected, focused) = sel_state.get();
                        let w = grid.with_state(|s| s.col_width(col)) as f32;
                        let h = grid.with_state(|s| s.row_height(row)) as f32;
                        let bg = if selected {
                            theme.status.accent.subtle
                        } else {
                            theme.surface.base
                        };
                        TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .width_px(w)
                            .height_px(h)
                            .flex_shrink(0.0)
                            .padding_xy(theme.spacing.sm, 0.0)
                            .overflow_mode(Overflow::Hidden)
                            .background(bg)
                            .border_width(1.0)
                            .border_color(if focused {
                                theme.border.focus
                            } else {
                                theme.border.subtle
                            })
                    })
                    .on_press(move |ev_cx| {
                        let extend = ev_cx.event().shift();
                        if let Some(range) = grid.select_cell(CellCoord::new(row, col), extend) {
                            emit(DataGridAction::Selected(range));
                        }
                    })
                    .child(render_cell.call((row, col))),
            )
        };

        AnyView::new(
            Node::new()
                .debug_id(row_id.clone())
                .test_id(row_id)
                .aria(AriaProps::new().role(AriaRole::Row))
                .with(table_fn(move |tx, node| {
                    tx.edit::<TableSemantics>(node).row_index((row + 2) as u32);
                }))
                .style(move || {
                    let _ = grid.schema_rev.get();
                    let h = grid.with_state(|s| s.row_height(row)) as f32;
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Stretch)
                        .height_px(h)
                        .flex_shrink(0.0)
                })
                .child(
                    Node::new()
                        .style(move || {
                            let _ = grid.viewport_rev.get();
                            let sx = grid.with_state(DataGridState::scroll_x) as f32;
                            let mut s = TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Stretch)
                                .flex_shrink(0.0)
                                .z_index(1);
                            if sx > 0.0 {
                                s = s.transform(Transform2D::translate(sx, 0.0));
                            }
                            s
                        })
                        .child(ForKeyed::range(frozen_range_memo, make_cell.clone())),
                )
                .child(Node::new().style(move || {
                    TypedStyle::new()
                        .width_px(slice_memo.get().left_spacer_px as f32)
                        .flex_shrink(0.0)
                }))
                .child(ForKeyed::range(col_range_memo, make_cell))
                .child(Node::new().style(move || {
                    TypedStyle::new()
                        .width_px(slice_memo.get().right_spacer_px as f32)
                        .flex_shrink(0.0)
                })),
        )
    };

    let body = Node::new()
        .with(ScrollProps::new().axes(ScrollAxes::Both))
        .with(table_effect(
            move || {
                let seq = grid.scroll_seq.get();
                let (sx, sy) = grid.with_state(|s| (s.scroll_x() as f32, s.scroll_y() as f32));
                (seq, sx, sy)
            },
            |tx, node, (seq, sx, sy)| {
                if *seq == 0 {
                    return;
                }
                tx.edit::<Scroll>(node)
                    .requested_scroll_x(Some(*sx))
                    .requested_scroll_y(Some(*sy))
                    .requested_scroll_seq(*seq);
            },
        ))
        .on_scroll(move |ev_cx| {
            let ev = ev_cx.event();
            let _ = grid.set_scroll(f64::from(ev.x()), f64::from(ev.y()));
        })
        .on_layout(move |ev_cx| {
            let ev = ev_cx.event();
            let _ = grid.set_viewport(f64::from(ev.width()), f64::from(ev.height()));
        })
        .style(move || {
            TypedStyle::new()
                .flex_col()
                .flex_grow(1.0)
                .width_pct(100.0)
                .min_width_px(0.0)
                .min_height_px(0.0)
        })
        .child(Node::new().style(move || {
            TypedStyle::new()
                .height_px(slice_memo.get().top_spacer_px as f32)
                .flex_shrink(0.0)
        }))
        .child(ForKeyed::range(row_range_memo, render_body_row))
        .child(Node::new().style(move || {
            TypedStyle::new()
                .height_px(slice_memo.get().bottom_spacer_px as f32)
                .flex_shrink(0.0)
        }));

    Node::new()
        .debug_id(base_id.clone())
        .test_id(base_id)
        .with(with)
        .aria(AriaProps::new().role(AriaRole::Grid).label(a11y_label))
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .with(table_effect(
            move || {
                let _ = grid.schema_rev.get();
                grid.dimensions()
            },
            |tx, node, (rows, cols)| {
                tx.edit::<TableSemantics>(node)
                    .row_count((*rows + 1) as u32)
                    .col_count(*cols as u32);
            },
        ))
        .on_key(InteractionEvent::KeyDown, move |ev_cx| {
            let ev = ev_cx.event();
            if ev.is_composing() {
                return;
            }
            let primary_mod = ev.meta() || ev.ctrl();
            if let Some(action) = grid.handle_key(ev.key(), ev.shift(), primary_mod) {
                ev_cx.prevent_default();
                ev_cx.stop_propagation();
                emit(action);
            }
        })
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .width_pct(100.0)
                .height_pct(100.0)
                .overflow_mode(Overflow::Hidden)
                .background(theme.surface.base)
                .border_width(1.0)
                .border_color(theme.border.subtle)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(header_row)
        .child(body)
}
