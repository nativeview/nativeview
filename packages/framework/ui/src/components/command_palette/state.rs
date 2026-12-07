//! Pure headless state machine and command model ([`CommandItem`], [`CommandPaletteAction`],
//! [`CommandPaletteState`]) for [`super::CommandPalette`].

use super::fuzzy::{fuzzy_score, fuzzy_score_pair};

/// Default page-jump step used for `PageUp` / `PageDown` inside [`CommandPaletteState`].
pub const COMMAND_PALETTE_PAGE_STEP: usize = 6;

/// One searchable command entry displayed inside [`super::CommandPalette`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandItem {
    /// Stable application identifier passed back to `on_select`.
    pub id: String,
    /// Primary human-readable label displayed in the palette row.
    pub label: String,
    /// Optional grouping/category badge (e.g. `"File"`, `"View"`, `"Theme"`).
    pub category: Option<String>,
    /// Optional keyboard shortcut hint displayed on the trailing edge (e.g. `"⌘K"`).
    pub shortcut: Option<String>,
    /// Optional additional search keywords matched during fuzzy filtering.
    pub keywords: Vec<String>,
    /// When `true`, the item stays visible in results but cannot be selected or executed.
    pub disabled: bool,
}

impl CommandItem {
    /// Creates a new enabled command with `id` and `label`.
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            category: None,
            shortcut: None,
            keywords: Vec::new(),
            disabled: false,
        }
    }

    /// Sets the optional category badge label.
    pub fn with_category(mut self, category: impl Into<String>) -> Self {
        self.category = Some(category.into());
        self
    }

    /// Sets the optional shortcut hint string.
    pub fn with_shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// Attaches extra searchable keywords matched during fuzzy filtering.
    pub fn with_keywords<I, S>(mut self, keywords: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.keywords = keywords.into_iter().map(Into::into).collect();
        self
    }

    /// Marks the command disabled (skipped by keyboard navigation and non-executable).
    #[inline]
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Computes this command's best zero-allocation fuzzy relevance score against `query`,
    /// prioritizing direct `label` hits (+25 bonus), then `category` + `label`, `category`,
    /// and `keywords`.
    pub fn match_score(&self, query: &str) -> Option<u32> {
        if query.trim_ascii().is_empty() {
            return Some(0);
        }
        let mut best = fuzzy_score(query, &self.label).map(|s| s.saturating_add(25));
        if let Some(ref cat) = self.category {
            if let Some(s) = fuzzy_score(query, cat) {
                best = Some(best.map_or(s, |b| b.max(s)));
            }
            if let Some(s) = fuzzy_score_pair(query, cat, &self.label) {
                best = Some(best.map_or(s, |b| b.max(s)));
            }
        }
        for kw in &self.keywords {
            if let Some(s) = fuzzy_score(query, kw) {
                best = Some(best.map_or(s, |b| b.max(s)));
            }
        }
        best
    }
}

/// Outcome returned by [`CommandPaletteState::handle_key`] and
/// [`CommandPaletteState::activate_filtered`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandPaletteAction {
    /// Key was ignored or produced no state change.
    None,
    /// Active highlighted row changed to the given index within [`CommandPaletteState::filtered_indices`].
    SelectionChanged(usize),
    /// User executed the command at the given original index within the `items` slice.
    Execute(usize),
    /// User requested closing the palette (`Escape`).
    Close,
}

/// Pure, testable state machine driving [`super::CommandPalette`] filtering and keyboard
/// navigation over an external `items: &[CommandItem]` slice without cloning items.
#[derive(Debug, Clone, Default)]
pub struct CommandPaletteState {
    query: String,
    filtered: Vec<usize>,
    scored_scratch: Vec<(u32, usize)>,
    selected: Option<usize>,
}

impl CommandPaletteState {
    /// Creates an empty palette state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Current filter query string.
    #[inline]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Filtered indices into the caller's `items` slice, sorted by descending fuzzy score and
    /// original order on ties.
    #[inline]
    pub fn filtered_indices(&self) -> &[usize] {
        &self.filtered
    }

    /// Number of matching commands currently visible.
    #[inline]
    pub fn filtered_len(&self) -> usize {
        self.filtered.len()
    }

    /// Active highlighted index within [`Self::filtered_indices`], if any enabled item matches.
    #[inline]
    pub fn selected_filtered(&self) -> Option<usize> {
        self.selected
    }

    /// Original index into `items` for the currently highlighted row, if any.
    #[inline]
    pub fn selected_item_index(&self) -> Option<usize> {
        self.selected.and_then(|idx| self.filtered.get(idx).copied())
    }

    /// Re-filters and ranks `items` against `query`, reusing internal scratch buffers and selecting
    /// the first enabled matching command.
    pub fn filter_items(&mut self, items: &[CommandItem], query: &str) {
        self.query.clear();
        self.query.push_str(query);
        self.recompute_filtered(items);
    }

    /// Recomputes filtered indices for the current query after `items` changed.
    pub fn sync_items(&mut self, items: &[CommandItem]) {
        self.recompute_filtered(items);
    }

    /// Resets the query to empty and rebuilds unfiltered results against `items`.
    pub fn reset(&mut self, items: &[CommandItem]) {
        self.query.clear();
        self.recompute_filtered(items);
    }

    /// Handles keyboard navigation (`ArrowDown`, `ArrowUp`, `Home`, `End`, `PageDown`, `PageUp`,
    /// `Enter`, `Escape`) while respecting IME composition (`is_composing`).
    pub fn handle_key(
        &mut self,
        items: &[CommandItem],
        key: &str,
        is_composing: bool,
    ) -> CommandPaletteAction {
        if is_composing {
            return CommandPaletteAction::None;
        }
        match key {
            "Escape" => CommandPaletteAction::Close,
            "ArrowDown" => self.step_enabled(items, 1),
            "ArrowUp" => self.step_enabled(items, -1),
            "PageDown" => self.step_enabled(items, COMMAND_PALETTE_PAGE_STEP as isize),
            "PageUp" => self.step_enabled(items, -(COMMAND_PALETTE_PAGE_STEP as isize)),
            "Home" => self.select_first_enabled(items),
            "End" => self.select_last_enabled(items),
            "Enter" => self.execute_selected(items),
            _ => CommandPaletteAction::None,
        }
    }

    /// Executes the currently highlighted enabled command, or returns [`CommandPaletteAction::None`].
    pub fn execute_selected(&self, items: &[CommandItem]) -> CommandPaletteAction {
        let Some(orig_idx) = self.selected_item_index() else {
            return CommandPaletteAction::None;
        };
        if items.get(orig_idx).is_some_and(|item| !item.disabled) {
            CommandPaletteAction::Execute(orig_idx)
        } else {
            CommandPaletteAction::None
        }
    }

    /// Selects and activates a specific row index within [`Self::filtered_indices`] (e.g. pointer
    /// click), ignoring disabled rows.
    pub fn activate_filtered(
        &mut self,
        items: &[CommandItem],
        filtered_idx: usize,
    ) -> CommandPaletteAction {
        let Some(&orig_idx) = self.filtered.get(filtered_idx) else {
            return CommandPaletteAction::None;
        };
        if items.get(orig_idx).is_none_or(|item| item.disabled) {
            return CommandPaletteAction::None;
        }
        self.selected = Some(filtered_idx);
        CommandPaletteAction::Execute(orig_idx)
    }

    fn recompute_filtered(&mut self, items: &[CommandItem]) {
        self.filtered.clear();
        let trimmed = self.query.trim_ascii();
        if trimmed.is_empty() {
            self.filtered.extend(0..items.len());
        } else {
            self.scored_scratch.clear();
            for (idx, item) in items.iter().enumerate() {
                if let Some(score) = item.match_score(trimmed) {
                    self.scored_scratch.push((score, idx));
                }
            }
            self.scored_scratch
                .sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            self.filtered
                .extend(self.scored_scratch.iter().map(|&(_, idx)| idx));
        }
        self.selected = self.first_enabled_filtered(items);
    }

    fn is_filtered_enabled(&self, items: &[CommandItem], filtered_idx: usize) -> bool {
        self.filtered
            .get(filtered_idx)
            .and_then(|&orig| items.get(orig))
            .is_some_and(|item| !item.disabled)
    }

    fn first_enabled_filtered(&self, items: &[CommandItem]) -> Option<usize> {
        (0..self.filtered.len()).find(|&i| self.is_filtered_enabled(items, i))
    }

    fn last_enabled_filtered(&self, items: &[CommandItem]) -> Option<usize> {
        (0..self.filtered.len())
            .rev()
            .find(|&i| self.is_filtered_enabled(items, i))
    }

    fn select_first_enabled(&mut self, items: &[CommandItem]) -> CommandPaletteAction {
        let Some(first) = self.first_enabled_filtered(items) else {
            return CommandPaletteAction::None;
        };
        if self.selected == Some(first) {
            CommandPaletteAction::None
        } else {
            self.selected = Some(first);
            CommandPaletteAction::SelectionChanged(first)
        }
    }

    fn select_last_enabled(&mut self, items: &[CommandItem]) -> CommandPaletteAction {
        let Some(last) = self.last_enabled_filtered(items) else {
            return CommandPaletteAction::None;
        };
        if self.selected == Some(last) {
            CommandPaletteAction::None
        } else {
            self.selected = Some(last);
            CommandPaletteAction::SelectionChanged(last)
        }
    }

    fn step_enabled(&mut self, items: &[CommandItem], delta: isize) -> CommandPaletteAction {
        if self.filtered.is_empty() || delta == 0 {
            return CommandPaletteAction::None;
        }
        let Some(cur) = self.selected else {
            return if delta > 0 {
                self.select_first_enabled(items)
            } else {
                self.select_last_enabled(items)
            };
        };

        let target = if delta > 0 {
            let steps = delta as usize;
            let mut pos = cur;
            let mut moved = 0usize;
            for cand in (cur + 1)..self.filtered.len() {
                if self.is_filtered_enabled(items, cand) {
                    pos = cand;
                    moved += 1;
                    if moved == steps {
                        break;
                    }
                }
            }
            pos
        } else {
            let steps = delta.unsigned_abs();
            let mut pos = cur;
            let mut moved = 0usize;
            for cand in (0..cur).rev() {
                if self.is_filtered_enabled(items, cand) {
                    pos = cand;
                    moved += 1;
                    if moved == steps {
                        break;
                    }
                }
            }
            pos
        };

        if Some(target) == self.selected {
            CommandPaletteAction::None
        } else {
            self.selected = Some(target);
            CommandPaletteAction::SelectionChanged(target)
        }
    }
}
