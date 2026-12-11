//! Per-history-entry scroll memory: Back / Forward restores where the reader left each entry, while
//! a new entry (link click) starts at the top.
//!
//! Entries are identified by opaque `u64` keys a host stores with its own history entries (on Web:
//! `history.state`), so revisiting the same URL at different points in history restores each visit's
//! own offset.

use std::collections::BTreeMap;

/// Most remembered entries; the oldest keys are forgotten first.
pub const SCROLL_HISTORY_CAPACITY: usize = 256;

/// Where a history entry was left: its scroll offset and the page's scrollable content height
/// then (`0` = unknown), so a restore can tell the reader was at the bottom before any scroll
/// event reports the height again.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ScrollMark {
    /// Vertical scroll offset in logical points.
    pub scroll_y: f32,
    /// Scrollable content height in logical points (`0` = unknown).
    pub content_height: f32,
}

impl ScrollMark {
    /// Finite and non-negative fields (anything else becomes `0`).
    fn sanitized(self) -> Self {
        let clean = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        Self { scroll_y: clean(self.scroll_y), content_height: clean(self.content_height) }
    }
}

/// [`ScrollMark`] remembered per history entry key.
#[derive(Debug, Clone, PartialEq)]
pub struct ScrollHistory {
    current: u64,
    next: u64,
    saved: BTreeMap<u64, ScrollMark>,
}

impl Default for ScrollHistory {
    fn default() -> Self {
        Self { current: 0, next: 1, saved: BTreeMap::new() }
    }
}

impl ScrollHistory {
    /// Largest key: keys stay exact as JS numbers (`Number.MAX_SAFE_INTEGER`, 2^53 - 1), since
    /// Web hosts store them in `history.state`. Key arithmetic saturates here.
    pub const MAX_KEY: u64 = (1 << 53) - 1;

    /// A key read back from a JS number: finite, integral and within `0..=MAX_KEY`, else `None`
    /// (state another script wrote, or a corrupted entry).
    pub fn key_from_js_number(n: f64) -> Option<u64> {
        #[allow(clippy::cast_precision_loss)]
        let max = Self::MAX_KEY as f64;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        (n.is_finite() && (0.0..=max).contains(&n) && n.fract() == 0.0).then_some(n as u64)
    }

    #[inline]
    fn after(key: u64) -> u64 {
        key.saturating_add(1).min(Self::MAX_KEY)
    }

    /// Key of the active entry.
    #[inline]
    pub const fn current(&self) -> u64 {
        self.current
    }

    /// Adopts the active entry from a host: `existing` is the key the host already stored with it
    /// (e.g. after a reload); otherwise the entry gets key `seed`. New keys continue above `seed`,
    /// which a host makes unique per session (e.g. a timestamp) so keys left in old entries never
    /// collide with new ones. Returns the active key.
    pub fn adopt(&mut self, existing: Option<u64>, seed: u64) -> u64 {
        self.current = existing.unwrap_or(seed).min(Self::MAX_KEY);
        self.next = self.next.max(Self::after(seed.max(self.current)));
        self.current
    }

    /// Leaves the active entry at `mark` for a new entry; returns the new entry's key.
    pub fn push(&mut self, mark: ScrollMark) -> u64 {
        self.remember(mark);
        self.current = self.next;
        self.next = Self::after(self.next);
        self.saved.remove(&self.current);
        self.current
    }

    /// Leaves the active entry at `mark` and returns to the existing entry `key`; returns where
    /// it was left, or `None` when it was never left (unknown or forgotten).
    pub fn restore(&mut self, mark: ScrollMark, key: u64) -> Option<ScrollMark> {
        self.remember(mark);
        self.current = key.min(Self::MAX_KEY);
        self.next = self.next.max(Self::after(self.current));
        self.saved.get(&self.current).copied()
    }

    fn remember(&mut self, mark: ScrollMark) {
        self.saved.insert(self.current, mark.sanitized());
        while self.saved.len() > SCROLL_HISTORY_CAPACITY {
            self.saved.pop_first();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mark at `scroll_y` with an unknown content height.
    fn at(scroll_y: f32) -> ScrollMark {
        ScrollMark { scroll_y, content_height: 0.0 }
    }

    #[test]
    fn marks_keep_the_content_height_and_sanitize_both_fields() {
        let mut h = ScrollHistory::default();
        let a = h.current();
        let left = ScrollMark { scroll_y: 1320.0, content_height: 1700.0 };
        let b = h.push(left);
        assert_eq!(h.restore(ScrollMark { scroll_y: -1.0, content_height: f32::NAN }, a), Some(left));
        assert_eq!(h.restore(at(0.0), b), Some(ScrollMark::default()));
    }

    #[test]
    fn back_and_forward_restore_each_entry_and_new_entries_start_at_top() {
        let mut h = ScrollHistory::default();
        let a = h.current();
        let b = h.push(at(420.0));
        let c = h.push(at(900.0));
        assert!(a < b && b < c);
        // Back to b, then back to a.
        assert_eq!(h.restore(at(150.0), b), Some(at(900.0)));
        assert_eq!(h.restore(at(910.0), a), Some(at(420.0)));
        // Forward to b keeps the offset it was left at on the way back.
        assert_eq!(h.restore(at(400.0), b), Some(at(910.0)));
        assert_eq!(h.restore(at(905.0), c), Some(at(150.0)));
    }

    #[test]
    fn same_url_visited_twice_restores_each_visit_separately() {
        let mut h = ScrollHistory::default();
        let first_visit = h.current();
        let _other = h.push(at(100.0));
        let second_visit = h.push(at(2000.0));
        assert_eq!(h.restore(at(700.0), first_visit), Some(at(100.0)));
        assert_eq!(h.restore(at(50.0), second_visit), Some(at(700.0)));
    }

    #[test]
    fn push_after_back_forgets_nothing_but_new_key_starts_fresh() {
        let mut h = ScrollHistory::default();
        let a = h.current();
        let b = h.push(at(300.0));
        assert_eq!(h.restore(at(800.0), a), Some(at(300.0)));
        let d = h.push(at(250.0));
        assert!(d > b, "keys are never reused");
        assert_eq!(h.restore(at(0.0), a), Some(at(250.0)));
        assert_eq!(h.restore(at(0.0), d), Some(at(0.0)));
    }

    #[test]
    fn unknown_keys_and_bad_offsets() {
        let mut h = ScrollHistory::default();
        assert_eq!(h.restore(at(f32::NAN), 77), None);
        assert_eq!(h.current(), 77);
        let k = h.push(at(-40.0));
        assert!(k > 77, "keys continue above adopted ones");
        assert_eq!(h.restore(at(f32::INFINITY), 77), Some(at(0.0)));
        assert_eq!(h.restore(at(0.0), k), Some(at(0.0)));
    }

    #[test]
    fn adopt_reuses_host_key_and_seeds_new_keys_above_it() {
        let mut h = ScrollHistory::default();
        assert_eq!(h.adopt(None, 5_000), 5_000);
        assert_eq!(h.push(at(10.0)), 5_001);
        let mut reloaded = ScrollHistory::default();
        assert_eq!(reloaded.adopt(Some(5_001), 9_000), 5_001);
        assert_eq!(reloaded.push(at(10.0)), 9_001);
        assert_eq!(reloaded.restore(at(0.0), 5_001), Some(at(10.0)));
    }

    #[test]
    fn keys_stay_exact_js_numbers() {
        assert_eq!(ScrollHistory::key_from_js_number(0.0), Some(0));
        assert_eq!(ScrollHistory::key_from_js_number(9_007_199_254_740_991.0), Some(ScrollHistory::MAX_KEY));
        for bad in [-1.0, 0.5, 9_007_199_254_740_992.0, 1e300, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(ScrollHistory::key_from_js_number(bad), None, "{bad}");
        }
        // Adopted / restored keys near the bound saturate there instead of at `u64::MAX`.
        let mut h = ScrollHistory::default();
        assert_eq!(h.adopt(None, ScrollHistory::MAX_KEY - 1), ScrollHistory::MAX_KEY - 1);
        assert_eq!(h.push(at(0.0)), ScrollHistory::MAX_KEY);
        assert_eq!(h.push(at(0.0)), ScrollHistory::MAX_KEY);
        let mut h = ScrollHistory::default();
        assert_eq!(h.adopt(Some(u64::MAX), 1), ScrollHistory::MAX_KEY);
        assert_eq!(h.restore(at(0.0), u64::MAX), Some(at(0.0)));
        assert_eq!(h.current(), ScrollHistory::MAX_KEY);
    }

    #[test]
    fn capacity_forgets_oldest_entries_first() {
        let mut h = ScrollHistory::default();
        let first = h.current();
        for i in 0..SCROLL_HISTORY_CAPACITY + 10 {
            h.push(at(i as f32));
        }
        let last = h.current();
        assert_eq!(h.restore(at(1.0), first), None);
        assert_eq!(h.restore(at(2.0), last), Some(at(1.0)));
        assert!(h.saved.len() <= SCROLL_HISTORY_CAPACITY);
    }
}
