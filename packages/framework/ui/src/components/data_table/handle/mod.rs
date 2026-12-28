//! Copyable reactive controller [`DataTableHandle`] and [`use_data_table`] hook wrapping the
//! headless [`nativeview_primitives::data_table`] engines with a single shared display-row
//! projection (filter -> sort -> hierarchy) and fine-grained revision signals.

pub mod cols;
pub mod editing;
pub mod rows;

use std::cmp::Ordering;
use std::rc::Rc;

use nativeview_abi::ValidatedEvent;
use nativeview_primitives::data_table::{
    DataTableState, FacetFilterEngine, HierarchyProjection, HierarchyTree, MultiSortState,
    ProjectedRow, RowDragPayload, SortDirection, SortKey, TableLayoutMode,
};
use nativeview_reactive::{Signal, StoredValue, batch};

/// Activation key helper allowing `Enter` and `Space` with optional `Shift` (so `Shift+Space`
/// multi-sort and `Shift+Space` range selection work consistently across header, cells, and cards)
/// while rejecting auto-repeated keydown events (`!ev.repeat()`).
#[inline]
pub fn is_table_activation_key(ev: &ValidatedEvent<'_>) -> bool {
    !ev.is_composing()
        && !ev.repeat()
        && !ev.ctrl()
        && !ev.meta()
        && !ev.alt()
        && matches!(ev.key(), "Enter" | " " | "Space" | "Spacebar")
}

/// One row in the unified display projection (`filter -> sort -> hierarchy`) shared across
/// virtualized grid rows, responsive cards, selection ranges, select-all, and CSV export.
#[derive(Debug, Clone)]
pub struct DisplayedRow {
    /// Zero-based index in the displayed projection.
    pub visible_index: usize,
    /// Source dataset row index (`None` for collapsible group header rows).
    pub data_row: Option<usize>,
    /// Stable row or group identifier.
    pub row_key: String,
    /// Optional hierarchical tree/group metadata when a hierarchy is attached.
    pub projected: Option<ProjectedRow>,
}

/// High-level user action emitted by [`crate::components::data_table::DataTable`] and its chrome
/// subcomponents.
#[derive(Debug, Clone, PartialEq)]
pub enum DataTableAction {
    /// Active multi-column sort keys changed.
    Sorted(Vec<SortKey>),
    /// A column moved from `from_visible_idx` to `to_visible_idx`.
    ColumnReordered {
        /// Previous visual index among visible columns.
        from_visible_idx: usize,
        /// New visual index among visible columns.
        to_visible_idx: usize,
        /// Stable column identifier.
        col_id: String,
    },
    /// Column width changed (interactively or reset to default via double-click).
    ColumnResized {
        /// Stable column identifier.
        col_id: String,
        /// New clamped width in logical pixels.
        width_px: u32,
        /// `true` when triggered by a double-click / keyboard reset to natural default width.
        reset: bool,
    },
    /// Column manual visibility changed.
    ColumnVisibilityChanged {
        /// Stable column identifier.
        col_id: String,
        /// New manual visibility flag.
        visible: bool,
    },
    /// Selected row set changed.
    RowSelectionChanged {
        /// Total selected row count.
        selected_count: usize,
    },
    /// Collapsible row group or nested tree row expanded or collapsed.
    RowExpandChanged {
        /// Stable row or group key.
        row_key: String,
        /// New expanded state (`true` = expanded).
        expanded: bool,
    },
    /// Faceted filter option toggled.
    FacetChanged {
        /// Zero-based facet dimension index.
        facet_idx: usize,
        /// Zero-based dense option value index.
        value_id: usize,
        /// New selected state for this facet option.
        selected: bool,
    },
    /// Inline cell edit opened on stable `(row_key, col_id)`.
    EditStarted {
        /// Stable row identifier.
        row_key: String,
        /// Stable column identifier.
        col_id: String,
    },
    /// Inline cell edit validated and committed.
    EditCommitted {
        /// Stable row identifier.
        row_key: String,
        /// Stable column identifier.
        col_id: String,
        /// Committed text value.
        value: String,
    },
    /// Inline cell edit cancelled (`Escape`).
    EditCancelled {
        /// Stable row identifier.
        row_key: String,
        /// Stable column identifier.
        col_id: String,
    },
    /// Inline cell edit validation failed (editor stays open displaying `error`).
    EditValidationFailed {
        /// Stable row identifier.
        row_key: String,
        /// Stable column identifier.
        col_id: String,
        /// Validation error message.
        error: String,
    },
    /// Row drag-out crossed activation slop.
    RowDragStart(RowDragPayload<String>),
    /// Row drag-out pointer moved.
    RowDragMove(RowDragPayload<String>),
    /// Row drag-out completed normally.
    RowDragEnd(RowDragPayload<String>),
    /// Row drag-out aborted via `PointerCancel` / capture loss.
    RowDragCancelled(RowDragPayload<String>),
    /// Responsive container layout switched between table and card views.
    LayoutModeChanged(TableLayoutMode),
}

pub(crate) type SortComparator = Rc<dyn Fn(&str, usize, usize) -> Ordering>;
pub(crate) type RowKeyMapper = Rc<dyn Fn(usize) -> String>;

/// Zero-allocation compact displayed-row entry stored in `DataTableInner::displayed_rows`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DisplayedRowEntry {
    pub(crate) visible_index: usize,
    pub(crate) data_row: Option<usize>,
    pub(crate) tree_node: Option<usize>,
    pub(crate) projected: Option<ProjectedRow>,
}

pub(crate) struct DataTableInner {
    pub(crate) state: DataTableState,
    pub(crate) flat_row_count: usize,
    pub(crate) dataset_gen: u64,
    pub(crate) projection_gen: u64,
    pub(crate) arena_gen: u64,
    pub(crate) tree: Option<Rc<HierarchyTree<String>>>,
    pub(crate) projection: HierarchyProjection<String>,
    pub(crate) facets: Option<FacetFilterEngine>,
    pub(crate) sort_comparator: Option<SortComparator>,
    pub(crate) row_key_fn: Option<RowKeyMapper>,
    pub(crate) row_key_arena: Vec<String>,
    pub(crate) displayed_rows: Vec<DisplayedRowEntry>,
    pub(crate) focused_cell: Option<(usize, usize)>,
    pub(crate) focus_request: Option<(usize, usize)>,
    pub(crate) scroll_cmd_seq: u32,
}

/// Separate reusable scratch workspace kept outside [`DataTableInner`] so projection sorting,
/// hierarchy traversal, free-text search masks, and Shift-range selection run with **zero
/// steady-state heap allocations** while leaving both `inner` and `scratch` unborrowed across
/// user callbacks (`Default` is strictly allocation-free).
#[derive(Default)]
pub(crate) struct DataTableScratch {
    pub(crate) index_buf: Vec<usize>,
    pub(crate) sort_snapshot: MultiSortState,
    pub(crate) search_mask_buf: Vec<bool>,
    pub(crate) select_pos_buf: Vec<usize>,
    pub(crate) hierarchy_scratch: HierarchyProjection<String>,
}

/// Copyable reactive handle owning a [`DataTableState`], unified display projection
/// (`filter -> sort -> hierarchy`), optional [`HierarchyTree`], and optional [`FacetFilterEngine`].
#[derive(Clone, Copy)]
pub struct DataTableHandle {
    pub(crate) inner: StoredValue<DataTableInner>,
    pub(crate) scratch: StoredValue<DataTableScratch>,
    pub(crate) sort_rev: Signal<u64>,
    pub(crate) columns_rev: Signal<u64>,
    pub(crate) rows_rev: Signal<u64>,
    pub(crate) selection_rev: Signal<u64>,
    pub(crate) hierarchy_rev: Signal<u64>,
    pub(crate) facet_rev: Signal<u64>,
    pub(crate) edit_rev: Signal<u64>,
    pub(crate) hover_rev: Signal<u64>,
    pub(crate) focus_rev: Signal<u64>,
    pub(crate) layout_mode_rev: Signal<u64>,
    pub(crate) scroll_rev: Signal<u64>,
    pub(crate) scroll_sync_rev: Signal<u64>,
    pub(crate) viewport_sync_rev: Signal<u64>,
}

/// Allocates a scope-owned [`DataTableHandle`] initialized from `initial`.
pub fn use_data_table(initial: DataTableState) -> DataTableHandle {
    DataTableHandle {
        inner: StoredValue::new(DataTableInner {
            state: initial,
            flat_row_count: 0,
            dataset_gen: 1,
            projection_gen: 1,
            arena_gen: 0,
            tree: None,
            projection: HierarchyProjection::new(),
            facets: None,
            sort_comparator: None,
            row_key_fn: None,
            row_key_arena: Vec::new(),
            displayed_rows: Vec::new(),
            focused_cell: None,
            focus_request: None,
            scroll_cmd_seq: 0,
        }),
        scratch: StoredValue::new(DataTableScratch {
            index_buf: Vec::new(),
            sort_snapshot: MultiSortState::new(),
            search_mask_buf: Vec::new(),
            select_pos_buf: Vec::new(),
            hierarchy_scratch: HierarchyProjection::new(),
        }),
        sort_rev: Signal::new(0),
        columns_rev: Signal::new(0),
        rows_rev: Signal::new(0),
        selection_rev: Signal::new(0),
        hierarchy_rev: Signal::new(0),
        facet_rev: Signal::new(0),
        edit_rev: Signal::new(0),
        hover_rev: Signal::new(0),
        focus_rev: Signal::new(0),
        layout_mode_rev: Signal::new(0),
        scroll_rev: Signal::new(0),
        scroll_sync_rev: Signal::new(0),
        viewport_sync_rev: Signal::new(0),
    }
}

#[inline]
pub(crate) fn bump_rev(sig: Signal<u64>) {
    sig.set(sig.peek().wrapping_add(1));
}

impl DataTableHandle {
    /// Revision signal bumped when multi-column sort keys change.
    #[inline]
    pub fn sort_rev_signal(&self) -> Signal<u64> {
        self.sort_rev
    }

    /// Revision signal bumped when column order, widths, or visibility change.
    #[inline]
    pub fn columns_rev_signal(&self) -> Signal<u64> {
        self.columns_rev
    }

    /// Revision signal bumped whenever the unified displayed row projection changes.
    #[inline]
    pub fn rows_rev_signal(&self) -> Signal<u64> {
        self.rows_rev
    }

    /// Revision signal bumped when row selection changes.
    #[inline]
    pub fn selection_rev_signal(&self) -> Signal<u64> {
        self.selection_rev
    }

    /// Revision signal bumped when hierarchy tree or expanded state changes.
    #[inline]
    pub fn hierarchy_rev_signal(&self) -> Signal<u64> {
        self.hierarchy_rev
    }

    /// Revision signal bumped when faceted filter selections or search mask change.
    #[inline]
    pub fn facet_rev_signal(&self) -> Signal<u64> {
        self.facet_rev
    }

    /// Revision signal bumped when inline cell edit state changes.
    #[inline]
    pub fn edit_rev_signal(&self) -> Signal<u64> {
        self.edit_rev
    }

    /// Revision signal bumped when hovered row changes.
    #[inline]
    pub fn hover_rev_signal(&self) -> Signal<u64> {
        self.hover_rev
    }

    /// Revision signal bumped when roving keyboard focus cell changes.
    #[inline]
    pub fn focus_rev_signal(&self) -> Signal<u64> {
        self.focus_rev
    }

    /// Revision signal bumped when responsive table ↔ card layout mode changes.
    #[inline]
    pub fn layout_mode_rev_signal(&self) -> Signal<u64> {
        self.layout_mode_rev
    }

    /// Revision signal bumped whenever scroll offset or viewport size changes.
    #[inline]
    pub fn scroll_rev_signal(&self) -> Signal<u64> {
        self.scroll_rev
    }

    /// Revision signal bumped when programmatic horizontal scroll must sync to the body scroller.
    #[inline]
    pub fn scroll_sync_rev_signal(&self) -> Signal<u64> {
        self.scroll_sync_rev
    }

    /// Revision signal bumped when programmatic viewport resize must sync to `VirtualGrid2D`.
    #[inline]
    pub fn viewport_sync_rev_signal(&self) -> Signal<u64> {
        self.viewport_sync_rev
    }

    /// Executes a read-only closure against the underlying [`DataTableState`].
    pub fn with_state<Out>(&self, f: impl FnOnce(&DataTableState) -> Out) -> Out {
        self.inner.with(|i| f(&i.state))
    }

    /// Whether row selection checkboxes are enabled.
    pub fn is_selectable(&self) -> bool {
        self.inner.with(|i| i.state.selectable)
    }

    /// Whether inline cell editing is enabled.
    pub fn is_editable(&self) -> bool {
        self.inner.with(|i| i.state.editable)
    }

    /// Whether row drag-out is enabled.
    pub fn is_draggable_rows(&self) -> bool {
        self.inner.with(|i| i.state.draggable_rows)
    }

    /// Registers a multi-column sort comparator `(col_id, row_a, row_b) -> Ordering`.
    /// Comparator invocation runs outside internal `StoredValue` borrows so reading `table`
    /// inside the comparator never triggers a borrow panic.
    pub fn set_sort_comparator(&self, cmp: impl Fn(&str, usize, usize) -> Ordering + 'static) {
        self.inner.with_mut(|i| {
            i.sort_comparator = Some(Rc::new(cmp));
            i.projection_gen = i.projection_gen.wrapping_add(1);
        });
        let focus_changed = self.rebuild_projection();
        batch(|| {
            bump_rev(self.rows_rev);
            bump_rev(self.selection_rev);
            if focus_changed {
                bump_rev(self.focus_rev);
            }
        });
    }

    /// Registers a custom stable row-key mapper `(data_row) -> String` (defaults to `"row-{r}"`).
    pub fn set_row_key_fn(&self, mapper: impl Fn(usize) -> String + 'static) {
        self.inner.with_mut(|i| {
            i.row_key_fn = Some(Rc::new(mapper));
            i.row_key_arena.clear();
            i.dataset_gen = i.dataset_gen.wrapping_add(1);
            i.projection_gen = i.projection_gen.wrapping_add(1);
        });
        let focus_changed = self.rebuild_projection();
        batch(|| {
            bump_rev(self.rows_rev);
            if focus_changed {
                bump_rev(self.focus_rev);
            }
        });
    }

    /// Updates flat dataset row count and rebuilds the unified displayed-row projection.
    pub fn set_row_count(&self, count: usize) {
        let should_rebuild = self.inner.with_mut(|i| {
            if i.flat_row_count == count && (!i.displayed_rows.is_empty() || count == 0) {
                return false;
            }
            i.flat_row_count = count;
            i.dataset_gen = i.dataset_gen.wrapping_add(1);
            i.projection_gen = i.projection_gen.wrapping_add(1);
            true
        });
        if should_rebuild {
            let focus_changed = self.rebuild_projection();
            batch(|| {
                bump_rev(self.rows_rev);
                bump_rev(self.selection_rev);
                if focus_changed {
                    bump_rev(self.focus_rev);
                }
            });
        }
    }

    /// Active multi-column sort keys.
    pub fn sort_keys(&self) -> Vec<SortKey> {
        self.inner.with(|i| i.state.sort.keys().to_vec())
    }

    /// Active [`SortDirection`] for `col_id`, if sorted.
    pub fn sort_direction_for(&self, col_id: &str) -> Option<SortDirection> {
        self.inner.with(|i| i.state.sort.direction_for(col_id))
    }

    /// 1-based sort priority (`1` = primary, `2` = secondary, `3` = tertiary) for `col_id`.
    pub fn sort_priority_for(&self, col_id: &str) -> Option<usize> {
        self.inner.with(|i| i.state.sort.priority_for(col_id))
    }

    /// Whether multiple columns are currently sorted (show numeric priority badges).
    pub fn show_sort_priority_badges(&self) -> bool {
        self.inner.with(|i| i.state.sort.show_priority_badges())
    }

    /// Invalidates cached row keys (when a custom mapper is set) and rebuilds the unified display
    /// projection (e.g. after editing row data in place).
    pub fn refresh_rows(&self) {
        self.inner.with_mut(|i| {
            i.dataset_gen = i.dataset_gen.wrapping_add(1);
            i.projection_gen = i.projection_gen.wrapping_add(1);
        });
        let focus_changed = self.rebuild_projection();
        batch(|| {
            bump_rev(self.rows_rev);
            bump_rev(self.selection_rev);
            if focus_changed {
                bump_rev(self.focus_rev);
            }
        });
    }

    /// Toggles sorting on the column at visible slot `vis_col_idx` without cloning the column ID
    /// or sort-key vector. Returns `true` if a sortable column was toggled.
    pub fn toggle_sort_visible(&self, vis_col_idx: usize, multi: bool) -> bool {
        let (toggled, should_reorder) = self.inner.with_mut(|i| {
            let Some(&spec_idx) = i.state.columns.visible_spec_indices().get(vis_col_idx) else {
                return (false, false);
            };
            let Some(spec) = i.state.columns.spec(spec_idx) else {
                return (false, false);
            };
            if !spec.sortable {
                return (false, false);
            }
            let _ = i.state.sort.toggle(spec.id.as_str(), multi);
            i.projection_gen = i.projection_gen.wrapping_add(1);
            (true, i.sort_comparator.is_some())
        });
        if !toggled {
            return false;
        }
        let focus_changed = if should_reorder {
            self.rebuild_projection()
        } else {
            false
        };
        batch(|| {
            bump_rev(self.sort_rev);
            if should_reorder {
                bump_rev(self.rows_rev);
            }
            if focus_changed {
                bump_rev(self.focus_rev);
            }
        });
        true
    }

    /// Handles header keyboard sort activation (`Enter`/`Space`/`Shift+Space`) on `vis_col_idx`
    /// using [`MultiSortState::handle_header_key`] with zero column-ID clones.
    pub fn handle_header_sort_key(&self, vis_col_idx: usize, key: &str, shift: bool) -> bool {
        let (toggled, should_reorder) = self.inner.with_mut(|i| {
            let Some(&spec_idx) = i.state.columns.visible_spec_indices().get(vis_col_idx) else {
                return (false, false);
            };
            let Some(spec) = i.state.columns.spec(spec_idx) else {
                return (false, false);
            };
            if !spec.sortable {
                return (false, false);
            }
            let acted = i
                .state
                .sort
                .handle_header_key(spec.id.as_str(), key, shift)
                .is_some();
            if acted {
                i.projection_gen = i.projection_gen.wrapping_add(1);
            }
            (acted, acted && i.sort_comparator.is_some())
        });
        if !toggled {
            return false;
        }
        let focus_changed = if should_reorder {
            self.rebuild_projection()
        } else {
            false
        };
        batch(|| {
            bump_rev(self.sort_rev);
            if should_reorder {
                bump_rev(self.rows_rev);
            }
            if focus_changed {
                bump_rev(self.focus_rev);
            }
        });
        true
    }

    /// Toggles sorting on `col_id` (`multi = true` for `Shift`+click / `Shift`+key).
    /// Zero allocations once sort key slots are warm, and never holds `inner` borrow across user
    /// comparator calls.
    pub fn toggle_sort(&self, col_id: &str, multi: bool) -> Option<SortDirection> {
        let (sortable, next, should_reorder) = self.inner.with_mut(|i| {
            let ok = i
                .state
                .columns
                .spec_index(col_id)
                .and_then(|idx| i.state.columns.spec(idx))
                .is_some_and(|s| s.sortable);
            if !ok {
                return (false, i.state.sort.direction_for(col_id), false);
            }
            let next = i.state.sort.toggle(col_id, multi);
            i.projection_gen = i.projection_gen.wrapping_add(1);
            (true, next, i.sort_comparator.is_some())
        });
        if !sortable {
            return next;
        }
        let focus_changed = if should_reorder {
            self.rebuild_projection()
        } else {
            false
        };
        batch(|| {
            bump_rev(self.sort_rev);
            if should_reorder {
                bump_rev(self.rows_rev);
            }
            if focus_changed {
                bump_rev(self.focus_rev);
            }
        });
        next
    }

    /// Clears all active sort keys.
    pub fn clear_sort(&self) -> bool {
        let (changed, should_reorder) = self.inner.with_mut(|i| {
            let c = i.state.sort.clear();
            if c {
                i.projection_gen = i.projection_gen.wrapping_add(1);
            }
            (c, c && i.sort_comparator.is_some())
        });
        if changed {
            let focus_changed = if should_reorder {
                self.rebuild_projection()
            } else {
                false
            };
            batch(|| {
                bump_rev(self.sort_rev);
                if should_reorder {
                    bump_rev(self.rows_rev);
                }
                if focus_changed {
                    bump_rev(self.focus_rev);
                }
            });
        }
        changed
    }
}
