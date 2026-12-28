//! Headless inline cell edit lifecycle state machine keyed by stable `(row_key, col_id)`:
//! `Enter`/`F2`/double-click edit entry, `Escape` cancel, `Enter`/`Tab`/`Shift+Tab`/blur commit,
//! and synchronous + asynchronous validation with stale-token cancellation and error feedback.

/// Current phase of an inline cell edit session.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CellEditPhase {
    /// No cell is currently being edited.
    #[default]
    Idle = 0,
    /// User is actively modifying the cell draft.
    Editing = 1,
    /// An async validator is running for the submitted draft.
    Validating = 2,
    /// Validation failed; editor remains open displaying `error` with `aria-invalid="true"`.
    Invalid = 3,
}

/// Active inline cell edit snapshot keyed by stable `(row_key, col_id)` so sorting, filtering, or
/// column reordering never attaches edits to the wrong row or column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveCellEdit {
    /// Stable row identifier.
    pub row_key: String,
    /// Stable column identifier.
    pub col_id: String,
    /// Snapshot of the cell's value before editing started (restored on cancel).
    pub original: String,
    /// Live editable draft text.
    pub draft: String,
    /// Current lifecycle phase.
    pub phase: CellEditPhase,
    /// Validation error message when [`CellEditPhase::Invalid`].
    pub error: Option<String>,
    /// Monotonic validation token guarding against stale async validator completions.
    pub token: u64,
}

/// Pending commit payload emitted when user presses `Enter`/`Tab` or blurs the cell editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellEditCommitRequest {
    /// Stable row identifier.
    pub row_key: String,
    /// Stable column identifier.
    pub col_id: String,
    /// Proposed new value.
    pub value: String,
    /// Monotonic token to pass back to [`CellEditState::resolve_async`].
    pub token: u64,
    /// Optional post-commit horizontal cell navigation (`Some(1)` for `Tab`, `Some(-1)` for
    /// `Shift+Tab`).
    pub move_col_delta: Option<isize>,
}

/// Outcome of synchronous or asynchronous cell edit commit validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CellEditCommitOutcome {
    /// Validation succeeded and the edit session closed cleanly.
    Committed {
        /// Stable row identifier.
        row_key: String,
        /// Stable column identifier.
        col_id: String,
        /// Validated committed value.
        value: String,
        /// Optional post-commit horizontal step (`Tab` / `Shift+Tab`).
        move_col_delta: Option<isize>,
    },
    /// Validation failed; editor stays open with error message.
    Invalid {
        /// Stable row identifier.
        row_key: String,
        /// Stable column identifier.
        col_id: String,
        /// User-facing validation error message.
        error: String,
    },
    /// Async completion arrived after user cancelled, changed draft, or started another edit.
    StaleIgnored,
    /// No active edit session was open.
    NoActiveEdit,
}

/// Key action resolved by [`CellEditState::handle_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellEditKeyAction {
    /// Not handled by the edit lifecycle.
    None,
    /// Enter inline edit mode on the currently focused cell (`Enter` / `F2`).
    StartEdit,
    /// Cancel edit and restore original value (`Escape`).
    Cancel,
    /// Commit edit (`Enter`, `Tab`, `Shift+Tab`) with optional column advance delta.
    Commit {
        /// `None` for `Enter`, `Some(1)` for `Tab`, `Some(-1)` for `Shift+Tab`.
        move_col_delta: Option<isize>,
    },
}

/// Headless inline cell edit lifecycle controller supporting sync and async validation.
#[derive(Debug, Clone, Default)]
pub struct CellEditState {
    active: Option<ActiveCellEdit>,
    next_token: u64,
    pending_move_delta: Option<isize>,
}

impl CellEditState {
    /// Creates an idle [`CellEditState`].
    pub const fn new() -> Self {
        Self {
            active: None,
            next_token: 0,
            pending_move_delta: None,
        }
    }

    /// Current active edit, if any. Zero allocations.
    #[inline]
    pub fn active(&self) -> Option<&ActiveCellEdit> {
        self.active.as_ref()
    }

    /// Current lifecycle phase. Zero allocations.
    #[inline]
    pub fn phase(&self) -> CellEditPhase {
        self.active
            .as_ref()
            .map_or(CellEditPhase::Idle, |a| a.phase)
    }

    /// Returns `true` when any cell is currently being edited or validated.
    #[inline]
    pub fn is_editing(&self) -> bool {
        self.active.is_some()
    }

    /// Returns `true` when `(row_key, col_id)` is the active editing cell. Zero allocations.
    #[inline]
    pub fn is_editing_cell(&self, row_key: &str, col_id: &str) -> bool {
        self.active
            .as_ref()
            .is_some_and(|a| a.row_key == row_key && a.col_id == col_id)
    }

    /// Current validation error message, if [`CellEditPhase::Invalid`]. Zero allocations.
    #[inline]
    pub fn error(&self) -> Option<&str> {
        self.active.as_ref().and_then(|a| a.error.as_deref())
    }

    /// Enters edit mode for `(row_key, col_id)` seeded with `initial_value`.
    pub fn start(
        &mut self,
        row_key: impl Into<String>,
        col_id: impl Into<String>,
        initial_value: impl Into<String>,
    ) -> bool {
        let initial = initial_value.into();
        self.next_token = self.next_token.wrapping_add(1).max(1);
        self.pending_move_delta = None;
        self.active = Some(ActiveCellEdit {
            row_key: row_key.into(),
            col_id: col_id.into(),
            draft: initial.clone(),
            original: initial,
            phase: CellEditPhase::Editing,
            error: None,
            token: self.next_token,
        });
        true
    }

    /// Updates the live draft string, clearing any previous validation error and invalidating
    /// any in-flight async validation token.
    pub fn update_draft(&mut self, next_draft: impl Into<String>) -> bool {
        let Some(active) = self.active.as_mut() else {
            return false;
        };
        self.next_token = self.next_token.wrapping_add(1).max(1);
        active.draft = next_draft.into();
        active.phase = CellEditPhase::Editing;
        active.error = None;
        active.token = self.next_token;
        self.pending_move_delta = None;
        true
    }

    /// Cancels the active edit session (invalidating any pending async validation).
    /// Returns the cancelled `(row_key, col_id, original)` tuple.
    pub fn cancel(&mut self) -> Option<(String, String, String)> {
        self.pending_move_delta = None;
        self.next_token = self.next_token.wrapping_add(1).max(1);
        self.active
            .take()
            .map(|a| (a.row_key, a.col_id, a.original))
    }

    /// Begins an asynchronous validation commit (`Enter` / `Tab` / blur).
    pub fn begin_commit(&mut self, move_col_delta: Option<isize>) -> Option<CellEditCommitRequest> {
        let active = self.active.as_mut()?;
        if active.phase == CellEditPhase::Validating {
            return None;
        }
        self.next_token = self.next_token.wrapping_add(1).max(1);
        active.token = self.next_token;
        active.phase = CellEditPhase::Validating;
        active.error = None;
        self.pending_move_delta = move_col_delta;
        Some(CellEditCommitRequest {
            row_key: active.row_key.clone(),
            col_id: active.col_id.clone(),
            value: active.draft.clone(),
            token: active.token,
            move_col_delta,
        })
    }

    /// Runs synchronous validation immediately and commits or enters [`CellEditPhase::Invalid`].
    pub fn commit_sync(
        &mut self,
        move_col_delta: Option<isize>,
        validator: impl FnOnce(&str, &str, &str) -> Result<(), String>,
    ) -> CellEditCommitOutcome {
        let Some(req) = self.begin_commit(move_col_delta) else {
            return CellEditCommitOutcome::NoActiveEdit;
        };
        let res = validator(&req.row_key, &req.col_id, &req.value);
        self.resolve_async(req.token, res)
    }

    /// Completes an in-flight async validation started by [`Self::begin_commit`].
    pub fn resolve_async(
        &mut self,
        token: u64,
        result: Result<(), String>,
    ) -> CellEditCommitOutcome {
        let Some(active) = self.active.as_mut() else {
            return CellEditCommitOutcome::StaleIgnored;
        };
        if active.token != token || active.phase != CellEditPhase::Validating {
            return CellEditCommitOutcome::StaleIgnored;
        }
        match result {
            Ok(()) => {
                let delta = self.pending_move_delta.take();
                let Some(done) = self.active.take() else {
                    return CellEditCommitOutcome::NoActiveEdit;
                };
                CellEditCommitOutcome::Committed {
                    row_key: done.row_key,
                    col_id: done.col_id,
                    value: done.draft,
                    move_col_delta: delta,
                }
            }
            Err(err) => {
                active.phase = CellEditPhase::Invalid;
                active.error = Some(err.clone());
                self.pending_move_delta = None;
                CellEditCommitOutcome::Invalid {
                    row_key: active.row_key.clone(),
                    col_id: active.col_id.clone(),
                    error: err,
                }
            }
        }
    }

    /// Maps a keyboard event to a [`CellEditKeyAction`] respecting IME composition (`is_composing`).
    /// Zero allocations.
    #[inline]
    pub fn handle_key(&self, key: &str, shift: bool, is_composing: bool) -> CellEditKeyAction {
        if is_composing {
            return CellEditKeyAction::None;
        }
        match self.phase() {
            CellEditPhase::Idle => match key {
                "Enter" | "F2" => CellEditKeyAction::StartEdit,
                _ => CellEditKeyAction::None,
            },
            CellEditPhase::Editing | CellEditPhase::Invalid => match key {
                "Escape" => CellEditKeyAction::Cancel,
                "Enter" => CellEditKeyAction::Commit {
                    move_col_delta: None,
                },
                "Tab" => CellEditKeyAction::Commit {
                    move_col_delta: Some(if shift { -1 } else { 1 }),
                },
                _ => CellEditKeyAction::None,
            },
            CellEditPhase::Validating => {
                if key == "Escape" {
                    CellEditKeyAction::Cancel
                } else {
                    CellEditKeyAction::None
                }
            }
        }
    }
}
