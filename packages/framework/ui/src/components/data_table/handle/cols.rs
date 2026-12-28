//! Column management, viewport resize, scroll synchronization, and CSV export methods on
//! [`crate::components::data_table::handle::DataTableHandle`].

use nativeview_primitives::data_table::{
    ColumnReorderKeyAction, ColumnSpec, CsvExportOptions, SELECT_COLUMN_WIDTH_PX, TableLayoutMode,
    TopScrollbarMetrics,
};
use nativeview_reactive::batch;

use crate::components::data_table::handle::{DataTableHandle, bump_rev};

impl DataTableHandle {
    /// All declared column specifications.
    pub fn all_columns(&self) -> Vec<ColumnSpec> {
        self.inner.with(|i| i.state.columns.specs().to_vec())
    }

    /// Ordered spec indices of currently visible columns.
    pub fn visible_spec_indices(&self) -> Vec<usize> {
        self.inner
            .with(|i| i.state.columns.visible_spec_indices().to_vec())
    }

    /// Borrows ordered visible column spec indices with **zero heap allocations**.
    pub fn with_visible_spec_indices<Out>(&self, f: impl FnOnce(&[usize]) -> Out) -> Out {
        self.inner
            .with(|i| f(i.state.columns.visible_spec_indices()))
    }

    /// Borrows `(spec_idx, &ColumnSpec)` at visible slot `vis_col_idx` with **zero allocations**.
    pub fn with_visible_col<Out>(
        &self,
        vis_col_idx: usize,
        f: impl FnOnce(Option<(usize, &ColumnSpec)>) -> Out,
    ) -> Out {
        self.inner.with(|i| {
            let pair = i
                .state
                .columns
                .visible_spec_indices()
                .get(vis_col_idx)
                .copied()
                .and_then(|idx| i.state.columns.spec(idx).map(|s| (idx, s)));
            f(pair)
        })
    }

    /// Spec index of the visible column at `vis_col_idx` (zero allocations).
    pub fn visible_spec_at(&self, vis_col_idx: usize) -> Option<usize> {
        self.inner.with(|i| {
            i.state
                .columns
                .visible_spec_indices()
                .get(vis_col_idx)
                .copied()
        })
    }

    /// Number of currently visible columns.
    pub fn visible_column_count(&self) -> usize {
        self.inner.with(|i| i.state.columns.visible_count())
    }

    /// Number of currently visible pinned leading columns.
    pub fn visible_pinned_count(&self) -> usize {
        self.inner.with(|i| i.state.columns.visible_pinned_count())
    }

    /// Returns column specification at `spec_idx`.
    pub fn column_spec(&self, spec_idx: usize) -> Option<ColumnSpec> {
        self.inner.with(|i| i.state.columns.spec(spec_idx).cloned())
    }

    /// Current width in logical pixels of column `spec_idx`.
    pub fn col_width(&self, spec_idx: usize) -> u32 {
        self.inner.with(|i| i.state.columns.width_of(spec_idx))
    }

    /// Total visible columns width in logical pixels (excluding leading selection column).
    pub fn visible_total_width_px(&self) -> u64 {
        self.inner
            .with(|i| i.state.columns.visible_total_width_px())
    }

    /// Total horizontal content width in logical pixels (including selection column when active).
    pub fn horizontal_content_width_px(&self) -> u64 {
        self.inner.with(|i| {
            i.state.columns.visible_total_width_px()
                + if i.state.selectable {
                    u64::from(SELECT_COLUMN_WIDTH_PX)
                } else {
                    0
                }
        })
    }

    /// Returns `true` when `spec_idx` is hidden manually by the user.
    pub fn is_column_user_hidden(&self, spec_idx: usize) -> bool {
        self.inner
            .with(|i| i.state.columns.is_user_hidden(spec_idx))
    }

    /// Returns `true` when `spec_idx` is hidden by container-width priority auto-hiding.
    pub fn is_column_auto_hidden(&self, spec_idx: usize) -> bool {
        self.inner
            .with(|i| i.state.columns.is_auto_hidden(spec_idx))
    }

    /// Number of columns currently auto-hidden due to narrow container width.
    pub fn auto_hidden_column_count(&self) -> usize {
        self.inner.with(|i| i.state.columns.auto_hidden_count())
    }

    /// Resizes column `spec_idx` to `width_px` (clamped to bounds) and reconciles focus if
    /// container auto-hiding changed visible columns.
    pub fn resize_column(&self, spec_idx: usize, width_px: u32) -> bool {
        let (changed, clamped, focus_changed) = self.inner.with_mut(|i| {
            let c = i.state.columns.resize_column(spec_idx, width_px);
            let cl = if c { i.state.clamp_scroll_x() } else { false };
            let fc = if c { i.reconcile_focus() } else { false };
            (c, cl, fc)
        });
        if changed {
            batch(|| {
                bump_rev(self.columns_rev);
                bump_rev(self.scroll_rev);
                if clamped {
                    bump_rev(self.scroll_sync_rev);
                }
                if focus_changed {
                    bump_rev(self.focus_rev);
                }
            });
        }
        changed
    }

    /// Resizes column `spec_idx` from `start_width_px` by pointer `delta_x_px` (RTL-aware) and
    /// reconciles focus if container auto-hiding changed visible columns.
    pub fn resize_column_by_delta(
        &self,
        spec_idx: usize,
        start_width_px: u32,
        delta_x_px: f32,
        is_rtl: bool,
    ) -> bool {
        let (changed, clamped, focus_changed) = self.inner.with_mut(|i| {
            let c = i
                .state
                .columns
                .resize_by_delta(spec_idx, start_width_px, delta_x_px, is_rtl);
            let cl = if c { i.state.clamp_scroll_x() } else { false };
            let fc = if c { i.reconcile_focus() } else { false };
            (c, cl, fc)
        });
        if changed {
            batch(|| {
                bump_rev(self.columns_rev);
                bump_rev(self.scroll_rev);
                if clamped {
                    bump_rev(self.scroll_sync_rev);
                }
                if focus_changed {
                    bump_rev(self.focus_rev);
                }
            });
        }
        changed
    }

    /// Resets column `spec_idx` to its natural/default width (double-click resize reset) and
    /// reconciles focus if container auto-hiding changed visible columns.
    pub fn reset_column_width(&self, spec_idx: usize) -> bool {
        let (changed, clamped, focus_changed) = self.inner.with_mut(|i| {
            let c = i.state.columns.reset_column_width(spec_idx);
            let cl = if c { i.state.clamp_scroll_x() } else { false };
            let fc = if c { i.reconcile_focus() } else { false };
            (c, cl, fc)
        });
        if changed {
            batch(|| {
                bump_rev(self.columns_rev);
                bump_rev(self.scroll_rev);
                if clamped {
                    bump_rev(self.scroll_sync_rev);
                }
                if focus_changed {
                    bump_rev(self.focus_rev);
                }
            });
        }
        changed
    }

    /// Computes drop target visible slot during header pointer drag.
    pub fn target_visible_slot_for_drag(
        &self,
        from_visible_idx: usize,
        delta_x_px: f32,
        is_rtl: bool,
    ) -> Option<usize> {
        self.inner.with(|i| {
            i.state
                .columns
                .target_visible_slot_for_drag(from_visible_idx, delta_x_px, is_rtl)
        })
    }

    /// Moves a visible column from `from_visible_idx` to `to_visible_idx`.
    pub fn move_visible_column(&self, from_visible_idx: usize, to_visible_idx: usize) -> bool {
        let changed = self.inner.with_mut(|i| {
            i.state
                .columns
                .move_visible_column(from_visible_idx, to_visible_idx)
        });
        if changed {
            bump_rev(self.columns_rev);
        }
        changed
    }

    /// Handles `Alt+ArrowLeft` / `Alt+ArrowRight` column reordering (RTL-aware).
    pub fn handle_reorder_key(
        &self,
        visible_idx: usize,
        key: &str,
        alt: bool,
        is_rtl: bool,
    ) -> Option<ColumnReorderKeyAction> {
        let act = self.inner.with_mut(|i| {
            i.state
                .columns
                .handle_reorder_key(visible_idx, key, alt, is_rtl)
        });
        if act.is_some() {
            bump_rev(self.columns_rev);
        }
        act
    }

    /// Toggles manual visibility for `col_id`.
    pub fn toggle_column_visible(&self, col_id: &str) -> bool {
        let (changed, clamped, focus_changed) = self.inner.with_mut(|i| {
            let c = i.state.columns.toggle_visible(col_id);
            let cl = if c { i.state.clamp_scroll_x() } else { false };
            let fc = if c { i.reconcile_focus() } else { false };
            (c, cl, fc)
        });
        if changed {
            batch(|| {
                bump_rev(self.columns_rev);
                bump_rev(self.scroll_rev);
                if clamped {
                    bump_rev(self.scroll_sync_rev);
                }
                if focus_changed {
                    bump_rev(self.focus_rev);
                }
            });
        }
        changed
    }

    /// Sets manual visibility for `col_id`.
    pub fn set_column_visible(&self, col_id: &str, visible: bool) -> bool {
        let (changed, clamped, focus_changed) = self.inner.with_mut(|i| {
            let c = i.state.columns.set_visible(col_id, visible);
            let cl = if c { i.state.clamp_scroll_x() } else { false };
            let fc = if c { i.reconcile_focus() } else { false };
            (c, cl, fc)
        });
        if changed {
            batch(|| {
                bump_rev(self.columns_rev);
                bump_rev(self.scroll_rev);
                if clamped {
                    bump_rev(self.scroll_sync_rev);
                }
                if focus_changed {
                    bump_rev(self.focus_rev);
                }
            });
        }
        changed
    }

    /// Restores all manually hidden columns.
    pub fn show_all_columns(&self) -> bool {
        let (changed, clamped, focus_changed) = self.inner.with_mut(|i| {
            let c = i.state.columns.show_all();
            let cl = if c { i.state.clamp_scroll_x() } else { false };
            let fc = if c { i.reconcile_focus() } else { false };
            (c, cl, fc)
        });
        if changed {
            batch(|| {
                bump_rev(self.columns_rev);
                bump_rev(self.scroll_rev);
                if clamped {
                    bump_rev(self.scroll_sync_rev);
                }
                if focus_changed {
                    bump_rev(self.focus_rev);
                }
            });
        }
        changed
    }

    /// Updates container dimensions, resolving responsive card mode, priority column auto-hiding,
    /// focus reconciliation, and horizontal scroll clamping.
    pub fn on_container_resize(
        &self,
        width_px: f32,
        height_px: f32,
        auto_hide_columns: bool,
    ) -> (bool, bool) {
        let (mode_changed, cols_changed, scroll_clamped, focus_changed) =
            self.inner.with_mut(|i| {
                let prev_sx = i.state.scroll_x;
                let (mc, cc) = i
                    .state
                    .on_container_resize(width_px, height_px, auto_hide_columns);
                let cl = !prev_sx.is_finite() || (i.state.scroll_x - prev_sx).abs() > 1e-4;
                let fc = if cc { i.reconcile_focus() } else { false };
                (mc, cc, cl, fc)
            });
        batch(|| {
            if mode_changed {
                bump_rev(self.layout_mode_rev);
            }
            if cols_changed {
                bump_rev(self.columns_rev);
            }
            bump_rev(self.scroll_rev);
            bump_rev(self.viewport_sync_rev);
            if scroll_clamped {
                bump_rev(self.scroll_sync_rev);
            }
            if focus_changed {
                bump_rev(self.focus_rev);
            }
        });
        (mode_changed, cols_changed)
    }

    /// Current measured viewport `(width, height)`.
    pub fn viewport_size(&self) -> (f64, f64) {
        self.inner
            .with(|i| (i.state.viewport_width, i.state.viewport_height))
    }

    /// Current responsive layout mode (`Table` or `Cards`).
    pub fn layout_mode(&self) -> TableLayoutMode {
        self.inner.with(|i| i.state.responsive.mode())
    }

    /// Updates scroll position from the body scroll view (does not echo back to body).
    pub fn set_scroll_from_body(&self, scroll_x: f64, scroll_y: f64) {
        let changed = self.inner.with_mut(|i| {
            let nx = if scroll_x.is_finite() {
                scroll_x.max(0.0)
            } else {
                0.0
            };
            let ny = if scroll_y.is_finite() {
                scroll_y.max(0.0)
            } else {
                0.0
            };
            if (i.state.scroll_x - nx).abs() > 1e-4 || (i.state.scroll_y - ny).abs() > 1e-4 {
                i.state.scroll_x = nx;
                i.state.scroll_y = ny;
                true
            } else {
                false
            }
        });
        if changed {
            bump_rev(self.scroll_rev);
        }
    }

    /// Programmatically sets horizontal scroll clamped to `[0, max_scroll_x]` and signals the body
    /// scroller to synchronize 1:1.
    pub fn set_scroll_x_from_chrome(&self, scroll_x: f64) {
        let changed = self.inner.with_mut(|i| {
            let select_w = if i.state.selectable {
                u64::from(SELECT_COLUMN_WIDTH_PX)
            } else {
                0
            };
            let content_w = (i.state.columns.visible_total_width_px() + select_w) as f64;
            let max_x = (content_w - i.state.viewport_width.max(0.0)).max(0.0);
            let nx = if scroll_x.is_finite() {
                scroll_x.clamp(0.0, max_x)
            } else {
                0.0
            };
            if (i.state.scroll_x - nx).abs() <= 1e-4 {
                return false;
            }
            i.state.scroll_x = nx;
            i.scroll_cmd_seq = i.scroll_cmd_seq.wrapping_add(1).max(1);
            true
        });
        if changed {
            batch(|| {
                bump_rev(self.scroll_rev);
                bump_rev(self.scroll_sync_rev);
            });
        }
    }

    /// Current horizontal scroll offset.
    pub fn scroll_x(&self) -> f64 {
        self.inner.with(|i| i.state.scroll_x)
    }

    /// Current vertical scroll offset.
    pub fn scroll_y(&self) -> f64 {
        self.inner.with(|i| i.state.scroll_y)
    }

    /// Current measured viewport width.
    pub fn viewport_width(&self) -> f64 {
        self.inner.with(|i| i.state.viewport_width)
    }

    /// Computes live top scrollbar geometry synchronized 1:1 with body `scroll_x`.
    pub fn top_scrollbar_metrics(&self, track_width: f32, is_rtl: bool) -> TopScrollbarMetrics {
        self.inner
            .with(|i| i.state.top_scrollbar_metrics(track_width, is_rtl))
    }

    /// Exports visible ordered columns and `row_count` rows as a spreadsheet-safe CSV/TSV string.
    pub fn export_csv(
        &self,
        row_count: usize,
        cell_text: impl FnMut(usize, usize) -> String,
        opts: &CsvExportOptions,
    ) -> String {
        self.inner
            .with(|i| i.state.export_visible_csv(row_count, cell_text, opts))
    }

    /// Exports the currently displayed (filtered + sorted) data rows (or only selected rows when
    /// `selected_only == true`) in visible column order with spreadsheet-safe CSV protection.
    pub fn export_displayed_csv(
        &self,
        selected_only: bool,
        mut cell_text: impl FnMut(usize, usize) -> String,
        opts: &CsvExportOptions,
    ) -> String {
        self.inner.with(|i| {
            let rows: Vec<usize> = i
                .displayed_rows
                .iter()
                .filter_map(|r| {
                    let dr = r.data_row?;
                    if selected_only && !i.state.selection.is_selected_key(i.key_str(r)) {
                        None
                    } else {
                        Some(dr)
                    }
                })
                .collect();
            i.state.export_visible_csv(
                rows.len(),
                |idx, col_spec| cell_text(rows[idx], col_spec),
                opts,
            )
        })
    }
}
