//! Unicode-safe, zero-steady-state-allocation keyboard typeahead matching for [`crate::select`]
//! and other composite list controls.

/// Default keystroke accumulation timeout before the typeahead buffer resets (500 ms).
pub const DEFAULT_TYPEAHEAD_TIMEOUT_MS: u64 = 500;

/// Most UTF-8 bytes the query keeps (its pre-reserved capacity, so it never reallocates): an
/// auto-repeating key keeps refreshing the timeout but stops growing the buffer.
pub const MAX_TYPEAHEAD_BYTES: usize = 32;

/// Returns `true` when `key` is a printable single-character keystroke eligible for typeahead.
///
/// - Rejects multi-char named keys (`"Enter"`, `"ArrowDown"`, `"Escape"`, `"Shift"`).
/// - Rejects control characters (`'\t'`, `'\n'`, etc.).
/// - Accepts `' '` ONLY while `buffer_non_empty` is `true` so `"New York"` can be typed while
///   idle `Space` remains a trigger/selection key.
#[inline]
pub fn is_typeahead_key(key: &str, buffer_non_empty: bool) -> bool {
    let mut chars = key.chars();
    let Some(ch) = chars.next() else {
        return false;
    };
    if chars.next().is_some() || ch.is_control() {
        return false;
    }
    ch != ' ' || buffer_non_empty
}

/// Zero-allocation Unicode case-insensitive prefix test (`label` starts with `lower_query`).
///
/// Expects `lower_query` to already be lowercased (as stored in [`TypeaheadBuffer`]).
#[inline]
pub fn starts_with_unicode_ci(label: &str, lower_query: &str) -> bool {
    let mut q_chars = lower_query.chars();
    let mut l_chars = label.chars().flat_map(char::to_lowercase);
    loop {
        match q_chars.next() {
            None => return true,
            Some(qc) => match l_chars.next() {
                Some(lc) if lc == qc => continue,
                _ => return false,
            },
        }
    }
}

/// Reusable keyboard typeahead buffer with 500 ms expiry, Unicode case-folding, and
/// multi-character prefix priority before single-character repeat cycling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeaheadBuffer {
    buf: String,
    last_key_ms: Option<u64>,
    timeout_ms: u64,
}

impl Default for TypeaheadBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl TypeaheadBuffer {
    /// Creates a typeahead buffer with [`DEFAULT_TYPEAHEAD_TIMEOUT_MS`] and pre-reserved capacity.
    #[inline]
    pub fn new() -> Self {
        Self::with_timeout(DEFAULT_TYPEAHEAD_TIMEOUT_MS)
    }

    /// Creates a typeahead buffer with a custom timeout in milliseconds.
    #[inline]
    pub fn with_timeout(timeout_ms: u64) -> Self {
        Self {
            buf: String::with_capacity(MAX_TYPEAHEAD_BYTES),
            last_key_ms: None,
            timeout_ms,
        }
    }

    /// Returns the accumulated lowercased query string.
    #[inline]
    pub fn query(&self) -> &str {
        &self.buf
    }

    /// Returns `true` when no keystrokes are currently buffered.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Resets the query buffer and clears the last-keystroke timestamp.
    #[inline]
    pub fn clear(&mut self) {
        self.buf.clear();
        self.last_key_ms = None;
    }

    /// Expires the buffer if `now_ms - last_key_ms > timeout_ms`.
    #[inline]
    pub fn expire_if_stale(&mut self, now_ms: u64) {
        if let Some(prev) = self.last_key_ms
            && now_ms.saturating_sub(prev) > self.timeout_ms
        {
            self.buf.clear();
            self.last_key_ms = None;
        }
    }

    /// Appends `key` (lowercased in place) if it is a printable typeahead keystroke.
    /// Returns `true` when the keystroke was consumed into the buffer.
    pub fn push_key(&mut self, key: &str, now_ms: u64) -> bool {
        self.expire_if_stale(now_ms);
        if !is_typeahead_key(key, !self.buf.is_empty()) {
            return false;
        }
        let Some(ch) = key.chars().next() else {
            return false;
        };
        let lower = ch.to_lowercase();
        if self.buf.len() + lower.clone().map(char::len_utf8).sum::<usize>() <= MAX_TYPEAHEAD_BYTES {
            self.buf.extend(lower);
        }
        self.last_key_ms = Some(now_ms);
        true
    }

    /// Finds the next enabled matching option index with zero heap allocations.
    ///
    /// Matching priority:
    /// 1. For multi-character buffers (e.g. `"rr"`, `"new y"`), matches the full prefix first
    ///    starting at `current.unwrap_or(0)` so `"rr"` selects `"RR Crossing"` before cycling.
    /// 2. If no full-prefix match exists AND every buffered character is identical (e.g. tapping
    ///    `'r'` repeatedly when no `"RR..."` option exists), cycles to the next enabled option
    ///    starting with that single character after `current`.
    /// 3. For single-character buffers, matches the first enabled option starting with that
    ///    character after `current` (wrapping around).
    pub fn match_option<T>(
        &self,
        options: &[T],
        current: Option<usize>,
        label_of: impl Fn(&T) -> &str,
        is_disabled: impl Fn(&T) -> bool,
    ) -> Option<usize> {
        let len = options.len();
        if self.buf.is_empty() || len == 0 {
            return None;
        }
        let find_from = |prefix: &str, start: usize| -> Option<usize> {
            for offset in 0..len {
                let idx = (start + offset) % len;
                let item = &options[idx];
                if !is_disabled(item) && starts_with_unicode_ci(label_of(item), prefix) {
                    return Some(idx);
                }
            }
            None
        };

        let mut chars = self.buf.chars();
        let first = chars.next()?;
        let is_multi = chars.next().is_some();

        if is_multi {
            let start = current.map_or(0, |i| i % len);
            if let Some(found) = find_from(&self.buf, start) {
                return Some(found);
            }
            if self.buf.chars().all(|c| c == first) {
                let single = &self.buf[..first.len_utf8()];
                let cycle_start = current.map_or(0, |i| (i + 1) % len);
                return find_from(single, cycle_start);
            }
            None
        } else {
            let cycle_start = current.map_or(0, |i| (i + 1) % len);
            find_from(&self.buf, cycle_start)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Opt(&'static str, bool);

    #[test]
    fn unicode_prefix_multi_char_priority_single_char_cycle_space_and_timeout() {
        let opts = [
            Opt("Alpha", false),
            Opt("Übung", false),
            Opt("Rust", false),
            Opt("Ruby", false),
            Opt("RR Crossing", false),
            Opt("New York", false),
            Opt("Disabled Option", true),
        ];
        let mut tb = TypeaheadBuffer::new();

        // Idle Space is NOT typeahead; control & named keys are rejected.
        assert!(!tb.push_key(" ", 100));
        assert!(!tb.push_key("ArrowDown", 100));
        assert!(!tb.push_key("Enter", 100));
        assert!(!tb.push_key("\n", 100));

        // Unicode case-insensitive match: "ü" matches "Übung".
        assert!(tb.push_key("ü", 100));
        assert_eq!(tb.match_option(&opts, None, |o| o.0, |o| o.1), Some(1));

        // After 500ms timeout, buffer resets.
        assert!(tb.push_key("r", 700));
        assert_eq!(tb.query(), "r");
        assert_eq!(tb.match_option(&opts, None, |o| o.0, |o| o.1), Some(2));

        // Second 'r' within timeout prefers multi-char "rr" ("RR Crossing") over cycling "Ruby".
        assert!(tb.push_key("r", 800));
        assert_eq!(tb.query(), "rr");
        assert_eq!(tb.match_option(&opts, Some(2), |o| o.0, |o| o.1), Some(4));

        // Without an "RR..." entry, repeated 'r' cycles Rust -> Ruby -> Rust.
        let no_rr = [Opt("Rust", false), Opt("Ruby", false)];
        let mut tb2 = TypeaheadBuffer::new();
        assert!(tb2.push_key("r", 100));
        assert_eq!(tb2.match_option(&no_rr, None, |o| o.0, |o| o.1), Some(0));
        assert!(tb2.push_key("r", 200));
        assert_eq!(tb2.match_option(&no_rr, Some(0), |o| o.0, |o| o.1), Some(1));
        assert!(tb2.push_key("r", 300));
        assert_eq!(tb2.match_option(&no_rr, Some(1), |o| o.0, |o| o.1), Some(0));

        // Space is allowed while buffer is non-empty ("new y" -> "New York").
        let mut tb3 = TypeaheadBuffer::new();
        for (i, k) in ["n", "e", "w", " ", "y"].iter().enumerate() {
            assert!(tb3.push_key(k, 1000 + (i as u64) * 50));
        }
        assert_eq!(tb3.query(), "new y");
        assert_eq!(tb3.match_option(&opts, None, |o| o.0, |o| o.1), Some(5));

        // Disabled entries are skipped.
        let mut tb4 = TypeaheadBuffer::new();
        assert!(tb4.push_key("d", 100));
        assert_eq!(tb4.match_option(&opts, None, |o| o.0, |o| o.1), None);
    }
}
