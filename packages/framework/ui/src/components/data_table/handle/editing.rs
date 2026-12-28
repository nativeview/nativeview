//! Inline cell editing and roving keyboard focus operations on
//! [`crate::components::data_table::handle::DataTableHandle`].

use nativeview_primitives::data_table::{
    ActiveCellEdit, CellEditCommitOutcome, CellEditCommitRequest, CellEditPhase,
};

use crate::components::data_table::handle::{DataTableHandle, bump_rev};

impl DataTableHandle {
    /// Starts inline editing on stable `(row_key, col_id)` with `initial_value`.
    pub fn start_edit(
        &self,
        row_key: impl Into<String>,
        col_id: impl Into<String>,
        initial_value: impl Into<String>,
    ) -> bool {
        let ok = self
            .inner
            .with_mut(|i| i.state.edit.start(row_key, col_id, initial_value));
        if ok {
            bump_rev(self.edit_rev);
        }
        ok
    }

    /// Updates active inline edit draft.
    pub fn update_edit_draft(&self, draft: impl Into<String>) -> bool {
        let ok = self.inner.with_mut(|i| i.state.edit.update_draft(draft));
        if ok {
            bump_rev(self.edit_rev);
        }
        ok
    }

    /// Cancels active inline edit (`Escape`).
    pub fn cancel_edit(&self) -> Option<(String, String, String)> {
        let res = self.inner.with_mut(|i| i.state.edit.cancel());
        if res.is_some() {
            bump_rev(self.edit_rev);
        }
        res
    }

    /// Begins async validation commit for the active inline edit.
    pub fn begin_edit_commit(
        &self,
        move_col_delta: Option<isize>,
    ) -> Option<CellEditCommitRequest> {
        let req = self
            .inner
            .with_mut(|i| i.state.edit.begin_commit(move_col_delta));
        if req.is_some() {
            bump_rev(self.edit_rev);
        }
        req
    }

    /// Commits active inline edit with a synchronous validator invoked **outside** any internal
    /// `StoredValue` borrow so validators reading `table` never trigger a borrow panic.
    pub fn commit_edit_sync(
        &self,
        move_col_delta: Option<isize>,
        validator: impl FnOnce(&str, &str, &str) -> Result<(), String>,
    ) -> CellEditCommitOutcome {
        let req = self
            .inner
            .with_mut(|i| i.state.edit.begin_commit(move_col_delta));
        let Some(req) = req else {
            return CellEditCommitOutcome::NoActiveEdit;
        };
        let result = validator(&req.row_key, &req.col_id, &req.value);
        let out = self
            .inner
            .with_mut(|i| i.state.edit.resolve_async(req.token, result));
        bump_rev(self.edit_rev);
        out
    }

    /// Resolves an in-flight async validation commit by `token`.
    pub fn resolve_edit_async(
        &self,
        token: u64,
        result: Result<(), String>,
    ) -> CellEditCommitOutcome {
        let out = self
            .inner
            .with_mut(|i| i.state.edit.resolve_async(token, result));
        bump_rev(self.edit_rev);
        out
    }

    /// Active inline cell edit snapshot, if any.
    pub fn active_edit(&self) -> Option<ActiveCellEdit> {
        self.inner.with(|i| i.state.edit.active().cloned())
    }

    /// Current inline edit phase.
    pub fn edit_phase(&self) -> CellEditPhase {
        self.inner.with(|i| i.state.edit.phase())
    }

    /// Current inline edit validation error, if any.
    pub fn edit_error(&self) -> Option<String> {
        self.inner
            .with(|i| i.state.edit.error().map(ToOwned::to_owned))
    }

    /// Returns `true` when stable `(row_key, col_id)` is actively editing. Zero allocations.
    pub fn is_editing_cell(&self, row_key: &str, col_id: &str) -> bool {
        self.inner
            .with(|i| i.state.edit.is_editing_cell(row_key, col_id))
    }

    /// Currently focused `(vis_row, vis_col)` cell coordinate for roving keyboard navigation.
    pub fn focused_cell(&self) -> Option<(usize, usize)> {
        self.inner.with(|i| i.focused_cell)
    }

    /// Active programmatic focus target awaiting host/DOM `Interaction::autofocus` handoff.
    pub fn focus_request(&self) -> Option<(usize, usize)> {
        self.inner.with(|i| i.focus_request)
    }

    /// Updates logical roving focus `(vis_row, vis_col)` without forcing programmatic autofocus.
    pub fn set_focused_cell(&self, coord: Option<(usize, usize)>) -> bool {
        let changed = self.inner.with_mut(|i| {
            let clamped = coord.and_then(|(r, c)| {
                let rows = i.displayed_rows.len();
                let cols = i.state.columns.visible_count();
                if rows == 0 || cols == 0 {
                    None
                } else {
                    Some((r.min(rows - 1), c.min(cols - 1)))
                }
            });
            if i.focused_cell == clamped && i.focus_request.is_none() {
                false
            } else {
                i.focused_cell = clamped;
                i.focus_request = None;
                true
            }
        });
        if changed {
            bump_rev(self.focus_rev);
        }
        changed
    }

    /// Moves roving focus to `(vis_row, vis_col)` AND requests real host/DOM focus transfer +
    /// scroll-into-view.
    pub fn request_focus_cell(&self, vis_row: usize, vis_col: usize) -> Option<(usize, usize)> {
        let clamped = self.inner.with_mut(|i| {
            let rows = i.displayed_rows.len();
            let cols = i.state.columns.visible_count();
            if rows == 0 || cols == 0 {
                return None;
            }
            let target = (vis_row.min(rows - 1), vis_col.min(cols - 1));
            i.focused_cell = Some(target);
            i.focus_request = Some(target);
            Some(target)
        });
        if clamped.is_some() {
            bump_rev(self.focus_rev);
        }
        clamped
    }

    /// Syncs logical focus when host/DOM focus lands on `(vis_row, vis_col)` and clears pending
    /// `focus_request` so future keyboard moves emit a clean `false -> true` autofocus edge.
    pub fn on_cell_dom_focused(&self, vis_row: usize, vis_col: usize) {
        let changed = self.inner.with_mut(|i| {
            let prev_f = i.focused_cell;
            let prev_r = i.focus_request;
            i.focused_cell = Some((vis_row, vis_col));
            if i.focus_request == Some((vis_row, vis_col)) {
                i.focus_request = None;
            }
            i.focused_cell != prev_f || i.focus_request != prev_r
        });
        if changed {
            bump_rev(self.focus_rev);
        }
    }

    /// Moves roving keyboard focus from `(vis_row, vis_col)` on `Arrow*` / `Home` / `End`,
    /// transferring real focus and scrolling the target cell into view.
    pub fn move_focus_key(
        &self,
        vis_row: usize,
        vis_col: usize,
        key: &str,
        is_rtl: bool,
    ) -> Option<(usize, usize)> {
        let rows = self.displayed_len();
        let cols = self.visible_column_count();
        if rows == 0 || cols == 0 {
            return None;
        }
        let next = match key {
            "ArrowUp" => Some((vis_row.saturating_sub(1), vis_col)),
            "ArrowDown" => Some(((vis_row + 1).min(rows - 1), vis_col)),
            "ArrowLeft" => Some((
                vis_row,
                if is_rtl {
                    (vis_col + 1).min(cols - 1)
                } else {
                    vis_col.saturating_sub(1)
                },
            )),
            "ArrowRight" => Some((
                vis_row,
                if is_rtl {
                    vis_col.saturating_sub(1)
                } else {
                    (vis_col + 1).min(cols - 1)
                },
            )),
            "Home" => Some((vis_row, 0)),
            "End" => Some((vis_row, cols - 1)),
            _ => None,
        }?;
        self.request_focus_cell(next.0, next.1)
    }
}
