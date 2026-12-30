//! Headless state machine ([`EmojiPickerState`]) and reactive handle ([`EmojiPickerHandle`])
//! for an accessible 2D grid emoji picker with category tabs, fuzzy shortcode/keyword search,
//! Fitzpatrick skin-tone synthesis, bounded MRU recents, RTL 2D keyboard navigation, and IME guard.

use std::borrow::Cow;

use nativeview_reactive::{LocalSignal, untrack};

use super::catalog::{
    EMOJI_CATALOG, EmojiCategory, EmojiEntry, SkinTone, apply_skin_tone,
    find_emoji_index_by_shortcode,
};
use crate::widgets::command_palette::fuzzy::fuzzy_score;

/// Default number of columns in the 2D emoji grid.
pub const DEFAULT_EMOJI_COLUMNS: usize = 8;

/// Default maximum number of MRU recent emojis remembered by [`EmojiPickerState`].
pub const DEFAULT_MAX_RECENT_EMOJIS: usize = 16;

/// Outcome returned by [`EmojiPickerState::handle_grid_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmojiPickerAction {
    /// Key was ignored (e.g. IME composition active or unbound key).
    None,
    /// Roving grid focus moved to `visible_index`.
    FocusChanged(usize),
    /// User activated the emoji at `catalog_index`.
    Select(usize),
    /// Pressing `Escape` cleared the active search query.
    QueryCleared,
    /// Pressing `Escape` while not searching requested dismissal.
    Dismiss,
}

/// Pure, testable state machine backing `EmojiPicker` (zero allocations on idle render; reuses
/// internal index/score scratch buffers across queries).
#[derive(Debug, Clone)]
pub struct EmojiPickerState {
    category: EmojiCategory,
    skin_tone: SkinTone,
    query: String,
    composing: bool,
    columns: usize,
    max_recents: usize,
    recents: Vec<usize>,
    visible: Vec<usize>,
    scored_scratch: Vec<(u32, usize)>,
    focused: usize,
}

impl Default for EmojiPickerState {
    fn default() -> Self {
        Self::new()
    }
}

impl EmojiPickerState {
    /// Creates a new [`EmojiPickerState`] initialized on [`EmojiCategory::Smileys`] with
    /// [`DEFAULT_EMOJI_COLUMNS`] columns and [`DEFAULT_MAX_RECENT_EMOJIS`] MRU capacity.
    #[must_use]
    pub fn new() -> Self {
        let mut s = Self {
            category: EmojiCategory::Smileys,
            skin_tone: SkinTone::Default,
            query: String::new(),
            composing: false,
            columns: DEFAULT_EMOJI_COLUMNS,
            max_recents: DEFAULT_MAX_RECENT_EMOJIS,
            recents: Vec::new(),
            visible: Vec::with_capacity(32),
            scored_scratch: Vec::with_capacity(32),
            focused: 0,
        };
        s.rebuild_visible();
        s
    }

    /// Configures the grid column count (clamped to `>= 1`).
    #[must_use]
    pub fn with_columns(mut self, columns: usize) -> Self {
        self.columns = columns.max(1);
        self
    }

    /// Configures the maximum MRU recent capacity (clamped to `>= 1`).
    #[must_use]
    pub fn with_max_recents(mut self, max_recents: usize) -> Self {
        self.max_recents = max_recents.max(1);
        self.recents.truncate(self.max_recents);
        self
    }

    /// Configures the initial Fitzpatrick [`SkinTone`].
    #[must_use]
    pub fn with_skin_tone(mut self, tone: SkinTone) -> Self {
        self.skin_tone = tone;
        self
    }

    /// Seeds initial MRU recents from shortcodes (ignoring unknown shortcodes and deduplicating).
    #[must_use]
    pub fn with_initial_recents(mut self, shortcodes: &[&str]) -> Self {
        self.recents.clear();
        for sc in shortcodes {
            if let Some(idx) = find_emoji_index_by_shortcode(sc)
                && !self.recents.contains(&idx)
            {
                self.recents.push(idx);
                if self.recents.len() >= self.max_recents {
                    break;
                }
            }
        }
        if self.category == EmojiCategory::Recent && self.query.trim_ascii().is_empty() {
            self.rebuild_visible();
        }
        self
    }

    /// Active category tab.
    #[inline]
    #[must_use]
    pub const fn category(&self) -> EmojiCategory {
        self.category
    }

    /// Active Fitzpatrick skin-tone preference.
    #[inline]
    #[must_use]
    pub const fn skin_tone(&self) -> SkinTone {
        self.skin_tone
    }

    /// Current search query string.
    #[inline]
    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Returns `true` when an active search query is filtering across all categories.
    #[inline]
    #[must_use]
    pub fn is_searching(&self) -> bool {
        !self.query.trim_ascii().is_empty()
    }

    /// Returns `true` while IME preedit composition is active in the search field.
    #[inline]
    #[must_use]
    pub const fn is_composing(&self) -> bool {
        self.composing
    }

    /// Grid column count (`>= 1`).
    #[inline]
    #[must_use]
    pub const fn columns(&self) -> usize {
        self.columns
    }

    /// Indices into [`EMOJI_CATALOG`] currently visible in the 2D grid (zero allocation).
    #[inline]
    #[must_use]
    pub fn visible_indices(&self) -> &[usize] {
        &self.visible
    }

    /// Number of emojis currently visible in the grid.
    #[inline]
    #[must_use]
    pub fn visible_len(&self) -> usize {
        self.visible.len()
    }

    /// Number of rows currently in the 2D grid.
    #[inline]
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.visible.len().div_ceil(self.columns)
    }

    /// Bounded MRU recent catalog indices (most recent first).
    #[inline]
    #[must_use]
    pub fn recents(&self) -> &[usize] {
        &self.recents
    }

    /// Active roving focus index within [`Self::visible_indices`], if non-empty.
    #[inline]
    #[must_use]
    pub fn focused_index(&self) -> Option<usize> {
        self.visible
            .len()
            .checked_sub(1)
            .map(|last| self.focused.min(last))
    }

    /// Returns the currently focused [`EmojiEntry`], if any.
    #[inline]
    #[must_use]
    pub fn focused_entry(&self) -> Option<&'static EmojiEntry> {
        let vis = self.focused_index()?;
        let &cat_idx = self.visible.get(vis)?;
        EMOJI_CATALOG.get(cat_idx)
    }

    /// Returns the rendered glyph for `entry` with the current [`SkinTone`] applied.
    #[inline]
    #[must_use]
    pub fn render_glyph(&self, entry: &EmojiEntry) -> Cow<'static, str> {
        apply_skin_tone(entry, self.skin_tone)
    }

    /// Switches the active category, clears any active search query, and resets roving focus to `0`.
    pub fn set_category(&mut self, category: EmojiCategory) {
        self.category = category;
        self.query.clear();
        self.focused = 0;
        self.rebuild_visible();
    }

    /// Moves category selection by `delta` (`+1` next, `-1` previous; flipped in RTL).
    pub fn step_category(&mut self, delta: isize, is_rtl: bool) {
        let effective = if is_rtl { -delta } else { delta };
        let tabs = EmojiCategory::ALL;
        let cur = tabs.iter().position(|&c| c == self.category).unwrap_or(0) as isize;
        let len = tabs.len() as isize;
        let next = (cur + effective).rem_euclid(len) as usize;
        if let Some(&cat) = tabs.get(next) {
            self.set_category(cat);
        }
    }

    /// Updates the active Fitzpatrick [`SkinTone`].
    #[inline]
    pub fn set_skin_tone(&mut self, tone: SkinTone) {
        self.skin_tone = tone;
    }

    /// Updates the active IME composition state.
    #[inline]
    pub fn set_composing(&mut self, composing: bool) {
        self.composing = composing;
    }

    /// Updates the search query and recomputes visible emojis (reusing internal scratch buffers).
    ///
    /// While [`Self::is_composing`] is `true`, updates the stored query string without disturbing
    /// grid focus or firing premature filtering until composition commits.
    pub fn set_query(&mut self, query: &str) {
        self.query.clear();
        self.query.push_str(query);
        if !self.composing {
            self.focused = 0;
            self.rebuild_visible();
        }
    }

    /// Ends IME composition while preserving the existing full query buffer and refreshing search
    /// results (never clobbering existing query text with an empty cancel slice or preedit slice).
    pub fn finish_composition(&mut self) {
        self.composing = false;
        self.focused = 0;
        self.rebuild_visible();
    }

    /// Clears the active search query and restores the current category's emojis.
    pub fn clear_query(&mut self) {
        self.composing = false;
        if !self.query.is_empty() {
            self.query.clear();
            self.focused = 0;
            self.rebuild_visible();
        }
    }

    /// Moves roving focus directly to `visible_idx` (clamped into bounds).
    pub fn set_focused(&mut self, visible_idx: usize) {
        if !self.visible.is_empty() {
            self.focused = visible_idx.min(self.visible.len() - 1);
        }
    }

    /// Records `catalog_idx` at the front of the bounded MRU recents list.
    pub fn record_recent(&mut self, catalog_idx: usize) {
        if catalog_idx >= EMOJI_CATALOG.len() {
            return;
        }
        if let Some(pos) = self.recents.iter().position(|&i| i == catalog_idx) {
            self.recents.remove(pos);
        }
        self.recents.insert(0, catalog_idx);
        self.recents.truncate(self.max_recents);
        if self.category == EmojiCategory::Recent && !self.is_searching() {
            self.focused = 0;
            self.rebuild_visible();
        }
    }

    /// Selects a catalog entry directly, recording it in MRU recents and returning
    /// `(entry, tone_applied_glyph)`.
    pub fn select_catalog(
        &mut self,
        catalog_idx: usize,
    ) -> Option<(&'static EmojiEntry, Cow<'static, str>)> {
        let entry = EMOJI_CATALOG.get(catalog_idx)?;
        self.record_recent(catalog_idx);
        Some((entry, apply_skin_tone(entry, self.skin_tone)))
    }

    /// Selects `visible_idx` from the current grid, recording it in MRU recents.
    pub fn select_visible(
        &mut self,
        visible_idx: usize,
    ) -> Option<(&'static EmojiEntry, Cow<'static, str>)> {
        let &cat_idx = self.visible.get(visible_idx)?;
        self.focused = visible_idx;
        self.select_catalog(cat_idx)
    }

    /// Selects the currently focused emoji, recording it in MRU recents.
    pub fn select_focused(&mut self) -> Option<(&'static EmojiEntry, Cow<'static, str>)> {
        let vis = self.focused_index()?;
        self.select_visible(vis)
    }

    /// Handles 2D roving keyboard navigation across the emoji grid with RTL horizontal flipping
    /// and IME composition protection.
    pub fn handle_grid_key(
        &mut self,
        key: &str,
        is_rtl: bool,
        is_composing: bool,
    ) -> EmojiPickerAction {
        if is_composing || self.composing {
            return EmojiPickerAction::None;
        }
        if key == "Escape" {
            if self.is_searching() {
                self.clear_query();
                return EmojiPickerAction::QueryCleared;
            }
            return EmojiPickerAction::Dismiss;
        }
        if self.visible.is_empty() {
            return EmojiPickerAction::None;
        }
        let len = self.visible.len();
        let cur = self.focused.min(len - 1);
        let cols = self.columns.max(1);
        let next = match key {
            "ArrowRight" => {
                if is_rtl {
                    cur.saturating_sub(1)
                } else {
                    (cur + 1).min(len - 1)
                }
            }
            "ArrowLeft" => {
                if is_rtl {
                    (cur + 1).min(len - 1)
                } else {
                    cur.saturating_sub(1)
                }
            }
            "ArrowDown" => {
                let target = cur + cols;
                if target < len {
                    target
                } else {
                    // Jump to the last available item if on the penultimate row above a ragged last row.
                    let cur_row = cur / cols;
                    let last_row = (len - 1) / cols;
                    if cur_row < last_row { len - 1 } else { cur }
                }
            }
            "ArrowUp" => cur.saturating_sub(cols),
            "Home" => (cur / cols) * cols,
            "End" => (((cur / cols) + 1) * cols - 1).min(len - 1),
            "PageDown" => (cur + cols * 3).min(len - 1),
            "PageUp" => cur.saturating_sub(cols * 3),
            "Enter" | " " => {
                if let Some(&cat_idx) = self.visible.get(cur) {
                    return EmojiPickerAction::Select(cat_idx);
                }
                return EmojiPickerAction::None;
            }
            _ => return EmojiPickerAction::None,
        };
        if next != cur {
            self.focused = next;
            EmojiPickerAction::FocusChanged(next)
        } else {
            EmojiPickerAction::None
        }
    }

    fn rebuild_visible(&mut self) {
        self.visible.clear();
        let q = self.query.trim_ascii();
        if q.is_empty() {
            if self.category == EmojiCategory::Recent {
                self.visible.extend_from_slice(&self.recents);
            } else {
                for (idx, entry) in EMOJI_CATALOG.iter().enumerate() {
                    if entry.category == self.category {
                        self.visible.push(idx);
                    }
                }
            }
        } else {
            self.scored_scratch.clear();
            for (idx, entry) in EMOJI_CATALOG.iter().enumerate() {
                if let Some(score) = match_emoji_entry(entry, q) {
                    self.scored_scratch.push((score, idx));
                }
            }
            self.scored_scratch
                .sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            self.visible
                .extend(self.scored_scratch.iter().map(|&(_, idx)| idx));
        }
        if self.visible.is_empty() {
            self.focused = 0;
        } else if self.focused >= self.visible.len() {
            self.focused = self.visible.len() - 1;
        }
    }
}

fn match_emoji_entry(entry: &EmojiEntry, query: &str) -> Option<u32> {
    let clean = query.trim_matches(':');
    if clean.is_empty() {
        return None;
    }
    let mut best = fuzzy_score(clean, entry.shortcode).map(|s| s.saturating_add(50));
    if let Some(s) = fuzzy_score(clean, entry.name).map(|s| s.saturating_add(25)) {
        best = Some(best.map_or(s, |b| b.max(s)));
    }
    for kw in entry.keywords {
        if let Some(s) = fuzzy_score(clean, kw) {
            best = Some(best.map_or(s, |b| b.max(s)));
        }
    }
    best
}

/// Disposed-scope-safe reactive `Copy` handle wrapping [`EmojiPickerState`].
#[derive(Clone, Copy)]
pub struct EmojiPickerHandle {
    state: LocalSignal<EmojiPickerState>,
}

impl EmojiPickerHandle {
    /// Creates a reactive handle initialized from `state`.
    #[must_use]
    pub fn new(state: EmojiPickerState) -> Self {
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

    /// Reads the underlying state reactively (returning `default()` if disposed).
    #[inline]
    pub fn with<R>(&self, f: impl FnOnce(&EmojiPickerState) -> R) -> Option<R> {
        self.state.try_with(f).ok()
    }

    /// Reads the underlying state without subscribing (returning `None` if disposed).
    #[inline]
    pub fn with_untracked<R>(&self, f: impl FnOnce(&EmojiPickerState) -> R) -> Option<R> {
        self.state.try_with_untracked(f).ok()
    }

    /// Mutates the underlying state safely (no-op returning `None` if disposed).
    #[inline]
    pub fn write<R>(&self, f: impl FnOnce(&mut EmojiPickerState) -> R) -> Option<R> {
        self.state.try_write(f).ok()
    }

    /// Active category tab.
    #[inline]
    #[must_use]
    pub fn category(&self) -> EmojiCategory {
        self.with(EmojiPickerState::category).unwrap_or_default()
    }

    /// Switches the active category tab.
    #[inline]
    pub fn set_category(&self, category: EmojiCategory) {
        let _ = self.write(|s| s.set_category(category));
    }

    /// Active Fitzpatrick skin tone.
    #[inline]
    #[must_use]
    pub fn skin_tone(&self) -> SkinTone {
        self.with(EmojiPickerState::skin_tone).unwrap_or_default()
    }

    /// Updates the active Fitzpatrick skin tone.
    #[inline]
    pub fn set_skin_tone(&self, tone: SkinTone) {
        let _ = self.write(|s| s.set_skin_tone(tone));
    }

    /// Current search query string.
    #[must_use]
    pub fn query(&self) -> String {
        self.with(|s| s.query().to_owned()).unwrap_or_default()
    }

    /// Updates the search query.
    #[inline]
    pub fn set_query(&self, query: &str) {
        let _ = self.write(|s| s.set_query(query));
    }

    /// Ends IME composition while re-filtering the existing full query buffer.
    #[inline]
    pub fn finish_composition(&self) {
        let _ = self.write(EmojiPickerState::finish_composition);
    }

    /// Clears the search query.
    #[inline]
    pub fn clear_query(&self) {
        let _ = self.write(EmojiPickerState::clear_query);
    }

    /// Selects a catalog entry, recording MRU recents and returning `(entry, rendered_glyph)`.
    #[inline]
    pub fn select_catalog(
        &self,
        catalog_idx: usize,
    ) -> Option<(&'static EmojiEntry, Cow<'static, str>)> {
        untrack(|| self.write(|s| s.select_catalog(catalog_idx))).flatten()
    }
}

/// Creates a scoped [`EmojiPickerHandle`] with default columns and MRU recents.
#[inline]
#[must_use]
pub fn use_emoji_picker() -> EmojiPickerHandle {
    EmojiPickerHandle::new(EmojiPickerState::new())
}
