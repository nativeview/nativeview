//! Headless inline direct-manipulation edit state machine ([`InlineEditState`]) and
//! disposed-scope-safe reactive handle ([`InlineEditHandle`] / [`use_inline_edit`]) supporting
//! click/Enter/Space activation, Enter commit, Escape cancel, IME composition guard, configurable
//! blur-commit / blur-cancel behavior, and validation error feedback.

use nativeview_reactive::LocalSignal;

/// Behavior when focus leaves an active inline editor (`on_blur`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InlineEditBlurBehavior {
    /// Validate and commit the draft on blur (default, matching macOS Finder / Linear / Notion).
    #[default]
    Commit,
    /// Discard the draft and revert to the committed value on blur.
    Cancel,
}

/// Action outcome emitted by [`InlineEditState`] transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InlineEditAction {
    /// Event produced no state transition (e.g. IME composition active or unbound key).
    None,
    /// Transitioned from read mode into edit mode.
    Started,
    /// Draft passed validation and committed as the new value; returned to read mode.
    Committed,
    /// Edit cancelled and draft reverted to the last committed value; returned to read mode.
    Cancelled,
    /// Validation rejected the draft; remains in edit mode with [`InlineEditState::error`] populated.
    Rejected,
}

/// Pure, testable headless state machine for click-to-edit inline direct manipulation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineEditState {
    value: String,
    draft: String,
    editing: bool,
    composing: bool,
    blur_behavior: InlineEditBlurBehavior,
    error: Option<String>,
}

impl InlineEditState {
    /// Creates an [`InlineEditState`] in read mode initialized with `initial`.
    #[must_use]
    pub fn new(initial: impl Into<String>) -> Self {
        let val = initial.into();
        Self {
            draft: val.clone(),
            value: val,
            editing: false,
            composing: false,
            blur_behavior: InlineEditBlurBehavior::Commit,
            error: None,
        }
    }

    /// Configures how blur settles an active edit (`Commit` vs `Cancel`).
    #[must_use]
    pub const fn with_blur_behavior(mut self, behavior: InlineEditBlurBehavior) -> Self {
        self.blur_behavior = behavior;
        self
    }

    /// Last committed value.
    #[inline]
    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }

    /// Current live draft text (equals `value` while in read mode).
    #[inline]
    #[must_use]
    pub fn draft(&self) -> &str {
        &self.draft
    }

    /// Returns `true` when currently in inline edit mode.
    #[inline]
    #[must_use]
    pub const fn is_editing(&self) -> bool {
        self.editing
    }

    /// Returns `true` while an active IME composition preedit is in progress.
    #[inline]
    #[must_use]
    pub const fn is_composing(&self) -> bool {
        self.composing
    }

    /// Active blur settlement policy.
    #[inline]
    #[must_use]
    pub const fn blur_behavior(&self) -> InlineEditBlurBehavior {
        self.blur_behavior
    }

    /// Updates the blur settlement policy.
    #[inline]
    pub fn set_blur_behavior(&mut self, behavior: InlineEditBlurBehavior) {
        self.blur_behavior = behavior;
    }

    /// Validation error message from the latest rejected commit, if any.
    #[inline]
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Synchronizes an external controlled value into the state; updates `draft` only while not
    /// actively editing so user typing is never clobbered mid-edit.
    pub fn sync_value(&mut self, next: &str) {
        if self.value != next {
            self.value.clear();
            self.value.push_str(next);
            if !self.editing {
                self.draft.clear();
                self.draft.push_str(next);
            }
        }
    }

    /// Enters edit mode, seeding `draft` from `value` and clearing prior validation errors.
    pub fn begin_edit(&mut self) -> InlineEditAction {
        if self.editing {
            return InlineEditAction::None;
        }
        self.editing = true;
        self.composing = false;
        self.error = None;
        self.draft.clear();
        self.draft.push_str(&self.value);
        InlineEditAction::Started
    }

    /// Updates the live draft string while editing and clears stale error feedback once modified.
    pub fn set_draft(&mut self, next: impl Into<String>) {
        let s = next.into();
        if self.draft != s {
            self.draft = s;
            self.error = None;
        }
    }

    /// Updates active IME composition status.
    #[inline]
    pub fn set_composing(&mut self, composing: bool) {
        self.composing = composing;
    }

    /// Cancels the active edit, restoring `draft` from `value` and clearing errors.
    pub fn cancel(&mut self) -> InlineEditAction {
        if !self.editing {
            return InlineEditAction::None;
        }
        self.editing = false;
        self.composing = false;
        self.error = None;
        self.draft.clear();
        self.draft.push_str(&self.value);
        InlineEditAction::Cancelled
    }

    /// Validates and commits the current `draft` via `validate` (returning `Ok(())` to accept or
    /// `Err(message)` to stay in edit mode with error feedback). Ignored while IME composing.
    pub fn commit_with<F>(&mut self, validate: F) -> InlineEditAction
    where
        F: FnOnce(&str) -> Result<(), String>,
    {
        if !self.editing || self.composing {
            return InlineEditAction::None;
        }
        match validate(&self.draft) {
            Ok(()) => {
                self.value.clear();
                self.value.push_str(&self.draft);
                self.editing = false;
                self.composing = false;
                self.error = None;
                InlineEditAction::Committed
            }
            Err(msg) => {
                self.error = Some(msg);
                InlineEditAction::Rejected
            }
        }
    }

    /// Commits the current `draft` unconditionally.
    #[inline]
    pub fn commit(&mut self) -> InlineEditAction {
        self.commit_with(|_| Ok(()))
    }

    /// Handles keyboard input in either read mode (`Enter` / `Space` / `F2` starts editing) or
    /// edit mode (`Escape` cancels, `Enter` commits through `validate`), honoring IME composition.
    pub fn handle_key_with<F>(
        &mut self,
        key: &str,
        is_composing: bool,
        validate: F,
    ) -> InlineEditAction
    where
        F: FnOnce(&str) -> Result<(), String>,
    {
        if is_composing || self.composing {
            return InlineEditAction::None;
        }
        if self.editing {
            match key {
                "Escape" => self.cancel(),
                "Enter" => self.commit_with(validate),
                _ => InlineEditAction::None,
            }
        } else {
            match key {
                "Enter" | " " | "F2" => self.begin_edit(),
                _ => InlineEditAction::None,
            }
        }
    }

    /// Handles focus loss (`on_blur`) according to [`Self::blur_behavior`], clearing any stale
    /// IME composition state first so blur-interrupted compositions settle cleanly.
    pub fn handle_blur_with<F>(&mut self, validate: F) -> InlineEditAction
    where
        F: FnOnce(&str) -> Result<(), String>,
    {
        if !self.editing {
            return InlineEditAction::None;
        }
        self.composing = false;
        match self.blur_behavior {
            InlineEditBlurBehavior::Commit => self.commit_with(validate),
            InlineEditBlurBehavior::Cancel => self.cancel(),
        }
    }
}

/// Disposed-scope-safe reactive `Copy` handle wrapping [`InlineEditState`].
#[derive(Clone, Copy)]
pub struct InlineEditHandle {
    state: LocalSignal<InlineEditState>,
}

impl InlineEditHandle {
    /// Creates a reactive handle initialized from `state`.
    #[must_use]
    pub fn new(state: InlineEditState) -> Self {
        Self {
            state: LocalSignal::new(state),
        }
    }

    /// Returns `true` while the owning reactive scope is alive.
    #[inline]
    #[must_use]
    pub fn is_alive(&self) -> bool {
        self.state.try_with_untracked(|_| ()).is_ok()
    }

    /// Reads the underlying state reactively (`None` if disposed).
    #[inline]
    pub fn with<R>(&self, f: impl FnOnce(&InlineEditState) -> R) -> Option<R> {
        self.state.try_with(f).ok()
    }

    /// Mutates the underlying state safely (`None` if disposed).
    #[inline]
    pub fn write<R>(&self, f: impl FnOnce(&mut InlineEditState) -> R) -> Option<R> {
        self.state.try_write(f).ok()
    }

    /// Returns `true` when actively editing.
    #[inline]
    #[must_use]
    pub fn is_editing(&self) -> bool {
        self.with(InlineEditState::is_editing).unwrap_or(false)
    }

    /// Current committed value.
    #[must_use]
    pub fn value(&self) -> String {
        self.with(|s| s.value().to_owned()).unwrap_or_default()
    }

    /// Current draft value.
    #[must_use]
    pub fn draft(&self) -> String {
        self.with(|s| s.draft().to_owned()).unwrap_or_default()
    }

    /// Enters edit mode.
    #[inline]
    pub fn begin_edit(&self) -> InlineEditAction {
        self.write(InlineEditState::begin_edit)
            .unwrap_or(InlineEditAction::None)
    }

    /// Cancels editing and restores the committed value.
    #[inline]
    pub fn cancel(&self) -> InlineEditAction {
        self.write(InlineEditState::cancel)
            .unwrap_or(InlineEditAction::None)
    }

    /// Commits the draft through `validate`.
    pub fn commit_with<F>(&self, validate: F) -> InlineEditAction
    where
        F: FnOnce(&str) -> Result<(), String>,
    {
        self.write(|s| s.commit_with(validate))
            .unwrap_or(InlineEditAction::None)
    }
}

/// Creates a scoped [`InlineEditHandle`] initialized with `initial` and `blur_behavior`.
#[inline]
#[must_use]
pub fn use_inline_edit(
    initial: impl Into<String>,
    blur_behavior: InlineEditBlurBehavior,
) -> InlineEditHandle {
    InlineEditHandle::new(InlineEditState::new(initial).with_blur_behavior(blur_behavior))
}
