//! Unified zero-allocation, borrow-safe display-row projection (`filter -> sort -> hierarchy`)
//! running inside [`crate::components::data_table::handle::DataTableScratch`] so all observable
//! table state (`sort_keys`, `facets`, `projection`, `displayed_rows`) stays 100% live and
//! unborrowed across user callbacks.

use std::mem;
use std::rc::Rc;

use nativeview_primitives::data_table::{ProjectedRow, RowDragPayload, RowKind};
use nativeview_virtual_list::ItemKey;

use crate::components::data_table::handle::{
    DataTableHandle, DataTableInner, DataTableScratch, DisplayedRow, DisplayedRowEntry, bump_rev,
};

/// Compact `Copy` remount identity key `(dataset_gen, key_hash, data_row, tree_node, spec_idx,
/// is_expanded)` for `KeyedRemount` cell boundaries.
pub type CellIdentityKey = (u64, u64, Option<usize>, Option<usize>, usize, bool);

/// Compact `Copy` remount identity key `(dataset_gen, key_hash, data_row, tree_node,
/// is_expanded)` for responsive card `KeyedRemount` boundaries.
pub type RowIdentityKey = (u64, u64, Option<usize>, Option<usize>, bool);

impl DataTableHandle {
    /// Total rows in the unified display projection (`filter -> sort -> hierarchy`). Zero allocs.
    pub fn displayed_len(&self) -> usize {
        self.inner.with(|i| i.displayed_rows.len())
    }

    /// Materializes the [`DisplayedRow`] at `vis_row`, if in bounds.
    pub fn displayed_row(&self, vis_row: usize) -> Option<DisplayedRow> {
        self.inner.with(|i| {
            i.displayed_rows
                .get(vis_row)
                .map(|e| i.materialize_displayed_row(e))
        })
    }

    /// Returns `true` when `vis_row` is a selectable data row (`data_row.is_some()`). Zero allocs.
    pub fn is_displayed_row_data(&self, vis_row: usize) -> bool {
        self.inner.with(|i| {
            i.displayed_rows
                .get(vis_row)
                .is_some_and(|e| e.data_row.is_some())
        })
    }

    /// Returns `true` when the displayed row at `vis_row` is currently selected. Zero allocs.
    pub fn is_displayed_row_selected(&self, vis_row: usize) -> bool {
        self.inner.with(|i| {
            i.displayed_rows
                .get(vis_row)
                .is_some_and(|e| i.state.selection.is_selected_key(i.key_str(e)))
        })
    }

    /// Returns hierarchical [`ProjectedRow`] metadata at `vis_row`, if any. Zero allocs.
    pub fn displayed_row_projected(&self, vis_row: usize) -> Option<ProjectedRow> {
        self.inner
            .with(|i| i.displayed_rows.get(vis_row).and_then(|e| e.projected))
    }

    /// Compact `Copy` remount identity key `(dataset_gen, key_hash, data_row, tree_node, spec_idx,
    /// is_expanded)` for `KeyedRemount` cell boundaries. Strictly zero allocations.
    pub fn cell_identity(&self, vis_row: usize, vis_col_idx: usize) -> Option<CellIdentityKey> {
        self.inner.with(|i| {
            let entry = i.displayed_rows.get(vis_row)?;
            let spec_idx = *i.state.columns.visible_spec_indices().get(vis_col_idx)?;
            let key_hash = ItemKey::from_hash(i.key_str(entry).as_bytes()).raw();
            let expanded = entry.projected.is_some_and(|p| p.is_expanded);
            Some((
                i.dataset_gen,
                key_hash,
                entry.data_row,
                entry.tree_node,
                spec_idx,
                expanded,
            ))
        })
    }

    /// Compact `Copy` remount identity key `(dataset_gen, key_hash, data_row, tree_node,
    /// is_expanded)` for responsive card `KeyedRemount` boundaries. Strictly zero allocations.
    pub fn row_identity(&self, vis_row: usize) -> Option<RowIdentityKey> {
        self.inner.with(|i| {
            let entry = i.displayed_rows.get(vis_row)?;
            let key_hash = ItemKey::from_hash(i.key_str(entry).as_bytes()).raw();
            let expanded = entry.projected.is_some_and(|p| p.is_expanded);
            Some((
                i.dataset_gen,
                key_hash,
                entry.data_row,
                entry.tree_node,
                expanded,
            ))
        })
    }

    /// Stable `ItemKey` hashed via `xxh64` from the row's stable key for `VirtualList` cards.
    pub fn displayed_item_key(&self, vis_row: usize) -> ItemKey {
        self.inner.with(|i| match i.displayed_rows.get(vis_row) {
            Some(entry) => ItemKey::from_hash(i.key_str(entry).as_bytes()),
            None => ItemKey::from_u64(vis_row as u64),
        })
    }

    /// Borrows `(row_key, col_id)` at `(vis_row, vis_col_idx)` without allocating to check whether
    /// that cell is currently being edited.
    pub fn is_slot_editing(&self, vis_row: usize, vis_col_idx: usize) -> bool {
        self.inner.with(|i| {
            let Some(entry) = i.displayed_rows.get(vis_row) else {
                return false;
            };
            let Some(&spec_idx) = i.state.columns.visible_spec_indices().get(vis_col_idx) else {
                return false;
            };
            let Some(spec) = i.state.columns.spec(spec_idx) else {
                return false;
            };
            i.state.edit.is_editing_cell(i.key_str(entry), &spec.id)
        })
    }

    /// Rebuilds the unified display projection (`filter -> sort -> hierarchy`) using separate
    /// reusable scratch buffers so:
    /// - Warmed sort/filter/hierarchy rebuilds perform **zero heap allocations**.
    /// - Observable state (`sort_keys`, `has_facets`, `displayed_rows`) stays 100% live and
    ///   unborrowed across user callbacks (`sort_comparator`, `row_key_fn`).
    /// - Reentrant dataset replacements (`dataset_gen` changed) are never clobbered.
    pub(crate) fn rebuild_projection(&self) -> bool {
        let (start_proj_gen, has_tree) = self.inner.with(|i| (i.projection_gen, i.tree.is_some()));
        if has_tree {
            return self.rebuild_hierarchy_projection(start_proj_gen);
        }
        if !self.ensure_flat_key_arena_borrow_free(start_proj_gen) {
            return false;
        }
        self.rebuild_flat_projection(start_proj_gen)
    }

    fn ensure_flat_key_arena_borrow_free(&self, start_proj_gen: u64) -> bool {
        let plan = self.inner.with_mut(|i| {
            if i.projection_gen != start_proj_gen || i.tree.is_some() {
                return Err(());
            }
            let target = i.flat_row_count;
            let ds_gen = i.dataset_gen;
            if i.row_key_fn.is_some() && i.arena_gen != ds_gen {
                // Invalidate cached custom row keys when dataset_gen advances (even same length!).
                i.row_key_arena.clear();
            }
            if i.row_key_arena.len() > target {
                i.row_key_arena.truncate(target);
            }
            let cur = i.row_key_arena.len();
            if cur == target {
                i.arena_gen = ds_gen;
                return Ok(None);
            }
            if let Some(ref mapper) = i.row_key_fn {
                Ok(Some((ds_gen, cur, target, Rc::clone(mapper))))
            } else {
                i.row_key_arena.reserve(target - cur);
                for dr in cur..target {
                    i.row_key_arena.push(format!("row-{dr}"));
                }
                i.arena_gen = ds_gen;
                Ok(None)
            }
        });
        let Ok(plan) = plan else {
            return false;
        };
        if let Some((ds_gen, cur, target, mapper)) = plan {
            // Invoke user row-key mapper outside any `inner` borrow!
            let mut computed = Vec::with_capacity(target - cur);
            for dr in cur..target {
                computed.push(mapper(dr));
            }
            return self.inner.with_mut(|i| {
                if i.projection_gen != start_proj_gen || i.dataset_gen != ds_gen || i.tree.is_some()
                {
                    return false;
                }
                if i.row_key_arena.len() == cur && i.flat_row_count >= target {
                    i.row_key_arena.extend(computed);
                    i.arena_gen = ds_gen;
                }
                true
            });
        }
        true
    }

    /// Restores a taken [`DataTableScratch`] back into `self.scratch`, retaining the largest warm
    /// buffer capacity independently for every individual buffer field. Zero heap allocations.
    pub(crate) fn restore_scratch(&self, mut taken: DataTableScratch) {
        self.scratch.with_mut(|cur| {
            if cur.index_buf.capacity() > taken.index_buf.capacity() {
                taken.index_buf = mem::take(&mut cur.index_buf);
            }
            taken
                .sort_snapshot
                .retain_larger_capacity_from(&mut cur.sort_snapshot);
            if cur.search_mask_buf.capacity() > taken.search_mask_buf.capacity() {
                taken.search_mask_buf = mem::take(&mut cur.search_mask_buf);
            }
            if cur.select_pos_buf.capacity() > taken.select_pos_buf.capacity() {
                taken.select_pos_buf = mem::take(&mut cur.select_pos_buf);
            }
            taken
                .hierarchy_scratch
                .retain_larger_buffers_from(&mut cur.hierarchy_scratch);
            *cur = taken;
        });
    }

    /// Computes the next editable `(vis_row, vis_col)` for `Tab` (`step > 0`) or `Shift+Tab`
    /// (`step < 0`), clamping stale coordinates safely and skipping non-editable group headers.
    pub fn next_editable_cell(
        &self,
        vis_row: usize,
        vis_col: usize,
        step: isize,
    ) -> Option<(usize, usize)> {
        self.inner.with(|i| {
            let rows = i.displayed_rows.len();
            let cols = i.state.columns.visible_count();
            if rows == 0 || cols == 0 || step == 0 {
                return None;
            }
            if step > 0 {
                if vis_row < rows
                    && let Some(next_col) = vis_col.checked_add(1)
                    && next_col < cols
                    && i.displayed_rows[vis_row].data_row.is_some()
                {
                    return Some((vis_row, next_col));
                }
                let start = vis_row.saturating_add(1).min(rows);
                let next_r = (start..rows).find(|&r| i.displayed_rows[r].data_row.is_some())?;
                Some((next_r, 0))
            } else {
                if vis_row < rows
                    && vis_col > 0
                    && vis_col <= cols
                    && i.displayed_rows[vis_row].data_row.is_some()
                {
                    return Some((vis_row, vis_col - 1));
                }
                let upper = vis_row.min(rows);
                let prev_r = (0..upper)
                    .rev()
                    .find(|&r| i.displayed_rows[r].data_row.is_some())?;
                Some((prev_r, cols - 1))
            }
        })
    }

    /// Resolves post-commit `Tab`/`Shift+Tab` navigation strictly against the post-callback
    /// projection (matching `committed_row_key` / `committed_col_id` when still present, or
    /// clamping safely when `EditCommitted` filtered/shrank/reordered rows). Never panics OOB.
    pub fn next_editable_cell_after_commit(
        &self,
        committed_row_key: &str,
        fallback_vis_row: usize,
        committed_col_id: &str,
        fallback_vis_col: usize,
        step: isize,
    ) -> Option<(usize, usize)> {
        let resolved = self.inner.with(|i| {
            let rows = i.displayed_rows.len();
            let cols = i.state.columns.visible_count();
            if rows == 0 || cols == 0 || step == 0 {
                return None;
            }
            let vis_cols = i.state.columns.visible_spec_indices();
            let col_idx = vis_cols
                .iter()
                .position(|&si| {
                    i.state
                        .columns
                        .spec(si)
                        .is_some_and(|s| s.id == committed_col_id)
                })
                .unwrap_or_else(|| fallback_vis_col.min(cols - 1));
            if let Some(row_idx) = i
                .displayed_rows
                .iter()
                .position(|e| i.key_str(e) == committed_row_key)
            {
                return Some((row_idx, col_idx, true));
            }
            // Committed row was filtered out or removed: pick nearest valid editable neighbor.
            if step > 0 {
                let start = fallback_vis_row.min(rows);
                let r = (start..rows)
                    .find(|&idx| i.displayed_rows[idx].data_row.is_some())
                    .or_else(|| {
                        (0..start)
                            .rev()
                            .find(|&idx| i.displayed_rows[idx].data_row.is_some())
                    })?;
                Some((r, 0, false))
            } else {
                let upper = fallback_vis_row.min(rows);
                let r = (0..upper)
                    .rev()
                    .find(|&idx| i.displayed_rows[idx].data_row.is_some())
                    .or_else(|| {
                        (upper..rows).find(|&idx| i.displayed_rows[idx].data_row.is_some())
                    })?;
                Some((r, cols - 1, false))
            }
        })?;
        if resolved.2 {
            self.next_editable_cell(resolved.0, resolved.1, step)
        } else {
            Some((resolved.0, resolved.1))
        }
    }

    fn rebuild_flat_projection(&self, start_proj_gen: u64) -> bool {
        let mut sc = self.scratch.with_mut(mem::take);
        let cmp_job = self.inner.with(|i| {
            if i.projection_gen != start_proj_gen || i.tree.is_some() {
                return None;
            }
            sc.index_buf.clear();
            if let Some(ref facets) = i.facets {
                sc.index_buf.extend_from_slice(facets.matching_rows());
            } else {
                sc.index_buf.extend(0..i.flat_row_count);
            }
            sc.sort_snapshot.copy_from(&i.state.sort);
            let cmp = if !i.state.sort.is_empty() {
                i.sort_comparator.as_ref().map(Rc::clone)
            } else {
                None
            };
            Some(cmp)
        });
        let Some(cmp_opt) = cmp_job else {
            self.restore_scratch(sc);
            return false;
        };

        if let Some(cmp) = cmp_opt {
            // Neither `inner` nor `scratch` is borrowed while invoking user comparator!
            sc.sort_snapshot
                .sort_indices_by(&mut sc.index_buf, |col, a, b| cmp(col, a, b));
        }

        let focus_changed = self.inner.with_mut(|i| {
            if i.projection_gen != start_proj_gen || i.tree.is_some() {
                return false;
            }
            i.displayed_rows.clear();
            for (vis_idx, &data_row) in sc.index_buf.iter().enumerate() {
                i.displayed_rows.push(DisplayedRowEntry {
                    visible_index: vis_idx,
                    data_row: Some(data_row),
                    tree_node: None,
                    projected: None,
                });
            }
            i.reconcile_focus()
        });
        self.restore_scratch(sc);
        focus_changed
    }

    fn rebuild_hierarchy_projection(&self, start_proj_gen: u64) -> bool {
        let mut sc = self.scratch.with_mut(mem::take);
        let meta = self.inner.with(|i| {
            if i.projection_gen != start_proj_gen {
                return None;
            }
            let tree = i.tree.as_ref().map(Rc::clone)?;
            sc.sort_snapshot.copy_from(&i.state.sort);
            let active_filter = i.facets.as_ref().is_some_and(|f| {
                f.active_selection_count() > 0 || f.matching_count() < f.row_count()
            });
            let cmp = if !i.state.sort.is_empty() {
                i.sort_comparator.as_ref().map(Rc::clone)
            } else {
                None
            };
            Some((tree, active_filter, cmp))
        });
        let Some((tree, active_filter, cmp_opt)) = meta else {
            self.restore_scratch(sc);
            return false;
        };

        // Neither `inner` nor `scratch` is borrowed across user comparators!
        let is_exp = |k: &String| self.inner.with(|i| i.projection.is_expanded(k));
        let row_ok = |di: usize| {
            self.inner
                .with(|i| i.facets.as_ref().is_none_or(|f| f.row_matches(di)))
        };
        let sort = &sc.sort_snapshot;
        match (active_filter, cmp_opt.as_ref()) {
            (false, None) => {
                let _ = sc.hierarchy_scratch.project_filtered_sorted_with_expanded(
                    &tree,
                    is_exp,
                    None::<fn(usize) -> bool>,
                    None::<fn(usize, usize) -> std::cmp::Ordering>,
                );
            }
            (true, None) => {
                let _ = sc.hierarchy_scratch.project_filtered_sorted_with_expanded(
                    &tree,
                    is_exp,
                    Some(row_ok),
                    None::<fn(usize, usize) -> std::cmp::Ordering>,
                );
            }
            (false, Some(cmp)) => {
                let _ = sc.hierarchy_scratch.project_filtered_sorted_with_expanded(
                    &tree,
                    is_exp,
                    None::<fn(usize) -> bool>,
                    Some(|a, b| sort.compare_rows(a, b, |col, x, y| cmp(col, x, y))),
                );
            }
            (true, Some(cmp)) => {
                let _ = sc.hierarchy_scratch.project_filtered_sorted_with_expanded(
                    &tree,
                    is_exp,
                    Some(row_ok),
                    Some(|a, b| sort.compare_rows(a, b, |col, x, y| cmp(col, x, y))),
                );
            }
        }

        let focus_changed = self.inner.with_mut(|i| {
            if i.projection_gen != start_proj_gen {
                return false;
            }
            let rows = sc.hierarchy_scratch.visible_rows();
            i.projection.copy_visible_from(rows);
            i.displayed_rows.clear();
            for (vis_idx, &row) in rows.iter().enumerate() {
                let data_row = match row.kind {
                    RowKind::Data { data_index } => Some(data_index),
                    RowKind::Group { .. } => None,
                };
                i.displayed_rows.push(DisplayedRowEntry {
                    visible_index: vis_idx,
                    data_row,
                    tree_node: Some(row.node_index),
                    projected: Some(row),
                });
            }
            i.reconcile_focus()
        });
        self.restore_scratch(sc);
        focus_changed
    }

    /// Updates actively hovered row index (for hover guideline fading).
    pub fn set_hovered_row(&self, row: Option<usize>) -> bool {
        let changed = self.inner.with_mut(|i| i.state.hover.set_hovered(row));
        if changed {
            bump_rev(self.hover_rev);
        }
        changed
    }

    /// Clears hover only when `row` is the currently hovered row.
    pub fn clear_hovered_row(&self, row: usize) -> bool {
        let changed = self.inner.with_mut(|i| i.state.hover.clear_if_matches(row));
        if changed {
            bump_rev(self.hover_rev);
        }
        changed
    }

    /// Currently hovered visible row index.
    pub fn hovered_row(&self) -> Option<usize> {
        self.inner.with(|i| i.state.hover.hovered_row())
    }

    /// Bottom guideline opacity (`0.0` or `1.0`) for `row` (fades under hovered row & row above).
    pub fn bottom_guideline_opacity(&self, row: usize) -> f32 {
        self.inner
            .with(|i| i.state.hover.bottom_guideline_opacity(row))
    }

    /// Builds a [`RowDragPayload`] for `lead_row` / `lead_key`.
    pub fn build_row_drag_payload(
        &self,
        lead_row: usize,
        lead_key: String,
        pointer_x: f32,
        pointer_y: f32,
    ) -> RowDragPayload<String> {
        let dragged_keys = self.inner.with(|i| {
            if i.state.selection.is_selected_key(&lead_key) {
                let mut keys: Vec<String> =
                    i.state.selection.selected_keys().iter().cloned().collect();
                keys.sort();
                keys
            } else {
                vec![lead_key.clone()]
            }
        });
        RowDragPayload {
            lead_key,
            lead_row,
            dragged_keys,
            pointer_x,
            pointer_y,
        }
    }
}

impl DataTableInner {
    #[inline]
    pub(crate) fn key_ref(&self, entry: &DisplayedRowEntry) -> Option<&String> {
        if let Some(node_idx) = entry.tree_node
            && let Some(ref tree) = self.tree
        {
            return tree.nodes().get(node_idx).map(|n| &n.key);
        }
        entry.data_row.and_then(|dr| self.row_key_arena.get(dr))
    }

    /// Borrows the stable row key for `entry` with **zero heap allocations**.
    #[inline]
    pub(crate) fn key_str(&self, entry: &DisplayedRowEntry) -> &str {
        self.key_ref(entry).map_or("", String::as_str)
    }

    pub(crate) fn materialize_displayed_row(&self, entry: &DisplayedRowEntry) -> DisplayedRow {
        DisplayedRow {
            visible_index: entry.visible_index,
            data_row: entry.data_row,
            row_key: self.key_str(entry).to_owned(),
            projected: entry.projected,
        }
    }

    /// Reconciles stored roving focus against rebuilt displayed rows and visible columns so the
    /// body grid never loses its sole `tabindex=0` stop after filter/hide/resize/shrink.
    pub(crate) fn reconcile_focus(&mut self) -> bool {
        let rows = self.displayed_rows.len();
        let cols = self.state.columns.visible_count();
        let prev_f = self.focused_cell;
        let prev_r = self.focus_request;
        if rows == 0 || cols == 0 {
            self.focused_cell = None;
            self.focus_request = None;
        } else {
            if let Some((r, c)) = self.focused_cell {
                self.focused_cell = Some((r.min(rows - 1), c.min(cols - 1)));
            }
            if let Some((r, c)) = self.focus_request
                && (r >= rows || c >= cols)
            {
                self.focus_request = None;
            }
        }
        self.focused_cell != prev_f || self.focus_request != prev_r
    }
}
