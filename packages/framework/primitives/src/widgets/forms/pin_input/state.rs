//! Pure state machine, slot hit-testing, and status enum for the headless [`super`] PinInput /
//! OTP primitive.

use nativeview_engine::LayoutRect;

/// Validation and submission status of a [`Root`](super::Root) PIN / OTP input.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum PinInputStatus {
    /// Default ready-for-input state.
    #[default]
    Idle,
    /// Code is currently being verified asynchronously (`aria-busy="true"`).
    Verifying,
    /// Code failed verification or validation (`aria-invalid="true"`).
    Error,
    /// Code passed verification.
    Success,
}

impl PinInputStatus {
    /// Returns the lowercase status token used in `data-status` attributes.
    #[inline]
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Verifying => "verifying",
            Self::Error => "error",
            Self::Success => "success",
        }
    }
}

/// Returns `true` when `ch` is a common visual OTP group separator (`-`, `–`, `—`, `·`)
/// that should be stripped during input or clipboard paste.
#[inline]
const fn is_otp_separator(ch: char) -> bool {
    matches!(ch, '-' | '\u{2013}' | '\u{2014}' | '\u{00B7}')
}

/// If `next` equals `prev` with exactly one Unicode scalar inserted anywhere, returns that `char`.
///
/// Strictly zero-allocation and O(n) in byte length.
pub(crate) fn single_inserted_char(prev: &str, next: &str) -> Option<char> {
    let mut p_bytes = 0usize;
    let mut p_iter = prev.chars();
    let mut n_iter = next.chars();
    let inserted = loop {
        match (p_iter.next(), n_iter.next()) {
            (Some(pc), Some(nc)) if pc == nc => {
                p_bytes += pc.len_utf8();
            }
            (Some(_), Some(nc)) => {
                let rem_prev = &prev[p_bytes..];
                let rem_next = n_iter.as_str();
                return (rem_prev == rem_next).then_some(nc);
            }
            (None, Some(nc)) => break nc,
            _ => return None,
        }
    };
    n_iter.next().is_none().then_some(inserted)
}

/// Pure state machine for a fixed-length OTP / PIN input.
///
/// All steady-state mutations (`insert_text`, `set_value`, `set_slot`, `clear`, `delete`,
/// `backspace`, `move_by`, `move_visual`, `apply_text_input`) perform zero heap allocations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinInputState {
    slots: Vec<Option<char>>,
    active_index: usize,
    numeric_only: bool,
}

impl PinInputState {
    /// Creates a new empty [`PinInputState`] with `length` slots (clamped to `>= 1`).
    #[must_use]
    pub fn new(length: usize, numeric_only: bool) -> Self {
        Self {
            slots: vec![None; length.max(1)],
            active_index: 0,
            numeric_only,
        }
    }

    /// Number of slots.
    #[inline]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Returns `true` when every slot is empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }

    /// Number of currently filled slots.
    #[inline]
    pub fn filled_count(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }

    /// Returns the currently active slot index.
    #[inline]
    pub fn active_index(&self) -> usize {
        self.active_index
    }

    /// Moves focus to `index` (clamped).
    #[inline]
    pub fn focus(&mut self, index: usize) {
        self.active_index = index.min(self.slots.len().saturating_sub(1));
    }

    /// Moves focus for a pointer tap on `index`: jumps directly to `index` if filled, otherwise
    /// clamps to the first empty slot so tapping past the entered prefix never traps digits in a
    /// sparse tail.
    pub fn focus_pointer(&mut self, index: usize) {
        let clamped = index.min(self.slots.len().saturating_sub(1));
        if self.slots.get(clamped).copied().flatten().is_some() {
            self.active_index = clamped;
        } else {
            let first_empty = self
                .slots
                .iter()
                .position(Option::is_none)
                .unwrap_or_else(|| self.slots.len().saturating_sub(1));
            self.active_index = clamped.min(first_empty);
        }
    }

    /// Returns the character at `index`, if filled.
    #[inline]
    pub fn slot(&self, index: usize) -> Option<char> {
        self.slots.get(index).copied().flatten()
    }

    /// Concatenated value of all filled slots.
    #[must_use]
    pub fn value(&self) -> String {
        self.slots.iter().flatten().collect()
    }

    /// Returns `true` when every slot is filled.
    #[inline]
    pub fn is_complete(&self) -> bool {
        self.slots.iter().all(Option::is_some)
    }

    /// Returns `true` when `ch` passes the filter for this state (`numeric_only` vs alphanumeric,
    /// stripping whitespace, control characters, and common OTP separators).
    #[inline]
    pub fn accepts_char(&self, ch: char) -> bool {
        if ch.is_control() || ch.is_whitespace() || is_otp_separator(ch) {
            return false;
        }
        if self.numeric_only {
            ch.is_ascii_digit()
        } else {
            true
        }
    }

    /// Returns `true` when the concatenated filled slots match the filtered characters of `text`
    /// (truncated to `self.len()`), without allocating.
    pub fn value_matches_filtered(&self, text: &str) -> bool {
        let mut current = self.slots.iter().flatten().copied();
        let mut incoming = text
            .chars()
            .filter(|&ch| self.accepts_char(ch))
            .take(self.slots.len());
        loop {
            match (current.next(), incoming.next()) {
                (Some(a), Some(b)) if a == b => {}
                (None, None) => return true,
                _ => return false,
            }
        }
    }

    /// Clears all slots and inserts filtered characters from slot `0`, placing `active_index` at
    /// the first empty slot (or `len - 1` when complete).
    ///
    /// Returns `true` if any slot changed.
    pub fn set_value(&mut self, text: &str) -> bool {
        let numeric_only = self.numeric_only;
        let mut iter = text.chars().filter(move |&ch| {
            !ch.is_control()
                && !ch.is_whitespace()
                && !is_otp_separator(ch)
                && (!numeric_only || ch.is_ascii_digit())
        });
        let mut changed = false;
        let mut first_empty = None;
        for (i, slot) in self.slots.iter_mut().enumerate() {
            let next = iter.next();
            if *slot != next {
                *slot = next;
                changed = true;
            }
            if next.is_none() && first_empty.is_none() {
                first_empty = Some(i);
            }
        }
        self.active_index = first_empty.unwrap_or_else(|| self.slots.len().saturating_sub(1));
        changed
    }

    /// Clears all slots and resets `active_index` to `0`.
    ///
    /// Returns `true` if any slot was previously `Some`.
    pub fn clear(&mut self) -> bool {
        let mut changed = false;
        for slot in &mut self.slots {
            if slot.take().is_some() {
                changed = true;
            }
        }
        self.active_index = 0;
        changed
    }

    /// Clears `slots[active_index]` without moving `active_index` backward.
    ///
    /// Returns `true` if `slots[active_index]` was `Some`.
    pub fn delete(&mut self) -> bool {
        if let Some(slot) = self.slots.get_mut(self.active_index)
            && slot.take().is_some()
        {
            return true;
        }
        false
    }

    /// Replaces a single slot at `index` (if `index < len` and `ch` passes the filter), advancing
    /// `active_index` to `(index + 1).min(len - 1)`.
    ///
    /// Returns `true` if the slot's stored value changed.
    pub fn set_slot(&mut self, index: usize, ch: char) -> bool {
        if index >= self.slots.len() || !self.accepts_char(ch) {
            return false;
        }
        let next = Some(ch);
        let changed = self.slots[index] != next;
        self.slots[index] = next;
        self.active_index = (index + 1).min(self.slots.len().saturating_sub(1));
        changed
    }

    /// Inserts a single character or pasted string starting at `active_index`, advancing focus.
    ///
    /// Returns `true` if any slot changed.
    pub fn insert_text(&mut self, text: &str) -> bool {
        let mut changed = false;
        for ch in text.chars() {
            if !self.accepts_char(ch) {
                continue;
            }
            if self.active_index < self.slots.len() {
                let next = Some(ch);
                if self.slots[self.active_index] != next {
                    self.slots[self.active_index] = next;
                    changed = true;
                }
                if self.active_index + 1 < self.slots.len() {
                    self.active_index += 1;
                }
            }
        }
        changed
    }

    /// Reconciles a `TextInputEvent::Change` string (`next_text`) against the prior synced
    /// `prev_value`, supporting single-char entry (including middle-slot replacement), mobile
    /// soft-keyboard backspace, `SelectAll + Backspace` clearing, and full-code clipboard paste /
    /// SMS OTP autofill splitting from any active slot.
    pub fn apply_text_input(&mut self, prev_value: &str, next_text: &str) -> bool {
        if next_text == prev_value {
            return false;
        }
        if next_text.is_empty() {
            return self.clear();
        }
        // Prefix shortening (e.g. mobile soft keyboard backspace).
        if next_text.len() < prev_value.len() && prev_value.starts_with(next_text) {
            let removed = prev_value
                .chars()
                .count()
                .saturating_sub(next_text.chars().count());
            let mut changed = false;
            for _ in 0..removed {
                changed |= self.backspace();
            }
            return changed;
        }
        // Single-character deletion from the middle of the native input.
        if next_text.len() < prev_value.len() && single_inserted_char(next_text, prev_value).is_some()
        {
            return self.backspace();
        }
        // Single-character insertion anywhere in `prev_value` (handles typing at a filled middle
        // slot cleanly without wiping subsequent slots).
        if let Some(ch) = single_inserted_char(prev_value, next_text) {
            return self.set_slot(self.active_index, ch);
        }
        // Appended multi-character text (e.g. paste into native input carrying `prev_value`).
        if let Some(added) = next_text.strip_prefix(prev_value) {
            let filtered_len = added.chars().filter(|&ch| self.accepts_char(ch)).count();
            if filtered_len >= self.slots.len() {
                return self.set_value(added);
            }
            return self.insert_text(added);
        }
        // Full replacement (e.g. SelectAll + paste or OS OTP autofill over existing digits).
        self.set_value(next_text)
    }

    /// Handles `Backspace`: clears current slot if filled, otherwise steps back and clears.
    ///
    /// Returns `true` if any slot value changed.
    pub fn backspace(&mut self) -> bool {
        if let Some(slot) = self.slots.get_mut(self.active_index)
            && slot.is_some()
        {
            *slot = None;
            return true;
        }
        if self.active_index > 0 {
            self.active_index -= 1;
            return self.slots[self.active_index].take().is_some();
        }
        false
    }

    /// Handles logical slot navigation (`delta` added to `active_index`, clamped).
    pub fn move_by(&mut self, delta: isize) {
        let next = (self.active_index as isize + delta)
            .clamp(0, self.slots.len().saturating_sub(1) as isize) as usize;
        self.active_index = next;
    }

    /// Handles visual `ArrowLeft` / `ArrowRight` navigation, negating `delta` when `rtl` is `true`.
    #[inline]
    pub fn move_visual(&mut self, delta: isize, rtl: bool) {
        let effective = if rtl { delta.saturating_neg() } else { delta };
        self.move_by(effective);
    }

    /// Returns `true` when the half-open slot range `start..end` is non-empty and every slot in
    /// that range is filled.
    #[inline]
    pub fn is_group_filled(&self, start: usize, end: usize) -> bool {
        let clamped_end = end.min(self.slots.len());
        start < clamped_end && self.slots[start..clamped_end].iter().all(Option::is_some)
    }

    /// Returns `true` when `active_index` falls within the half-open slot range `start..end`.
    #[inline]
    pub fn is_group_active(&self, start: usize, end: usize) -> bool {
        let clamped_end = end.min(self.slots.len());
        start < clamped_end && self.active_index >= start && self.active_index < clamped_end
    }

    /// Computes `(would_change, next_filled_count)` for [`Self::set_value`] without mutating or
    /// allocating.
    pub(super) fn preview_set_value(&self, text: &str) -> (bool, usize) {
        let mut iter = text.chars().filter(|&ch| self.accepts_char(ch));
        let mut changed = false;
        let mut next_len = 0usize;
        for &slot in &self.slots {
            let next = iter.next();
            if next.is_some() {
                next_len += 1;
            }
            if slot != next {
                changed = true;
            }
        }
        (changed, next_len)
    }

    /// Computes the roll direction (`+1` or `-1`) for [`Self::apply_text_input`] before mutating
    /// `self`, returning `None` when no slot value will change. Zero allocations.
    pub(super) fn preview_text_input_dir(&self, prev_value: &str, next_text: &str) -> Option<i8> {
        if next_text == prev_value {
            return None;
        }
        if next_text.is_empty() {
            return (!self.is_empty()).then_some(-1);
        }
        if next_text.len() < prev_value.len() && prev_value.starts_with(next_text) {
            let removed = prev_value
                .chars()
                .count()
                .saturating_sub(next_text.chars().count());
            let min_idx = self.active_index.saturating_sub(removed);
            return self
                .slots
                .get(min_idx..=self.active_index)
                .is_some_and(|slice| slice.iter().any(Option::is_some))
                .then_some(-1);
        }
        if next_text.len() < prev_value.len() && single_inserted_char(next_text, prev_value).is_some()
        {
            let min_idx = self.active_index.saturating_sub(1);
            return self
                .slots
                .get(min_idx..=self.active_index)
                .is_some_and(|slice| slice.iter().any(Option::is_some))
                .then_some(-1);
        }
        if let Some(ch) = single_inserted_char(prev_value, next_text) {
            return (self.active_index < self.slots.len()
                && self.accepts_char(ch)
                && self.slots[self.active_index] != Some(ch))
            .then_some(1);
        }
        if let Some(added) = next_text.strip_prefix(prev_value) {
            let filtered_len = added.chars().filter(|&ch| self.accepts_char(ch)).count();
            if filtered_len >= self.slots.len() {
                let (changed, next_len) = self.preview_set_value(added);
                let dir = if next_len < self.filled_count() || next_len == 0 {
                    -1
                } else {
                    1
                };
                return changed.then_some(dir);
            }
            let mut idx = self.active_index;
            for ch in added.chars().filter(|&c| self.accepts_char(c)) {
                if idx < self.slots.len() {
                    if self.slots[idx] != Some(ch) {
                        return Some(1);
                    }
                    if idx + 1 < self.slots.len() {
                        idx += 1;
                    }
                }
            }
            return None;
        }
        let (changed, next_len) = self.preview_set_value(next_text);
        let dir = if next_len < self.filled_count() || next_len == 0 {
            -1
        } else {
            1
        };
        changed.then_some(dir)
    }
}

/// Resolves a pointer point `(x, y)` in surface-relative logical coordinates against registered
/// slot [`LayoutRect`]s.
///
/// First checks whether `(x, y)` falls directly inside any valid slot rect; otherwise selects the
/// slot whose horizontal center is nearest to `x` (tie-breaking by vertical center distance),
/// handling clicks in gaps between pills/groups cleanly in both LTR and RTL layouts.
pub(super) fn hit_test_slot(rects: &[Option<LayoutRect>], x: f32, y: f32) -> Option<usize> {
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    for (i, rect) in rects.iter().enumerate() {
        if let Some(r) = *rect
            && r.is_finite_non_empty()
            && x >= r.x
            && x <= r.x + r.width
            && y >= r.y
            && y <= r.y + r.height
        {
            return Some(i);
        }
    }
    let mut best: Option<(usize, f32, f32)> = None;
    for (i, rect) in rects.iter().enumerate() {
        let Some(r) = *rect else {
            continue;
        };
        if !r.is_finite_non_empty() {
            continue;
        }
        let cx = r.x + r.width * 0.5;
        let cy = r.y + r.height * 0.5;
        let dx = (x - cx).abs();
        let dy = (y - cy).abs();
        let better = match best {
            None => true,
            Some((_, best_dx, best_dy)) => dx < best_dx || (dx == best_dx && dy < best_dy),
        };
        if better {
            best = Some((i, dx, dy));
        }
    }
    best.map(|(i, _, _)| i)
}
