//! Rich row selection state machine supporting non-contiguous toggles, `Shift`-range selection
//! over the active filtered/projected order, and indeterminate select-all state respecting the
//! active filter.

use std::borrow::Borrow;
use std::hash::Hash;

use nativeview_abi::hash::HashSet;

/// Tri-state value for the header "Select all" checkbox.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SelectAllState {
    /// Zero rows in the active visible/filtered set are selected (or visible set is empty).
    #[default]
    Unchecked = 0,
    /// Some, but not all, rows in the active visible/filtered set are selected (`aria-checked="mixed"`).
    Indeterminate = 1,
    /// Every row in the non-empty active visible/filtered set is selected (`aria-checked="true"`).
    Checked = 2,
}

impl SelectAllState {
    /// Canonical WAI-ARIA `aria-checked` attribute token (`"false"`, `"mixed"`, `"true"`).
    #[inline]
    pub const fn as_aria_str(self) -> &'static str {
        match self {
            Self::Unchecked => "false",
            Self::Indeterminate => "mixed",
            Self::Checked => "true",
        }
    }
}

/// Multi-row selection controller supporting non-contiguous toggles, `Shift`-range selection, and
/// filter-aware select-all header state.
#[derive(Debug, Clone)]
pub struct RowSelectionState<K> {
    selected: HashSet<K>,
    anchor: Option<K>,
    focus: Option<K>,
}

impl<K: Clone + Eq + Hash> Default for RowSelectionState<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Clone + Eq + Hash> RowSelectionState<K> {
    /// Creates an empty [`RowSelectionState`].
    pub fn new() -> Self {
        Self {
            selected: HashSet::default(),
            anchor: None,
            focus: None,
        }
    }

    /// Preallocates capacity for `capacity` selected row keys.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            selected: HashSet::with_capacity_and_hasher(capacity, Default::default()),
            anchor: None,
            focus: None,
        }
    }

    /// Total number of selected row keys (across all rows, including any currently filtered out).
    #[inline]
    pub fn selected_count(&self) -> usize {
        self.selected.len()
    }

    /// Returns `true` when zero rows are selected.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }

    /// Returns `true` when `key` is selected. Zero allocations.
    #[inline]
    pub fn is_selected(&self, key: &K) -> bool {
        self.selected.contains(key)
    }

    /// Returns `true` when borrowed key `key` is selected (e.g. `&str` against
    /// `RowSelectionState<String>`). Strictly **zero allocations**.
    #[inline]
    pub fn is_selected_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.selected.contains(key)
    }

    /// Reference to the set of selected keys.
    #[inline]
    pub fn selected_keys(&self) -> &HashSet<K> {
        &self.selected
    }

    /// Current `Shift`-range anchor key, if any.
    #[inline]
    pub fn anchor(&self) -> Option<&K> {
        self.anchor.as_ref()
    }

    /// Currently focused row key, if any.
    #[inline]
    pub fn focus(&self) -> Option<&K> {
        self.focus.as_ref()
    }

    /// Non-contiguous single-row toggle; updates `anchor` and `focus` to `key`.
    /// Returns the new selected state (`true` = now selected).
    pub fn toggle_row(&mut self, key: K) -> bool {
        let now_selected = if self.selected.contains(&key) {
            self.selected.remove(&key);
            false
        } else {
            self.selected.insert(key.clone());
            true
        };
        self.anchor = Some(key.clone());
        self.focus = Some(key);
        now_selected
    }

    /// Explicitly sets `key`'s selection state without disturbing other selected rows.
    pub fn set_row_selected(&mut self, key: K, selected: bool) -> bool {
        let changed = if selected {
            self.selected.insert(key.clone())
        } else {
            self.selected.remove(&key)
        };
        self.anchor = Some(key.clone());
        self.focus = Some(key);
        changed
    }

    /// Handles a row checkbox / row selection interaction:
    /// - When `shift == false`: performs a non-contiguous toggle on `target_key`.
    /// - When `shift == true`: selects every row between `anchor` and `target_key` (inclusive) in
    ///   `visible_order` (falling back to toggling `target_key` if no anchor is present in
    ///   `visible_order`).
    pub fn select_row_interaction(
        &mut self,
        target_key: K,
        shift: bool,
        visible_order: &[K],
    ) -> usize {
        if shift {
            self.select_range_to(target_key, visible_order)
        } else {
            self.toggle_row(target_key);
            self.selected.len()
        }
    }

    /// `Shift`-range selection: selects every key between the current `anchor` and `target_key`
    /// (inclusive) in `visible_order`, preserving any earlier non-contiguous selections outside
    /// the range. Returns total selected count.
    pub fn select_range_to(&mut self, target_key: K, visible_order: &[K]) -> usize {
        let Some(target_idx) = visible_order.iter().position(|k| k == &target_key) else {
            self.toggle_row(target_key);
            return self.selected.len();
        };
        let anchor_idx = self
            .anchor
            .as_ref()
            .and_then(|a| visible_order.iter().position(|k| k == a));

        match anchor_idx {
            Some(a_idx) => {
                let (lo, hi) = if a_idx <= target_idx {
                    (a_idx, target_idx)
                } else {
                    (target_idx, a_idx)
                };
                for k in &visible_order[lo..=hi] {
                    self.selected.insert(k.clone());
                }
                self.focus = Some(target_key);
            }
            None => {
                self.selected.insert(target_key.clone());
                self.anchor = Some(target_key.clone());
                self.focus = Some(target_key);
            }
        }
        self.selected.len()
    }

    /// Counts how many rows in `visible_order` are currently selected. Zero allocations.
    #[inline]
    pub fn selected_in_visible_count(&self, visible_order: &[K]) -> usize {
        if self.selected.is_empty() {
            return 0;
        }
        visible_order
            .iter()
            .filter(|k| self.selected.contains(*k))
            .count()
    }

    /// Computes [`SelectAllState`] strictly against `visible_order` (respecting active filters!).
    /// Short-circuits as soon as both a selected and unselected visible row are observed.
    /// Strictly **zero allocations**.
    #[inline]
    pub fn select_all_state(&self, visible_order: &[K]) -> SelectAllState {
        if visible_order.is_empty() || self.selected.is_empty() {
            return SelectAllState::Unchecked;
        }
        let mut saw_selected = false;
        let mut saw_unselected = false;
        for key in visible_order {
            if self.selected.contains(key) {
                saw_selected = true;
            } else {
                saw_unselected = true;
            }
            if saw_selected && saw_unselected {
                return SelectAllState::Indeterminate;
            }
        }
        if saw_selected {
            SelectAllState::Checked
        } else {
            SelectAllState::Unchecked
        }
    }

    /// Computes filter-aware [`SelectAllState`] from an iterator of borrowed keys. Strictly **zero
    /// allocations**.
    pub fn select_all_state_iter<'a, Q: ?Sized + Hash + Eq + 'a>(
        &self,
        visible_keys: impl IntoIterator<Item = &'a Q>,
    ) -> SelectAllState
    where
        K: Borrow<Q>,
    {
        let mut total = 0usize;
        let mut matched = 0usize;
        for key in visible_keys {
            total += 1;
            if self.selected.contains(key) {
                matched += 1;
            }
        }
        if total == 0 || matched == 0 {
            SelectAllState::Unchecked
        } else if matched == total {
            SelectAllState::Checked
        } else {
            SelectAllState::Indeterminate
        }
    }

    /// `Shift`-range selection over borrowed keys by index (`0..count`) without cloning the full
    /// visible key list. Only keys inside the selected range are cloned into `self.selected`.
    pub fn select_range_to_by<'a, F>(&mut self, target_key: K, count: usize, key_at: F) -> usize
    where
        F: Fn(usize) -> &'a K,
        K: 'a,
    {
        let target_idx = (0..count).find(|&idx| key_at(idx) == &target_key);
        let Some(target_idx) = target_idx else {
            self.toggle_row(target_key);
            return self.selected.len();
        };
        let anchor_idx = self
            .anchor
            .as_ref()
            .and_then(|a| (0..count).find(|&idx| key_at(idx) == a));
        match anchor_idx {
            Some(a_idx) => {
                let (lo, hi) = if a_idx <= target_idx {
                    (a_idx, target_idx)
                } else {
                    (target_idx, a_idx)
                };
                for idx in lo..=hi {
                    self.selected.insert(key_at(idx).clone());
                }
                self.focus = Some(target_key);
            }
            None => {
                self.selected.insert(target_key.clone());
                self.anchor = Some(target_key.clone());
                self.focus = Some(target_key);
            }
        }
        self.selected.len()
    }

    /// Toggles the header Select-All checkbox over borrowed keys (`0..count`) without allocating
    /// an intermediate `Vec<K>` copy of all visible rows.
    pub fn toggle_select_all_by<'a, F>(&mut self, count: usize, key_at: F) -> SelectAllState
    where
        F: Fn(usize) -> &'a K,
        K: 'a,
    {
        if count == 0 {
            return SelectAllState::Unchecked;
        }
        match self.select_all_state_iter((0..count).map(&key_at)) {
            SelectAllState::Checked => {
                for idx in 0..count {
                    self.selected.remove(key_at(idx));
                }
                SelectAllState::Unchecked
            }
            SelectAllState::Unchecked | SelectAllState::Indeterminate => {
                for idx in 0..count {
                    let k = key_at(idx);
                    if !self.selected.contains(k) {
                        self.selected.insert(k.clone());
                    }
                }
                SelectAllState::Checked
            }
        }
    }

    /// Toggles the header Select-All checkbox respecting `visible_order`:
    /// - If all visible rows are selected (`Checked`): deselects every row in `visible_order`
    ///   (leaving off-filter selections untouched).
    /// - Otherwise (`Unchecked` or `Indeterminate`): selects every row in `visible_order`.
    pub fn toggle_select_all(&mut self, visible_order: &[K]) -> SelectAllState {
        if visible_order.is_empty() {
            return SelectAllState::Unchecked;
        }
        match self.select_all_state(visible_order) {
            SelectAllState::Checked => {
                for key in visible_order {
                    self.selected.remove(key);
                }
                SelectAllState::Unchecked
            }
            SelectAllState::Unchecked | SelectAllState::Indeterminate => {
                for key in visible_order {
                    self.selected.insert(key.clone());
                }
                SelectAllState::Checked
            }
        }
    }

    /// Clears all selected rows and resets anchor/focus. Returns `true` if any row was selected.
    pub fn clear(&mut self) -> bool {
        let had = !self.selected.is_empty();
        self.selected.clear();
        self.anchor = None;
        self.focus = None;
        had
    }

    /// Retains only selected keys that satisfy `predicate` (useful when rows are deleted from the
    /// underlying dataset).
    pub fn retain(&mut self, mut predicate: impl FnMut(&K) -> bool) {
        self.selected.retain(|k| predicate(k));
        if let Some(ref a) = self.anchor
            && !predicate(a)
        {
            self.anchor = None;
        }
        if let Some(ref f) = self.focus
            && !predicate(f)
        {
            self.focus = None;
        }
    }
}
