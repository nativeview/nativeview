//! Multi-column sorting state machine with primary/secondary/tertiary shift-click and keyboard
//! cycling, deterministic tie-breaking, zero-allocation warmed toggles, and WAI-ARIA `aria-sort` +
//! priority indicators.

use std::cmp::Ordering;

/// Sort direction for a single column in [`MultiSortState`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SortDirection {
    /// Ascending order (`aria-sort="ascending"`).
    #[default]
    Ascending = 0,
    /// Descending order (`aria-sort="descending"`).
    Descending = 1,
}

impl SortDirection {
    /// Flips [`Self::Ascending`] ↔ [`Self::Descending`].
    #[inline]
    pub const fn flip(self) -> Self {
        match self {
            Self::Ascending => Self::Descending,
            Self::Descending => Self::Ascending,
        }
    }

    /// Alias for [`Self::flip`].
    #[inline]
    #[must_use]
    pub const fn toggle(self) -> Self {
        self.flip()
    }

    /// Canonical WAI-ARIA `aria-sort` token (`"ascending"` or `"descending"`).
    #[inline]
    pub const fn as_aria_str(self) -> &'static str {
        match self {
            Self::Ascending => "ascending",
            Self::Descending => "descending",
        }
    }

    /// Compact directional glyph (`"▲"` or `"▼"`).
    #[inline]
    pub const fn glyph(self) -> &'static str {
        match self {
            Self::Ascending => "▲",
            Self::Descending => "▼",
        }
    }
}

/// Active sort criterion for one column.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SortKey {
    /// Stable column identifier.
    pub col_id: String,
    /// Sort direction for this column.
    pub direction: SortDirection,
}

impl SortKey {
    /// Creates a new [`SortKey`] for `col_id` and `direction`.
    pub fn new(col_id: impl Into<String>, direction: SortDirection) -> Self {
        Self {
            col_id: col_id.into(),
            direction,
        }
    }
}

/// Default maximum number of simultaneous multi-sort keys (primary, secondary, tertiary).
pub const DEFAULT_MAX_SORT_KEYS: usize = 3;

/// Multi-column sort controller supporting single-column and `Shift`-click / `Shift`+keyboard
/// multi-column sorting (`None -> Ascending -> Descending -> None`) with deterministic tie-breaking
/// and reusable key string storage for zero-allocation warmed toggles.
#[derive(Debug, Clone)]
pub struct MultiSortState {
    keys: Vec<SortKey>,
    active_len: usize,
    max_keys: usize,
}

impl PartialEq for MultiSortState {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.max_keys == other.max_keys && self.keys() == other.keys()
    }
}

impl Eq for MultiSortState {}

impl Default for MultiSortState {
    fn default() -> Self {
        Self::new()
    }
}

impl MultiSortState {
    /// Creates an empty [`MultiSortState`] with up to [`DEFAULT_MAX_SORT_KEYS`] (3) active keys.
    /// Zero heap allocations until the first sort key is inserted.
    pub fn new() -> Self {
        Self {
            keys: Vec::new(),
            active_len: 0,
            max_keys: DEFAULT_MAX_SORT_KEYS,
        }
    }

    /// Copies active sort keys from `other` into `self`, reusing warm `String` capacities for
    /// **zero heap allocations** once warmed.
    pub fn copy_from(&mut self, other: &Self) {
        self.max_keys = other.max_keys;
        self.active_len = 0;
        for (idx, key) in other.keys().iter().enumerate() {
            self.write_slot(idx, &key.col_id, key.direction);
            self.active_len = idx + 1;
        }
    }

    /// Configures the maximum number of simultaneous sort keys (clamped to `>= 1`).
    pub fn with_max_keys(mut self, max_keys: usize) -> Self {
        self.max_keys = max_keys.max(1);
        if self.active_len > self.max_keys {
            self.active_len = self.max_keys;
        }
        self
    }

    /// Seeds initial sort keys (deduplicated by `col_id`, truncated to `max_keys`).
    pub fn with_keys(mut self, keys: impl IntoIterator<Item = SortKey>) -> Self {
        self.active_len = 0;
        for key in keys {
            if self.active_len >= self.max_keys {
                break;
            }
            if !self.keys().iter().any(|k| k.col_id == key.col_id) {
                let idx = self.active_len;
                self.write_slot(idx, &key.col_id, key.direction);
                self.active_len += 1;
            }
        }
        self
    }

    #[inline]
    fn write_slot(&mut self, idx: usize, col_id: &str, direction: SortDirection) {
        if let Some(slot) = self.keys.get_mut(idx) {
            slot.col_id.clear();
            slot.col_id.push_str(col_id);
            slot.direction = direction;
        } else {
            self.keys.push(SortKey::new(col_id, direction));
        }
    }

    #[inline]
    fn remove_active_at(&mut self, pos: usize) {
        if pos < self.active_len {
            self.keys[pos..self.active_len].rotate_left(1);
            self.active_len -= 1;
        }
    }

    /// Ordered slice of active sort keys (index `0` = primary, `1` = secondary, `2` = tertiary).
    #[inline]
    pub fn keys(&self) -> &[SortKey] {
        &self.keys[..self.active_len]
    }

    /// Primary sort key, if any.
    #[inline]
    pub fn primary(&self) -> Option<&SortKey> {
        self.keys().first()
    }

    /// Returns `true` when no sort keys are active.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.active_len == 0
    }

    /// Retains the larger backing `Vec`, initialized slot count, and per-slot `col_id` string
    /// capacities between `self` and `other` for zero-allocation scratch reuse, resetting both
    /// `self.active_len` and `other.active_len` to `0` so both states stay invariant-valid.
    pub fn retain_larger_capacity_from(&mut self, other: &mut Self) {
        self.active_len = 0;
        other.active_len = 0;
        if other.keys.capacity() > self.keys.capacity() {
            std::mem::swap(&mut self.keys, &mut other.keys);
        }
        let shared = self.keys.len().min(other.keys.len());
        for (dst, src) in self.keys[..shared]
            .iter_mut()
            .zip(other.keys[..shared].iter_mut())
        {
            if src.col_id.capacity() > dst.col_id.capacity() {
                std::mem::swap(&mut dst.col_id, &mut src.col_id);
            }
        }
        if other.keys.len() > self.keys.len() {
            let room = self.keys.capacity().saturating_sub(self.keys.len());
            let take = (other.keys.len() - self.keys.len()).min(room);
            let start = self.keys.len();
            self.keys.extend(other.keys.drain(start..(start + take)));
        }
    }

    /// Maximum simultaneous sort keys allowed.
    #[inline]
    pub const fn max_keys(&self) -> usize {
        self.max_keys
    }

    /// Returns `true` when 2 or more sort keys are active so UI headers should display numeric
    /// priority badges (`1`, `2`, `3`).
    #[inline]
    pub fn show_priority_badges(&self) -> bool {
        self.active_len > 1
    }

    /// Active [`SortDirection`] for `col_id`, if sorted. Zero allocations.
    #[inline]
    pub fn direction_for(&self, col_id: &str) -> Option<SortDirection> {
        self.keys()
            .iter()
            .find(|k| k.col_id == col_id)
            .map(|k| k.direction)
    }

    /// 1-based sort priority (`Some(1)` = primary, `Some(2)` = secondary, `Some(3)` = tertiary)
    /// for `col_id`, or `None` when unsorted. Zero allocations.
    #[inline]
    pub fn priority_for(&self, col_id: &str) -> Option<usize> {
        self.keys()
            .iter()
            .position(|k| k.col_id == col_id)
            .map(|idx| idx + 1)
    }

    /// Canonical WAI-ARIA `aria-sort` value for `col_id` (`"ascending"`, `"descending"`, or
    /// `"none"`). Zero allocations.
    #[inline]
    pub fn aria_sort_for(&self, col_id: &str) -> &'static str {
        match self.direction_for(col_id) {
            Some(dir) => dir.as_aria_str(),
            None => "none",
        }
    }

    /// Cycles sorting on `col_id` (`None -> Ascending -> Descending -> None`), reusing warmed key
    /// string capacity for zero steady-state allocations.
    pub fn toggle(&mut self, col_id: &str, multi: bool) -> Option<SortDirection> {
        if !multi {
            if self.active_len == 1 && self.keys[0].col_id == col_id {
                match self.keys[0].direction {
                    SortDirection::Ascending => {
                        self.keys[0].direction = SortDirection::Descending;
                        Some(SortDirection::Descending)
                    }
                    SortDirection::Descending => {
                        self.active_len = 0;
                        None
                    }
                }
            } else {
                self.write_slot(0, col_id, SortDirection::Ascending);
                self.active_len = 1;
                Some(SortDirection::Ascending)
            }
        } else if let Some(pos) = self.keys().iter().position(|k| k.col_id == col_id) {
            match self.keys[pos].direction {
                SortDirection::Ascending => {
                    self.keys[pos].direction = SortDirection::Descending;
                    Some(SortDirection::Descending)
                }
                SortDirection::Descending => {
                    self.remove_active_at(pos);
                    None
                }
            }
        } else if self.active_len >= self.max_keys {
            let last = self.max_keys - 1;
            self.write_slot(last, col_id, SortDirection::Ascending);
            Some(SortDirection::Ascending)
        } else {
            let idx = self.active_len;
            self.write_slot(idx, col_id, SortDirection::Ascending);
            self.active_len += 1;
            Some(SortDirection::Ascending)
        }
    }

    /// Handles header keyboard sort activation (`Enter`, `" "`, `"Space"`, `"Spacebar"`), cycling
    /// `col_id` with `multi = shift`. Returns `Some(resulting_direction)` when the key activated a
    /// sort cycle, or `None` for non-activation keys.
    pub fn handle_header_key(
        &mut self,
        col_id: &str,
        key: &str,
        shift: bool,
    ) -> Option<Option<SortDirection>> {
        if matches!(key, "Enter" | " " | "Space" | "Spacebar") {
            Some(self.toggle(col_id, shift))
        } else {
            None
        }
    }

    /// Explicitly sets or clears `col_id`'s sort direction.
    pub fn set_direction(
        &mut self,
        col_id: &str,
        direction: Option<SortDirection>,
        multi: bool,
    ) -> bool {
        match direction {
            None => self.remove_column(col_id),
            Some(dir) => {
                if !multi {
                    if self.active_len == 1
                        && self.keys[0].col_id == col_id
                        && self.keys[0].direction == dir
                    {
                        return false;
                    }
                    self.write_slot(0, col_id, dir);
                    self.active_len = 1;
                    true
                } else if let Some(pos) = self.keys().iter().position(|k| k.col_id == col_id) {
                    if self.keys[pos].direction == dir {
                        false
                    } else {
                        self.keys[pos].direction = dir;
                        true
                    }
                } else if self.active_len >= self.max_keys {
                    let last = self.max_keys - 1;
                    self.write_slot(last, col_id, dir);
                    true
                } else {
                    let idx = self.active_len;
                    self.write_slot(idx, col_id, dir);
                    self.active_len += 1;
                    true
                }
            }
        }
    }

    /// Removes `col_id` from active sort keys (promoting lower-priority keys).
    pub fn remove_column(&mut self, col_id: &str) -> bool {
        if let Some(pos) = self.keys().iter().position(|k| k.col_id == col_id) {
            self.remove_active_at(pos);
            true
        } else {
            false
        }
    }

    /// Clears all active sort keys while keeping string capacities warm. Returns `true` if any
    /// sort key was active.
    pub fn clear(&mut self) -> bool {
        let had = self.active_len > 0;
        self.active_len = 0;
        had
    }

    /// Compares two row indices `(a, b)` according to active sort keys with deterministic
    /// ascending tie-breaking on row index (`a.cmp(&b)`). Zero allocations.
    #[inline]
    pub fn compare_rows<F>(&self, a: usize, b: usize, mut cmp_col: F) -> Ordering
    where
        F: FnMut(&str, usize, usize) -> Ordering,
    {
        for key in self.keys() {
            let ord = cmp_col(&key.col_id, a, b);
            let directed = match key.direction {
                SortDirection::Ascending => ord,
                SortDirection::Descending => ord.reverse(),
            };
            if directed != Ordering::Equal {
                return directed;
            }
        }
        a.cmp(&b)
    }

    /// Sorts `indices` in-place according to active multi-column sort keys with deterministic
    /// tie-breaking on row index (`a.cmp(&b)`). Strictly **zero heap allocations**.
    /// When `self.is_empty()`, restores ascending index order.
    pub fn sort_indices_by<F>(&self, indices: &mut [usize], mut cmp_col: F)
    where
        F: FnMut(&str, usize, usize) -> Ordering,
    {
        if indices.len() <= 1 {
            return;
        }
        if self.active_len == 0 {
            indices.sort_unstable();
            return;
        }
        indices.sort_unstable_by(|&a, &b| self.compare_rows(a, b, &mut cmp_col));
    }
}
