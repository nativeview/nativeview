//! Stateful masked text editor engine ([`InputMaskState`]) and disposed-scope-safe reactive
//! handle ([`InputMaskHandle`]) with exact caret/selection mapping across mid-string insert,
//! backspace/delete over literal delimiters, selection replacement, paste, and IME composition.

use nativeview_reactive::{LocalSignal, StoredValue};

use super::edit_span::EditSpan;
use super::pattern::{MaskPattern, MaskToken, MaskValidationState, byte_to_char, char_to_byte};

/// Directional UTF-8 character selection range within a masked display string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MaskSelection {
    /// Ordered selection start character offset (`<= end`).
    pub start: usize,
    /// Ordered selection end character offset.
    pub end: usize,
    /// Fixed anchor end where selection began.
    pub anchor: usize,
    /// Active caret / focus end of the selection.
    pub focus: usize,
}

impl MaskSelection {
    /// Collapsed caret at `pos` characters.
    #[inline]
    #[must_use]
    pub const fn caret(pos: usize) -> Self {
        Self {
            start: pos,
            end: pos,
            anchor: pos,
            focus: pos,
        }
    }

    /// Directional character range preserving `anchor` and `focus` alongside ordered `[start, end]`.
    #[inline]
    #[must_use]
    pub const fn range(anchor: usize, focus: usize) -> Self {
        if anchor <= focus {
            Self {
                start: anchor,
                end: focus,
                anchor,
                focus,
            }
        } else {
            Self {
                start: focus,
                end: anchor,
                anchor,
                focus,
            }
        }
    }

    /// Returns `true` when `start == end`.
    #[inline]
    #[must_use]
    pub const fn is_collapsed(self) -> bool {
        self.start == self.end
    }

    /// Returns `true` when selection extends backward (`focus < anchor`).
    #[inline]
    #[must_use]
    pub const fn is_backward(self) -> bool {
        self.focus < self.anchor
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

    /// Updates tracked selection from UTF-8 byte offsets reported by `on_selection_change`,
    /// preserving `anchor -> focus` selection direction.
    pub fn set_selection_bytes(&mut self, anchor_byte: usize, focus_byte: usize) {
        let a = byte_to_char(&self.formatted, anchor_byte);
        let b = byte_to_char(&self.formatted, focus_byte);
        self.selection = MaskSelection::range(a, b);
    }

    /// Updates tracked selection directly in character offsets, preserving `anchor -> focus`.
    pub fn set_selection_chars(&mut self, anchor: usize, focus: usize) {
        let max_c = self.formatted.chars().count();
        self.selection = MaskSelection::range(anchor.min(max_c), focus.min(max_c));
    }

    /// Enters IME composition mode so preedit characters are preserved verbatim without
    /// premature mask stripping or caret jumps.
    pub fn begin_composition(&mut self) {
        self.composing = true;
    }

    /// Ends IME composition while preserving and re-normalizing the existing full buffer (never
    /// clobbering existing text with an empty cancel slice or partial preedit slice).
    pub fn finish_composition(&mut self) -> MaskEditResult {
        self.composing = false;
        let current = self.formatted.clone();
        self.set_value(&current)
    }

    /// Sets the value from either a formatted or unmasked string, placing the caret at the end.
    pub fn set_value(&mut self, value: &str) -> MaskEditResult {
        let extracted = self.pattern.extract_raw(value);
        self.set_raw(&extracted)
    }

    /// Sets the unmasked raw characters directly, placing the caret at the end of filled slots.
    pub fn set_raw(&mut self, raw: &str) -> MaskEditResult {
        self.commit_raw(raw, usize::MAX, false)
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

        let old_chars: Vec<char> = self.formatted.chars().collect();
        let new_chars: Vec<char> = next_display.chars().collect();
        let Some(span) = EditSpan::at_selection(&old_chars, &new_chars, self.selection) else {
            // The host set another text, as after autofill or a committed composition. Read all of
            // it and put the caret behind what changed.
            let changed_end = EditSpan::shortest(&old_chars, &new_chars).new_end;
            let until_caret: String = new_chars[..changed_end].iter().collect();
            let raw = self.pattern.extract_raw(next_display);
            let caret = self.pattern.extract_raw(&until_caret).chars().count();
            return self.commit_raw(&raw, caret, true);
        };

        let old_raw_len = self.raw.chars().count();
        let mut raw_start = self
            .pattern
            .raw_index_from_display_char(old_raw_len, span.start);
        let mut raw_end = self
            .pattern
            .raw_index_from_display_char(old_raw_len, span.old_end);
        let inserted: String = new_chars[span.start..span.new_end].iter().collect();
        let deleted = &old_chars[span.start..span.old_end];

        // Pure deletion across literal delimiters or guide placeholders with no inserted chars:
        // - Backspace over a literal or trailing guide placeholder deletes the preceding raw slot.
        // - Forward Delete over a literal deletes the following raw slot.
        if inserted.is_empty() && raw_start == raw_end {
            let deleted_has_literal = (span.start..span.old_end)
                .any(|i| matches!(self.pattern.tokens().get(i), Some(MaskToken::Literal(_))));
            let deleted_has_guide = self
                .pattern
                .guide_char()
                .is_some_and(|guide| deleted.contains(&guide));
            if deleted_has_literal || deleted_has_guide {
                let is_forward_delete = deleted_has_literal
                    && self.selection.is_collapsed()
                    && self.selection.start <= span.start
                    && raw_end < old_raw_len;
                if is_forward_delete {
                    raw_end += 1;
                } else {
                    raw_start = raw_start.saturating_sub(1);
                }
            }
        }

        // The inserted segment is read from `raw_start` on, leaving out mask literals so pasting
        // "(555) 123-4567" or "12-34" works cleanly. When characters came in, the caret passes
        // adjacent delimiters so typing flows; after a deletion it stays behind the raw slot
        // that is left.
        let extracted = self.pattern.extract_raw_from_slot(&inserted, raw_start);
        if extracted.is_empty() && raw_start == raw_end {
            // No slot took what was typed. The caret stays, also behind a delimiter.
            self.selection = MaskSelection::caret(span.start);
            return self.snapshot(false);
        }
        self.replace_raw_range(raw_start, raw_end, &extracted, !extracted.is_empty())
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
        let old_raw = self.raw.chars();
        let combined: String = old_raw
            .clone()
            .take(raw_start)
            .chain(insert_raw.chars())
            .chain(old_raw.skip(raw_end))
            .collect();
        let caret = raw_start + insert_raw.chars().count();
        self.commit_raw(&combined, caret, advance_literals)
    }

    /// Takes over `raw` with the caret behind its first `raw_caret` characters and, with
    /// `advance_literals`, behind the delimiters that follow, as long as a slot comes after them.
    fn commit_raw(
        &mut self,
        raw: &str,
        raw_caret: usize,
        advance_literals: bool,
    ) -> MaskEditResult {
        let next_raw = self.pattern.sanitize_raw(raw);
        let next_formatted = self.pattern.format_raw(&next_raw);
        let changed = next_raw != self.raw || next_formatted != self.formatted;
        self.raw = next_raw;
        self.formatted = next_formatted;
        let raw_len = self.raw.chars().count();
        let raw_caret = raw_caret.min(raw_len);
        let caret = self.pattern.display_char_from_raw_index(
            self.formatted.chars().count(),
            raw_len,
            raw_caret,
            advance_literals && raw_caret < self.pattern.slot_count(),
        );
        self.selection = MaskSelection::caret(caret);
        self.snapshot(changed)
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
///
/// Tracks cursor/selection inside a non-reactive [`StoredValue`] so caret movements never trigger
/// reactive re-renders or controlled-value sync effects while still informing the next edit diff.
#[derive(Clone, Copy)]
pub struct InputMaskHandle {
    state: LocalSignal<InputMaskState>,
    selection: StoredValue<MaskSelection>,
}

impl InputMaskHandle {
    /// Creates a new reactive handle for `pattern`.
    #[must_use]
    pub fn new(pattern: MaskPattern) -> Self {
        let initial = InputMaskState::new(pattern);
        let sel = initial.selection();
        Self {
            state: LocalSignal::new(initial),
            selection: StoredValue::new(sel),
        }
    }

    /// Creates a reactive handle initialized with `initial` value.
    #[must_use]
    pub fn with_initial(pattern: MaskPattern, initial: &str) -> Self {
        let st = InputMaskState::with_initial(pattern, initial);
        let sel = st.selection();
        Self {
            state: LocalSignal::new(st),
            selection: StoredValue::new(sel),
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

    /// Reads the underlying state without subscribing (returning `None` if disposed).
    #[inline]
    pub fn with_untracked<R>(&self, f: impl FnOnce(&InputMaskState) -> R) -> Option<R> {
        self.state.try_with_untracked(f).ok()
    }

    /// Mutates the underlying state safely (returning `None` if disposed), syncing the tracked
    /// non-reactive selection into and back out of [`InputMaskState`].
    #[inline]
    pub fn write<R>(&self, f: impl FnOnce(&mut InputMaskState) -> R) -> Option<R> {
        let tracked_sel = self.selection.try_with(|v| *v).ok();
        let out = self
            .state
            .try_write(|s| {
                if let Some(sel) = tracked_sel {
                    s.selection = sel;
                }
                let r = f(s);
                let _ = self.selection.try_set(s.selection);
                r
            })
            .ok()?;
        Some(out)
    }

    /// Records the latest host selection in UTF-8 byte offsets without triggering reactive
    /// subscribers on `formatted()` / `raw()`.
    pub fn set_selection_bytes(&self, anchor_byte: usize, focus_byte: usize) {
        let sel = self.with_untracked(|s| {
            let a = byte_to_char(s.formatted(), anchor_byte);
            let b = byte_to_char(s.formatted(), focus_byte);
            MaskSelection::range(a, b)
        });
        if let Some(next) = sel {
            let _ = self.selection.try_set(next);
        }
    }

    /// Returns the latest tracked [`MaskSelection`] without subscribing reactively.
    #[inline]
    #[must_use]
    pub fn selection(&self) -> MaskSelection {
        self.selection.try_with(|v| *v).unwrap_or_default()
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

    /// Ends IME composition while re-normalizing the existing buffer safely.
    pub fn finish_composition(&self) -> Option<MaskEditResult> {
        self.write(InputMaskState::finish_composition)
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
