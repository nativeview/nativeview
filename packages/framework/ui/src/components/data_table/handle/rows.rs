//! Row-level operations on [`crate::components::data_table::handle::DataTableHandle`]: hierarchy,
//! incremental facets, zero-alloc selection, stable-key inline cell editing (with borrow-safe
//! validator invocation), roving keyboard focus + real focus transfer, hover guidelines, and row
//! drag-out payloads.

use std::mem;
use std::rc::Rc;

use nativeview_primitives::data_table::{
    FacetDef, FacetFilterEngine, HierarchyKeyAction, HierarchyTree, SelectAllState,
};
use nativeview_reactive::batch;

use crate::components::data_table::handle::{DataTableHandle, DisplayedRowEntry, bump_rev};

fn fill_selectable_positions(displayed: &[DisplayedRowEntry], buf: &mut Vec<usize>) {
    buf.clear();
    for (idx, e) in displayed.iter().enumerate() {
        if e.data_row.is_some() {
            buf.push(idx);
        }
    }
}

#[inline]
fn borrowed_selectable_key<'a>(
    displayed: &'a [DisplayedRowEntry],
    pos_buf: &[usize],
    tree: Option<&'a Rc<HierarchyTree<String>>>,
    arena: &'a [String],
    empty: &'a String,
    p: usize,
) -> &'a String {
    let e = &displayed[pos_buf[p]];
    if let Some(ni) = e.tree_node
        && let Some(t) = tree
        && let Some(n) = t.nodes().get(ni)
    {
        return &n.key;
    }
    e.data_row.and_then(|dr| arena.get(dr)).unwrap_or(empty)
}

impl DataTableHandle {
    /// Attaches a hierarchical [`HierarchyTree`], resets previous expansion state to
    /// `initial_expanded`, and rebuilds the unified display projection in a single pass.
    pub fn set_hierarchy(&self, tree: HierarchyTree<String>, initial_expanded: &[&str]) {
        self.inner.with_mut(|i| {
            i.projection
                .reset_expanded(initial_expanded.iter().map(|&k| k.to_owned()));
            i.tree = Some(Rc::new(tree));
            i.dataset_gen = i.dataset_gen.wrapping_add(1);
            i.projection_gen = i.projection_gen.wrapping_add(1);
        });
        let focus_changed = self.rebuild_projection();
        batch(|| {
            bump_rev(self.hierarchy_rev);
            bump_rev(self.rows_rev);
            bump_rev(self.selection_rev);
            if focus_changed {
                bump_rev(self.focus_rev);
            }
        });
    }

    /// Returns `true` when a hierarchical tree/group model is attached.
    pub fn has_hierarchy(&self) -> bool {
        self.inner.with(|i| i.tree.is_some())
    }

    /// Toggles expansion of hierarchical row/group `key` preserving active filter and sort.
    pub fn toggle_row_expand(&self, key: &str) -> Option<bool> {
        let res = self.inner.with_mut(|i| {
            i.tree.as_ref()?;
            let next = i.projection.toggle_expanded_only(key.to_owned());
            i.projection_gen = i.projection_gen.wrapping_add(1);
            Some(next)
        });
        if res.is_some() {
            let focus_changed = self.rebuild_projection();
            batch(|| {
                bump_rev(self.hierarchy_rev);
                bump_rev(self.rows_rev);
                bump_rev(self.selection_rev);
                if focus_changed {
                    bump_rev(self.focus_rev);
                }
            });
        }
        res
    }

    /// Expands all groups/branches in the attached hierarchy preserving active filter and sort.
    pub fn expand_all(&self) -> bool {
        let changed = self.inner.with_mut(|i| {
            let Some(ref tree) = i.tree else {
                return false;
            };
            let c = i.projection.expand_all_only(tree);
            if c {
                i.projection_gen = i.projection_gen.wrapping_add(1);
            }
            c
        });
        if changed {
            let focus_changed = self.rebuild_projection();
            batch(|| {
                bump_rev(self.hierarchy_rev);
                bump_rev(self.rows_rev);
                bump_rev(self.selection_rev);
                if focus_changed {
                    bump_rev(self.focus_rev);
                }
            });
        }
        changed
    }

    /// Collapses all groups/branches in the attached hierarchy preserving active filter and sort.
    pub fn collapse_all(&self) -> bool {
        let changed = self.inner.with_mut(|i| {
            if i.tree.is_none() {
                return false;
            }
            let c = i.projection.collapse_all_only();
            if c {
                i.projection_gen = i.projection_gen.wrapping_add(1);
            }
            c
        });
        if changed {
            let focus_changed = self.rebuild_projection();
            batch(|| {
                bump_rev(self.hierarchy_rev);
                bump_rev(self.rows_rev);
                bump_rev(self.selection_rev);
                if focus_changed {
                    bump_rev(self.focus_rev);
                }
            });
        }
        changed
    }

    /// Handles treegrid `ArrowRight`/`ArrowLeft` on `vis_row` strictly against the active
    /// filtered/sorted display projection and transfers real keyboard focus on `FocusRow`.
    pub fn handle_hierarchy_key(
        &self,
        vis_row: usize,
        key: &str,
        is_rtl: bool,
    ) -> Option<HierarchyKeyAction> {
        let act = self.inner.with_mut(|i| {
            let tree = i.tree.as_ref()?;
            let act = i
                .projection
                .handle_key_in_current_view(vis_row, key, is_rtl, tree, false);
            if matches!(
                act,
                Some(HierarchyKeyAction::Expanded(_) | HierarchyKeyAction::Collapsed(_))
            ) {
                i.projection_gen = i.projection_gen.wrapping_add(1);
            }
            act
        });
        match act {
            Some(HierarchyKeyAction::Expanded(_) | HierarchyKeyAction::Collapsed(_)) => {
                let focus_changed = self.rebuild_projection();
                batch(|| {
                    bump_rev(self.hierarchy_rev);
                    bump_rev(self.rows_rev);
                    if focus_changed {
                        bump_rev(self.focus_rev);
                    }
                });
            }
            Some(HierarchyKeyAction::FocusRow(target)) => {
                let col = self.focused_cell().map_or(0, |(_, c)| c);
                let _ = self.request_focus_cell(target, col);
            }
            None => {}
        }
        act
    }

    /// Attaches an incremental [`FacetFilterEngine`] and rebuilds the unified display projection.
    pub fn set_facets(&self, engine: FacetFilterEngine) {
        self.inner.with_mut(|i| {
            i.flat_row_count = engine.row_count();
            i.facets = Some(engine);
            i.dataset_gen = i.dataset_gen.wrapping_add(1);
            i.projection_gen = i.projection_gen.wrapping_add(1);
        });
        let focus_changed = self.rebuild_projection();
        batch(|| {
            bump_rev(self.facet_rev);
            bump_rev(self.rows_rev);
            bump_rev(self.selection_rev);
            if focus_changed {
                bump_rev(self.focus_rev);
            }
        });
    }

    /// Returns `true` when a faceted filter engine is attached.
    pub fn has_facets(&self) -> bool {
        self.inner.with(|i| i.facets.is_some())
    }

    /// Returns all facet definitions.
    pub fn facet_defs(&self) -> Vec<FacetDef> {
        self.inner.with(|i| {
            let Some(ref f) = i.facets else {
                return Vec::new();
            };
            (0..f.facet_count())
                .filter_map(|idx| f.facet_def(idx).cloned())
                .collect()
        })
    }

    /// Live disjunctive count of option `(facet_idx, value_id)`. Zero allocations.
    pub fn facet_count_of(&self, facet_idx: usize, value_id: usize) -> usize {
        self.inner.with(|i| {
            i.facets
                .as_ref()
                .map_or(0, |f| f.facet_count_of(facet_idx, value_id))
        })
    }

    /// Live disjunctive counts for facet `facet_idx`.
    pub fn facet_counts(&self, facet_idx: usize) -> Vec<usize> {
        self.inner.with(|i| {
            i.facets
                .as_ref()
                .map_or_else(Vec::new, |f| f.facet_counts(facet_idx).to_vec())
        })
    }

    /// Returns `true` when `(facet_idx, value_id)` is selected. Zero allocations.
    pub fn is_facet_selected(&self, facet_idx: usize, value_id: usize) -> bool {
        self.inner.with(|i| {
            i.facets
                .as_ref()
                .is_some_and(|f| f.is_selected(facet_idx, value_id))
        })
    }

    /// Toggles `(facet_idx, value_id)` incrementally and rebuilds displayed rows with zero allocs.
    pub fn toggle_facet(&self, facet_idx: usize, value_id: usize) -> Option<bool> {
        let res = self.inner.with_mut(|i| {
            let next = i.facets.as_mut()?.toggle_value(facet_idx, value_id)?;
            i.projection_gen = i.projection_gen.wrapping_add(1);
            Some(next)
        });
        if res.is_some() {
            let focus_changed = self.rebuild_projection();
            batch(|| {
                bump_rev(self.facet_rev);
                bump_rev(self.rows_rev);
                bump_rev(self.selection_rev);
                if focus_changed {
                    bump_rev(self.focus_rev);
                }
            });
        }
        res
    }

    /// Clears all active facet selections.
    pub fn clear_all_facets(&self) -> bool {
        let changed = self.inner.with_mut(|i| {
            let c = i.facets.as_mut().is_some_and(FacetFilterEngine::clear_all);
            if c {
                i.projection_gen = i.projection_gen.wrapping_add(1);
            }
            c
        });
        if changed {
            let focus_changed = self.rebuild_projection();
            batch(|| {
                bump_rev(self.facet_rev);
                bump_rev(self.rows_rev);
                bump_rev(self.selection_rev);
                if focus_changed {
                    bump_rev(self.focus_rev);
                }
            });
        }
        changed
    }

    /// Updates free-text search predicate on the attached [`FacetFilterEngine`], moving out the
    /// reusable `DataTableScratch` via allocation-free `mem::take` so NEITHER `inner` NOR `scratch`
    /// is borrowed during `predicate(r)`, and verifying `projection_gen` + row count before publishing.
    pub fn set_facet_search_mask(&self, mut predicate: impl FnMut(usize) -> bool) -> bool {
        let meta = self
            .inner
            .with(|i| i.facets.as_ref().map(|f| (i.projection_gen, f.row_count())));
        let Some((start_proj_gen, n)) = meta else {
            return false;
        };
        let mut sc = self.scratch.with_mut(mem::take);
        sc.search_mask_buf.clear();
        for r in 0..n {
            sc.search_mask_buf.push(predicate(r));
        }
        let changed = self.inner.with_mut(|i| {
            if i.projection_gen != start_proj_gen {
                return false;
            }
            let Some(ref mut facets) = i.facets else {
                return false;
            };
            if facets.row_count() != n {
                return false;
            }
            let c = facets.set_search_mask(|r| sc.search_mask_buf[r]);
            if c {
                i.projection_gen = i.projection_gen.wrapping_add(1);
            }
            c
        });
        self.restore_scratch(sc);
        if changed {
            let focus_changed = self.rebuild_projection();
            batch(|| {
                bump_rev(self.facet_rev);
                bump_rev(self.rows_rev);
                bump_rev(self.selection_rev);
                if focus_changed {
                    bump_rev(self.focus_rev);
                }
            });
        }
        changed
    }

    /// Matching source row indices when a [`FacetFilterEngine`] is attached.
    pub fn matching_rows(&self) -> Option<Vec<usize>> {
        self.inner
            .with(|i| i.facets.as_ref().map(|f| f.matching_rows().to_vec()))
    }

    /// Number of selected rows. Zero allocations.
    pub fn selected_count(&self) -> usize {
        self.inner.with(|i| i.state.selection.selected_count())
    }

    /// Returns `true` when `row_key` is selected. Strictly **zero allocations**.
    pub fn is_row_selected(&self, row_key: &str) -> bool {
        self.inner
            .with(|i| i.state.selection.is_selected_key(row_key))
    }

    /// Returns all currently selected row keys.
    pub fn selected_keys(&self) -> Vec<String> {
        self.inner
            .with(|i| i.state.selection.selected_keys().iter().cloned().collect())
    }

    /// Non-contiguous toggle (O(1), zero intermediate clones) or `Shift`-range selection over
    /// borrowed keys reusing `scratch.select_pos_buf`.
    pub fn select_row_interaction(&self, row_key: String, shift: bool) -> usize {
        let count = if !shift {
            self.inner.with_mut(|i| {
                let _ = i.state.selection.toggle_row(row_key);
                i.state.selection.selected_count()
            })
        } else {
            self.inner.with_mut(|i| {
                self.scratch.with_mut(|sc| {
                    fill_selectable_positions(&i.displayed_rows, &mut sc.select_pos_buf);
                    let empty = String::new();
                    let displayed = &i.displayed_rows;
                    let tree = i.tree.as_ref();
                    let arena = &i.row_key_arena;
                    let pos_buf = &sc.select_pos_buf;
                    i.state
                        .selection
                        .select_range_to_by(row_key, pos_buf.len(), |p| {
                            borrowed_selectable_key(displayed, pos_buf, tree, arena, &empty, p)
                        })
                })
            })
        };
        bump_rev(self.selection_rev);
        count
    }

    /// Computes filter-aware [`SelectAllState`] strictly over the active displayed order.
    /// Strictly **zero allocations**.
    pub fn select_all_state(&self) -> SelectAllState {
        self.inner.with(|i| {
            i.state.selection.select_all_state_iter(
                i.displayed_rows
                    .iter()
                    .filter(|e| e.data_row.is_some())
                    .map(|e| i.key_str(e)),
            )
        })
    }

    /// Toggles the filter-aware Select-All header checkbox over active displayed rows reusing
    /// `scratch.select_pos_buf`.
    pub fn toggle_select_all(&self) -> SelectAllState {
        let next = self.inner.with_mut(|i| {
            self.scratch.with_mut(|sc| {
                fill_selectable_positions(&i.displayed_rows, &mut sc.select_pos_buf);
                let empty = String::new();
                let displayed = &i.displayed_rows;
                let tree = i.tree.as_ref();
                let arena = &i.row_key_arena;
                let pos_buf = &sc.select_pos_buf;
                i.state.selection.toggle_select_all_by(pos_buf.len(), |p| {
                    borrowed_selectable_key(displayed, pos_buf, tree, arena, &empty, p)
                })
            })
        });
        bump_rev(self.selection_rev);
        next
    }

    /// Clears all selected rows.
    pub fn clear_selection(&self) -> bool {
        let changed = self.inner.with_mut(|i| i.state.selection.clear());
        if changed {
            bump_rev(self.selection_rev);
        }
        changed
    }
}
