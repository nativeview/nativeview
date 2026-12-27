//! Headless [`DiffViewState`] and copyable reactive [`DiffViewHandle`] / [`use_diff_view`].

use std::borrow::Cow;
use std::collections::BTreeSet;

use nativeview_reactive::{Signal, StoredValue};

use crate::components::diff_view::engine::{
    compute_line_diff, DiffBlock, DiffDocument, DiffStats,
};

/// Localizable UI and accessibility labels for [`super::DiffView`].
///
/// Defaults match the standard English copy byte-for-byte. Override individual fields with
/// `DiffViewLabels { prev: Cow::Borrowed("Back"), ..Default::default() }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffViewLabels {
    /// Label for the previous-hunk navigation button (default `"Prev"`).
    pub prev: Cow<'static, str>,
    /// Accessible label for the previous-hunk navigation button (default `"Previous change hunk"`).
    pub prev_aria: Cow<'static, str>,
    /// Label for the next-hunk navigation button (default `"Next"`).
    pub next: Cow<'static, str>,
    /// Accessible label for the next-hunk navigation button (default `"Next change hunk"`).
    pub next_aria: Cow<'static, str>,
    /// Label for the unified-mode toggle button (default `"Unified"`).
    pub unified: Cow<'static, str>,
    /// Accessible label for the unified-mode toggle button (default `"Unified diff view"`).
    pub unified_aria: Cow<'static, str>,
    /// Label for the split-mode toggle button (default `"Split"`).
    pub split: Cow<'static, str>,
    /// Accessible label for the split-mode toggle button (default `"Split diff view"`).
    pub split_aria: Cow<'static, str>,
    /// Accessible label for the toolbar controls group (default `"Diff controls"`).
    pub controls_aria: Cow<'static, str>,
    /// Prefix for the hunk counter, formatted as `"{hunk} {current} / {total}"` (default `"Hunk"`).
    pub hunk: Cow<'static, str>,
    /// Counter text shown in the toolbar when there are zero change hunks (default `"No changes"`).
    pub no_changes: Cow<'static, str>,
    /// Empty-state message shown when both inputs are empty (default `"No differences"`).
    pub empty: Cow<'static, str>,
    /// Fallback left-column header label in split view when `old_label` is omitted (default `"Original"`).
    pub default_old_label: Cow<'static, str>,
    /// Fallback right-column header label in split view when `new_label` is omitted (default `"Modified"`).
    pub default_new_label: Cow<'static, str>,
    /// Fallback accessible label for the diff region when `aria_label` is omitted (default `"Diff view"`).
    pub default_aria_label: Cow<'static, str>,
    /// Expand button copy for a single collapsed unchanged line (default `"Expand 1 unchanged line"`).
    pub expand_one: Cow<'static, str>,
    /// Expand button template for multiple collapsed unchanged lines; `{count}` is replaced with
    /// the line count (default `"Expand {count} unchanged lines"`).
    pub expand_many: Cow<'static, str>,
    /// Collapse button copy for a single expanded unchanged line (default `"Collapse 1 unchanged line"`).
    pub collapse_one: Cow<'static, str>,
    /// Collapse button template for multiple expanded unchanged lines; `{count}` is replaced with
    /// the line count (default `"Collapse {count} unchanged lines"`).
    pub collapse_many: Cow<'static, str>,
}

impl Default for DiffViewLabels {
    fn default() -> Self {
        Self {
            prev: Cow::Borrowed("Prev"),
            prev_aria: Cow::Borrowed("Previous change hunk"),
            next: Cow::Borrowed("Next"),
            next_aria: Cow::Borrowed("Next change hunk"),
            unified: Cow::Borrowed("Unified"),
            unified_aria: Cow::Borrowed("Unified diff view"),
            split: Cow::Borrowed("Split"),
            split_aria: Cow::Borrowed("Split diff view"),
            controls_aria: Cow::Borrowed("Diff controls"),
            hunk: Cow::Borrowed("Hunk"),
            no_changes: Cow::Borrowed("No changes"),
            empty: Cow::Borrowed("No differences"),
            default_old_label: Cow::Borrowed("Original"),
            default_new_label: Cow::Borrowed("Modified"),
            default_aria_label: Cow::Borrowed("Diff view"),
            expand_one: Cow::Borrowed("Expand 1 unchanged line"),
            expand_many: Cow::Borrowed("Expand {count} unchanged lines"),
            collapse_one: Cow::Borrowed("Collapse 1 unchanged line"),
            collapse_many: Cow::Borrowed("Collapse {count} unchanged lines"),
        }
    }
}

impl DiffViewLabels {
    /// Formats the toolbar hunk counter for `active_hunk` (0-based) and `total` hunks.
    pub fn format_hunk_counter(&self, active_hunk: Option<usize>, total: usize) -> String {
        if total == 0 {
            self.no_changes.as_ref().to_owned()
        } else {
            let cur = active_hunk.map_or(1, |i| i + 1);
            format!("{} {cur} / {total}", self.hunk)
        }
    }

    /// Formats the toggle copy for expanding `count` collapsed unchanged lines.
    pub fn format_expand(&self, count: usize) -> String {
        let template = if count == 1 {
            self.expand_one.as_ref()
        } else {
            self.expand_many.as_ref()
        };
        template.replace("{count}", &count.to_string())
    }

    /// Formats the toggle copy for collapsing `count` expanded unchanged lines.
    pub fn format_collapse(&self, count: usize) -> String {
        let template = if count == 1 {
            self.collapse_one.as_ref()
        } else {
            self.collapse_many.as_ref()
        };
        template.replace("{count}", &count.to_string())
    }
}

/// Layout presentation mode for [`super::DiffView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiffViewMode {
    /// Single-column unified diff stacking deletions above insertions.
    #[default]
    Unified,
    /// Two-column side-by-side diff comparing old (left) against new (right).
    Split,
}

/// Headless state machine managing a [`DiffDocument`], active [`DiffViewMode`], hunk-to-hunk
/// navigation cursor, and expanded unchanged context ranges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffViewState {
    document: DiffDocument,
    doc_rev: u64,
    mode: DiffViewMode,
    active_hunk: Option<usize>,
    expanded_ranges: BTreeSet<usize>,
}

impl DiffViewState {
    /// Computes a diff document for `old` vs `new` with `context_lines` surrounding each hunk.
    pub fn new(old: &str, new: &str, context_lines: usize) -> Self {
        Self::from_document(compute_line_diff(old, new, context_lines))
    }

    /// Wraps an already-computed [`DiffDocument`].
    pub fn from_document(document: DiffDocument) -> Self {
        let active_hunk = (document.hunk_count() > 0).then_some(0);
        Self {
            document,
            doc_rev: 0,
            mode: DiffViewMode::Unified,
            active_hunk,
            expanded_ranges: BTreeSet::new(),
        }
    }

    /// Monotonic revision incremented whenever the underlying diff document is replaced.
    #[inline]
    pub const fn doc_rev(&self) -> u64 {
        self.doc_rev
    }

    /// Returns the active [`DiffDocument`].
    #[inline]
    pub fn document(&self) -> &DiffDocument {
        &self.document
    }

    /// Returns summary diff statistics (`added_lines`, `removed_lines`, `hunk_count`).
    #[inline]
    pub const fn stats(&self) -> DiffStats {
        self.document.stats
    }

    /// Returns the total added line count.
    #[inline]
    pub const fn added_lines(&self) -> usize {
        self.document.added_lines()
    }

    /// Returns the total removed line count.
    #[inline]
    pub const fn removed_lines(&self) -> usize {
        self.document.removed_lines()
    }

    /// Returns the total number of change hunks.
    #[inline]
    pub const fn hunk_count(&self) -> usize {
        self.document.hunk_count()
    }

    /// Returns the current [`DiffViewMode`].
    #[inline]
    pub const fn mode(&self) -> DiffViewMode {
        self.mode
    }

    /// Sets the presentation mode (`Unified` or `Split`).
    #[inline]
    pub fn set_mode(&mut self, mode: DiffViewMode) {
        self.mode = mode;
    }

    /// Toggles between [`DiffViewMode::Unified`] and [`DiffViewMode::Split`], returning the new mode.
    #[inline]
    pub fn toggle_mode(&mut self) -> DiffViewMode {
        self.mode = match self.mode {
            DiffViewMode::Unified => DiffViewMode::Split,
            DiffViewMode::Split => DiffViewMode::Unified,
        };
        self.mode
    }

    /// Returns the active zero-based hunk index, or `None` when there are no hunks.
    #[inline]
    pub const fn active_hunk(&self) -> Option<usize> {
        self.active_hunk
    }

    /// Selects a specific hunk index if in range.
    pub fn set_active_hunk(&mut self, index: Option<usize>) {
        self.active_hunk = index.filter(|&i| i < self.document.hunk_count());
    }

    /// Advances to the next hunk (wrapping from last to first), returning the newly active index.
    pub fn next_hunk(&mut self) -> Option<usize> {
        let count = self.document.hunk_count();
        if count == 0 {
            self.active_hunk = None;
            return None;
        }
        let next = match self.active_hunk {
            Some(i) => (i + 1) % count,
            None => 0,
        };
        self.active_hunk = Some(next);
        Some(next)
    }

    /// Steps backward to the previous hunk (wrapping from first to last), returning the newly active index.
    pub fn prev_hunk(&mut self) -> Option<usize> {
        let count = self.document.hunk_count();
        if count == 0 {
            self.active_hunk = None;
            return None;
        }
        let prev = match self.active_hunk {
            Some(0) | None => count - 1,
            Some(i) => i - 1,
        };
        self.active_hunk = Some(prev);
        Some(prev)
    }

    /// Returns `true` if the collapsed context range with `range_id` is currently expanded.
    #[inline]
    pub fn is_range_expanded(&self, range_id: usize) -> bool {
        self.expanded_ranges.contains(&range_id)
    }

    /// Expands the collapsed context range with `range_id`. Returns `true` if state changed.
    pub fn expand_range(&mut self, range_id: usize) -> bool {
        self.expanded_ranges.insert(range_id)
    }

    /// Collapses the previously expanded range with `range_id`. Returns `true` if state changed.
    pub fn collapse_range(&mut self, range_id: usize) -> bool {
        self.expanded_ranges.remove(&range_id)
    }

    /// Toggles expansion for `range_id`, returning `true` if it is now expanded.
    pub fn toggle_range(&mut self, range_id: usize) -> bool {
        if self.expanded_ranges.contains(&range_id) {
            self.expanded_ranges.remove(&range_id);
            false
        } else {
            self.expanded_ranges.insert(range_id);
            true
        }
    }

    /// Expands all collapsed context ranges in the current document.
    pub fn expand_all(&mut self) {
        for block in &self.document.blocks {
            if let DiffBlock::Collapsed(range) = block {
                self.expanded_ranges.insert(range.id);
            }
        }
    }

    /// Collapses all expanded context ranges.
    pub fn collapse_all(&mut self) {
        self.expanded_ranges.clear();
    }

    /// Recomputes the underlying document from new texts using the current `context_lines`.
    pub fn update_texts(&mut self, old: &str, new: &str) {
        let ctx = self.document.context_lines;
        self.document = compute_line_diff(old, new, ctx);
        self.doc_rev = self.doc_rev.wrapping_add(1);
        self.expanded_ranges.clear();
        let count = self.document.hunk_count();
        self.active_hunk = if count == 0 {
            None
        } else {
            Some(self.active_hunk.unwrap_or(0).min(count - 1))
        };
    }
}

/// Copyable reactive handle owning a [`DiffViewState`].
#[derive(Clone, Copy)]
pub struct DiffViewHandle {
    state: StoredValue<DiffViewState>,
    rev: Signal<u64>,
}

/// Allocates a scope-owned [`DiffViewHandle`] initialized from `old`, `new`, and `context_lines`.
pub fn use_diff_view(old: &str, new: &str, context_lines: usize) -> DiffViewHandle {
    DiffViewHandle {
        state: StoredValue::new(DiffViewState::new(old, new, context_lines)),
        rev: Signal::new(0),
    }
}

impl DiffViewHandle {
    /// Wraps a pre-constructed [`DiffViewState`] in a reactive handle.
    pub fn from_state(state: DiffViewState) -> Self {
        Self {
            state: StoredValue::new(state),
            rev: Signal::new(0),
        }
    }

    fn bump(&self) {
        self.rev.set(self.rev.peek().wrapping_add(1));
    }

    /// Subscribes to revisions and borrows the underlying [`DiffViewState`].
    pub fn with_state<R>(&self, f: impl FnOnce(&DiffViewState) -> R) -> R {
        let _ = self.rev.get();
        self.state.with(f)
    }

    /// Mutates the underlying [`DiffViewState`] and notifies subscribers.
    pub fn with_state_mut<R>(&self, f: impl FnOnce(&mut DiffViewState) -> R) -> R {
        let out = self.state.with_mut(f);
        self.bump();
        out
    }

    /// Returns the reactive revision signal.
    #[inline]
    pub fn rev_signal(&self) -> Signal<u64> {
        self.rev
    }

    /// Returns the active [`DiffViewMode`].
    pub fn mode(&self) -> DiffViewMode {
        self.with_state(DiffViewState::mode)
    }

    /// Sets the active [`DiffViewMode`].
    pub fn set_mode(&self, mode: DiffViewMode) {
        self.with_state_mut(|s| s.set_mode(mode));
    }

    /// Toggles between `Unified` and `Split` modes.
    pub fn toggle_mode(&self) -> DiffViewMode {
        self.with_state_mut(DiffViewState::toggle_mode)
    }

    /// Returns the active hunk index.
    pub fn active_hunk(&self) -> Option<usize> {
        self.with_state(DiffViewState::active_hunk)
    }

    /// Advances to the next hunk.
    pub fn next_hunk(&self) -> Option<usize> {
        self.with_state_mut(DiffViewState::next_hunk)
    }

    /// Steps to the previous hunk.
    pub fn prev_hunk(&self) -> Option<usize> {
        self.with_state_mut(DiffViewState::prev_hunk)
    }

    /// Toggles expansion for a collapsed context range.
    pub fn toggle_range(&self, range_id: usize) -> bool {
        self.with_state_mut(|s| s.toggle_range(range_id))
    }

    /// Returns whether `range_id` is expanded.
    pub fn is_range_expanded(&self, range_id: usize) -> bool {
        self.with_state(|s| s.is_range_expanded(range_id))
    }

    /// Returns summary stats (`added_lines`, `removed_lines`, `hunk_count`).
    pub fn stats(&self) -> DiffStats {
        self.with_state(DiffViewState::stats)
    }

    /// Recomputes the diff from updated texts.
    pub fn update_texts(&self, old: &str, new: &str) {
        self.with_state_mut(|s| s.update_texts(old, new));
    }
}
