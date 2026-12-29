//! Stateful masked text editor engine ([`InputMaskState`]) and disposed-scope-safe reactive
//! handle ([`InputMaskHandle`]) with exact caret/selection mapping across mid-string insert,
//! backspace/delete over literal delimiters, selection replacement, paste, and IME composition.

use nativeview_reactive::LocalSignal;

use super::pattern::{
    MaskPattern, MaskToken, MaskValidationState, byte_to_char, char_to_byte,
};

/// UTF-8 character selection range within a masked display string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MaskSelection {
    /// Selection start character offset (`<= end`).
    pub start: usize,
    /// Selection end character offset.
    pub end: usize,
}

impl MaskSelection {
    /// Collapsed caret at `pos` characters.
    #[inline]
    #[must_use]
    pub const fn caret(pos: usize) -> Self {
        Self {
            start: pos,
            end: pos,
        }
    }

    /// Normalized character range `[min(a, b), max(a, b)]`.
    #[inline]
    #[must_use]
    pub const fn range(a: usize, b: usize) -> Self {
        if a <= b {
            Self { start: a, end: b }
        } else {
            Self { start: b, end: a }
        }
    }

    /// Returns `true` when `start == end`.
    #[inline]
    #[must_use]
    pub const fn is_collapsed(self) -> bool {
        self.start == self.end
    }
}

/// Snapshot produced by every [`InputMaskState`] edit operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaskEditResult {
    /// Formatted display text for the text input control.
    pub formatted: String,
    /// Unmasked raw slot characters.
    pub raw: String,
    /// Resolved caret offset in Unicode scalar characters.
    pub caret_char: usize,
    /// Resolved caret offset in UTF-8 bytes (ready for `TextSelection::caret`).
    pub caret_byte: usize,
    /// Current validation/completion state.
    pub validation: MaskValidationState,
    /// `true` when either `formatted` or `raw` changed.
    pub changed: bool,
}

/// Headless masked text editing engine owning exact caret mapping across literal delimiters,
/// selection replacement, paste normalization, and IME composition protection.
#[derive(Debug, Clone)]
pub struct InputMaskState {
    pattern: MaskPattern,
    raw: String,
    formatted: String,
    selection: MaskSelection,
    composing: bool,
}

impl InputMaskState {
    /// Creates an empty [`InputMaskState`] for `pattern`.
    #[must_use]
    pub fn new(pattern: MaskPattern) -> Self {
        Self {
            pattern,
            raw: String::new(),
            formatted: String::new(),
            selection: MaskSelection::caret(0),
            composing: false,
        }
    }

    /// Creates an [`InputMaskState`] seeded with initial value `initial` (raw or formatted).
    #[must_use]
    pub fn with_initial(pattern: MaskPattern, initial: &str) -> Self {
        let mut s = Self::new(pattern);
        let _ = s.set_value(initial);
        s
    }

    /// Active compiled [`MaskPattern`].
    #[inline]
    #[must_use]
    pub fn pattern(&self) -> &MaskPattern {
        &self.pattern
    }

    /// Replaces the mask pattern and re-formats the existing raw characters.
    pub fn set_pattern(&mut self, pattern: MaskPattern) -> MaskEditResult {
        self.pattern = pattern;
        let raw_copy = self.raw.clone();
        self.set_raw(&raw_copy)
    }

    /// Current unmasked raw slot characters.
    #[inline]
    #[must_use]
    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// Current formatted display string (or live IME preedit while composing).
    #[inline]
    #[must_use]
    pub fn formatted(&self) -> &str {
        &self.formatted
    }

    /// Current character selection range.
    #[inline]
    #[must_use]
    pub const fn selection(&self) -> MaskSelection {
        self.selection
    }

    /// Current caret offset in Unicode scalar characters.
    #[inline]
    #[must_use]
    pub const fn caret_char(&self) -> usize {
        self.selection.end
    }

    /// Current caret offset in UTF-8 bytes inside [`Self::formatted`].
    #[inline]
    #[must_use]
    pub fn caret_byte(&self) -> usize {
        char_to_byte(&self.formatted, self.selection.end)
    }

    /// Returns `true` while an active IME composition preedit is in progress.
    #[inline]
    #[must_use]
    pub const fn is_composing(&self) -> bool {
        self.composing
    }

    /// Current completion / validation state.
    #[inline]
    #[must_use]
    pub fn validation(&self) -> MaskValidationState {
        self.pattern.validate(&self.raw)
    }

    /// Updates tracked selection from UTF-8 byte offsets reported by `on_selection_change`.
    pub fn set_selection_bytes(&mut self, start_byte: usize, end_byte: usize) {
        let a = byte_to_char(&self.formatted, start_byte);
        let b = byte_to_char(&self.formatted, end_byte);
        self.selection = MaskSelection::range(a, b);
    }

    /// Updates tracked selection directly in character offsets.
    pub fn set_selection_chars(&mut self, start: usize, end: usize) {
        let max_c = self.formatted.chars().count();
        self.selection = MaskSelection::range(start.min(max_c), end.min(max_c));
    }

    /// Enters IME composition mode so preedit characters are preserved verbatim without
    /// premature mask stripping or caret jumps.
    pub fn begin_composition(&mut self) {
        self.composing = true;
    }

    /// Commits IME composition text, re-applying the mask cleanly and placing the caret at the
    /// end of the committed raw slots.
    pub fn end_composition(&mut self, committed: &str) -> MaskEditResult {
        self.composing = false;
        self.set_value(committed)
    }

    /// Sets the value from either a formatted or unmasked string, placing the caret at the end.
    pub fn set_value(&mut self, value: &str) -> MaskEditResult {
        let extracted = self.pattern.extract_raw(value);
        self.set_raw(&extracted)
    }

    /// Sets the unmasked raw characters directly, placing the caret at the end of filled slots.
    pub fn set_raw(&mut self, raw: &str) -> MaskEditResult {
        let prev_fmt = self.formatted.clone();
        let prev_raw = self.raw.clone();
        self.raw = self.pattern.sanitize_raw(raw);
        self.formatted = self.pattern.format_raw(&self.raw);
        let fmt_chars = self.formatted.chars().count();
        let raw_len = self.raw.chars().count();
        let caret = self
            .pattern
            .display_char_from_raw_index(fmt_chars, raw_len, raw_len, false);
        self.selection = MaskSelection::caret(caret);
        self.snapshot(self.formatted != prev_fmt || self.raw != prev_raw)
    }

    /// Processes a host text-change notification (`next_display`), computing exact mid-string
    /// insert, backspace/delete over literal delimiters, selection replacement, and paste
    /// semantics while preserving IME preedit untouched whenever [`Self::is_composing`] is `true`.
    pub fn apply_change(&mut self, next_display: &str) -> MaskEditResult {
        if self.composing {
            let changed = self.formatted != next_display;
            self.formatted.clear();
            self.formatted.push_str(next_display);
            let end_c = self.formatted.chars().count();
            self.selection = MaskSelection::caret(end_c);
            return self.snapshot(changed);
        }

        let prev_fmt = self.formatted.clone();
        let prev_raw = self.raw.clone();
        let old_chars: Vec<char> = prev_fmt.chars().collect();
        let new_chars: Vec<char> = next_display.chars().collect();

        // Compute minimal character-level diff `(prefix, old_end, new_end)`.
        let mut prefix = 0usize;
        let min_len = old_chars.len().min(new_chars.len());
        while prefix < min_len && old_chars[prefix] == new_chars[prefix] {
            prefix += 1;
        }
        let mut old_end = old_chars.len();
        let mut new_end = new_chars.len();
        while old_end > prefix
            && new_end > prefix
            && old_chars[old_end - 1] == new_chars[new_end - 1]
        {
            old_end -= 1;
            new_end -= 1;
        }

        let old_raw_chars: Vec<char> = self.raw.chars().collect();
        let old_raw_len = old_raw_chars.len();
        let mut raw_start = self
            .pattern
            .raw_index_from_display_char(old_raw_len, prefix);
        let mut raw_end = self
            .pattern
            .raw_index_from_display_char(old_raw_len, old_end);

        let inserted: String = new_chars[prefix..new_end].iter().collect();
        let deleted_len = old_end.saturating_sub(prefix);

        // Pure deletion across literal-only delimiter(s) with no inserted characters:
        // - If previous caret was at or after `old_end` (Backspace over literal), delete the raw
        //   slot immediately BEFORE the literal so Backspace never stalls on delimiters!
        // - If previous caret was at `prefix` (Forward Delete over literal), delete the raw slot
        //   immediately AFTER the literal!
        if inserted.is_empty() && deleted_len > 0 && raw_start == raw_end {
            let deleted_has_literal = (prefix..old_end).any(|i| {
                matches!(self.pattern.tokens().get(i), Some(MaskToken::Literal(_)))
            });
            if deleted_has_literal {
                let is_forward_delete =
                    self.selection.is_collapsed() && self.selection.start <= prefix && raw_end < old_raw_len;
                if is_forward_delete {
                    raw_end = (raw_end + 1).min(old_raw_len);
                } else {
                    raw_start = raw_start.saturating_sub(1);
                }
            }
        }

        // Extract valid raw characters from the inserted segment starting at `raw_start`,
        // skipping matching mask literals so pasting "(555) 123-4567" or "12-34" works cleanly.
        let extracted_insert = if inserted.is_empty() {
            String::new()
        } else {
            self.pattern.extract_raw_from_slot(&inserted, raw_start)
        };
        let inserted_raw_len = extracted_insert.chars().count();

        let mut combined_raw =
            String::with_capacity(old_raw_len + inserted_raw_len);
        for &ch in old_raw_chars.iter().take(raw_start) {
            combined_raw.push(ch);
        }
        combined_raw.push_str(&extracted_insert);
        for &ch in old_raw_chars.iter().skip(raw_end) {
            combined_raw.push(ch);
        }

        let sanitized = self.pattern.sanitize_raw(&combined_raw);
        let new_raw_len = sanitized.chars().count();
        let target_raw_caret = (raw_start + inserted_raw_len).min(new_raw_len);

        self.raw = sanitized;
        self.formatted = self.pattern.format_raw(&self.raw);
        let fmt_chars = self.formatted.chars().count();
        // When inserting characters (and more slots remain), advance caret past adjacent literal
        // delimiters so typing flows naturally; on deletion keep caret right after the surviving
        // raw slot without jumping forward over delimiters.
        let advance_literals = inserted_raw_len > 0 && target_raw_caret < self.pattern.slot_count();
        let next_caret = self.pattern.display_char_from_raw_index(
            fmt_chars,
            new_raw_len,
            target_raw_caret,
            advance_literals,
        );
        self.selection = MaskSelection::caret(next_caret);
        self.snapshot(self.formatted != prev_fmt || self.raw != prev_raw)
    }

    /// Performs an explicit Backspace at the current selection (deleting the selected raw range or
    /// the raw slot immediately before the caret, automatically stepping backward over literals).
    pub fn apply_backspace(&mut self) -> MaskEditResult {
        if self.composing {
            return self.snapshot(false);
        }
        let raw_chars: Vec<char> = self.raw.chars().collect();
        let raw_len = raw_chars.len();
        let mut start = self
            .pattern
            .raw_index_from_display_char(raw_len, self.selection.start);
        let end = self
            .pattern
            .raw_index_from_display_char(raw_len, self.selection.end);
        if start == end {
            if start == 0 {
                return self.snapshot(false);
            }
            start -= 1;
        }
        self.replace_raw_range(start, end, "", false)
    }

    /// Performs an explicit forward Delete at the current selection (deleting the selected raw
    /// range or the raw slot immediately after the caret, stepping forward over literals).
    pub fn apply_delete(&mut self) -> MaskEditResult {
        if self.composing {
            return self.snapshot(false);
        }
        let raw_chars: Vec<char> = self.raw.chars().collect();
        let raw_len = raw_chars.len();
        let start = self
            .pattern
            .raw_index_from_display_char(raw_len, self.selection.start);
        let mut end = self
            .pattern
            .raw_index_from_display_char(raw_len, self.selection.end);
        if start == end {
            if end >= raw_len {
                return self.snapshot(false);
            }
            end += 1;
        }
        self.replace_raw_range(start, end, "", false)
    }

    /// Pastes `pasted` over the current selection, stripping matching literal delimiters and
    /// placing the caret cleanly after the pasted raw slots.
    pub fn apply_paste(&mut self, pasted: &str) -> MaskEditResult {
        if self.composing {
            return self.snapshot(false);
        }
        let raw_len = self.raw.chars().count();
        let start = self
            .pattern
            .raw_index_from_display_char(raw_len, self.selection.start);
        let end = self
            .pattern
            .raw_index_from_display_char(raw_len, self.selection.end);
        let extracted = self.pattern.extract_raw_from_slot(pasted, start);
        self.replace_raw_range(start, end, &extracted, true)
    }

    fn replace_raw_range(
        &mut self,
        raw_start: usize,
        raw_end: usize,
        insert_raw: &str,
        advance_literals: bool,
    ) -> MaskEditResult {
        let prev_fmt = self.formatted.clone();
        let prev_raw = self.raw.clone();
        let old_raw: Vec<char> = self.raw.chars().collect();
        let inserted_len = insert_raw.chars().count();
        let mut combined = String::with_capacity(old_raw.len() + inserted_len);
        for &ch in old_raw.iter().take(raw_start) {
            combined.push(ch);
        }
        combined.push_str(insert_raw);
        for &ch in old_raw.iter().skip(raw_end) {
            combined.push(ch);
        }
        self.raw = self.pattern.sanitize_raw(&combined);
        self.formatted = self.pattern.format_raw(&self.raw);
        let new_raw_len = self.raw.chars().count();
        let fmt_len = self.formatted.chars().count();
        let target_raw = (raw_start + inserted_len).min(new_raw_len);
        let caret = self.pattern.display_char_from_raw_index(
            fmt_len,
            new_raw_len,
            target_raw,
            advance_literals && target_raw < self.pattern.slot_count(),
        );
        self.selection = MaskSelection::caret(caret);
        self.snapshot(self.formatted != prev_fmt || self.raw != prev_raw)
    }

    fn snapshot(&self, changed: bool) -> MaskEditResult {
        MaskEditResult {
            formatted: self.formatted.clone(),
            raw: self.raw.clone(),
            caret_char: self.selection.end,
            caret_byte: self.caret_byte(),
            validation: self.validation(),
            changed,
        }
    }
}

/// Disposed-scope-safe reactive `Copy` handle wrapping [`InputMaskState`].
#[derive(Clone, Copy)]
pub struct InputMaskHandle {
    state: LocalSignal<InputMaskState>,
}

impl InputMaskHandle {
    /// Creates a new reactive handle for `pattern`.
    #[must_use]
    pub fn new(pattern: MaskPattern) -> Self {
        Self {
            state: LocalSignal::new(InputMaskState::new(pattern)),
        }
    }

    /// Creates a reactive handle initialized with `initial` value.
    #[must_use]
    pub fn with_initial(pattern: MaskPattern, initial: &str) -> Self {
        Self {
            state: LocalSignal::new(InputMaskState::with_initial(pattern, initial)),
        }
    }

    /// Returns `true` while the owning reactive scope is alive.
    #[inline]
    #[must_use]
    pub fn is_alive(&self) -> bool {
        self.state.try_with_untracked(|_| ()).is_ok()
    }

    /// Reads the underlying state reactively (returning `None` if disposed).
    #[inline]
    pub fn with<R>(&self, f: impl FnOnce(&InputMaskState) -> R) -> Option<R> {
        self.state.try_with(f).ok()
    }

    /// Mutates the underlying state safely (returning `None` if disposed).
    #[inline]
    pub fn write<R>(&self, f: impl FnOnce(&mut InputMaskState) -> R) -> Option<R> {
        self.state.try_write(f).ok()
    }

    /// Current formatted display string.
    #[must_use]
    pub fn formatted(&self) -> String {
        self.with(|s| s.formatted().to_owned()).unwrap_or_default()
    }

    /// Current raw unmasked string.
    #[must_use]
    pub fn raw(&self) -> String {
        self.with(|s| s.raw().to_owned()).unwrap_or_default()
    }

    /// Current validation status.
    #[must_use]
    pub fn validation(&self) -> MaskValidationState {
        self.with(InputMaskState::validation)
            .unwrap_or(MaskValidationState::Empty)
    }

    /// Applies a text-change event safely.
    pub fn apply_change(&self, next_display: &str) -> Option<MaskEditResult> {
        self.write(|s| s.apply_change(next_display))
    }

    /// Sets the value directly from raw or formatted text.
    pub fn set_value(&self, value: &str) -> Option<MaskEditResult> {
        self.write(|s| s.set_value(value))
    }
}

/// Creates a scoped [`InputMaskHandle`] for `pattern`.
#[inline]
#[must_use]
pub fn use_input_mask(pattern: MaskPattern) -> InputMaskHandle {
    InputMaskHandle::new(pattern)
}
