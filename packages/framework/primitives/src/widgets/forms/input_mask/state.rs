//! Stateful masked text editor engine ([`InputMaskState`]) and disposed-scope-safe reactive
//! handle ([`InputMaskHandle`]) with exact caret/selection mapping across mid-string insert,
//! backspace/delete over literal delimiters, selection replacement, paste, and IME composition.

mod handle;

pub use handle::{InputMaskHandle, use_input_mask};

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
    /// Whether this edit changed the stored slots, independently of display literals.
    pub raw_changed: bool,
}

/// Headless masked text editing engine owning exact caret mapping across literal delimiters,
/// selection replacement, paste normalization, and IME composition protection.
#[derive(Debug, Clone)]
pub struct InputMaskState {
    pattern: MaskPattern,
    raw: String,
    formatted: String,
    selection: MaskSelection,
    composition: Option<(String, MaskSelection)>,
    pub(super) write_epoch: u64,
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
            composition: None,
            write_epoch: 0,
        }
    }

    /// Creates an [`InputMaskState`] seeded with initial value `initial` (raw or formatted).
    #[must_use]
    pub fn with_initial(pattern: MaskPattern, initial: &str) -> Self {
        let mut s = Self::new(pattern);
        let _ = s.set_value(initial);
        s
    }

    /// Restores unmasked slot data without interpreting leading literals.
    #[must_use]
    pub fn from_raw(pattern: MaskPattern, raw: &str) -> Self {
        let mut state = Self::new(pattern);
        let _ = state.set_raw(raw);
        state
    }

    /// Active compiled [`MaskPattern`].
    #[inline]
    #[must_use]
    pub fn pattern(&self) -> &MaskPattern {
        &self.pattern
    }

    /// Replaces the mask pattern and re-formats the existing raw characters.
    pub fn set_pattern(&mut self, pattern: MaskPattern) -> MaskEditResult {
        let mut raw = String::with_capacity(self.raw.len());
        self.copy_slots(0, &pattern, 0, &mut raw);
        self.commit_external(raw, Some(pattern))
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

    /// Formatted value before the active IME preedit, or the current display at rest.
    #[must_use]
    pub fn committed_formatted(&self) -> &str {
        self.composition
            .as_ref()
            .map_or(&self.formatted, |(before, _)| before)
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
        self.selection.focus
    }

    /// Current caret offset in UTF-8 bytes inside [`Self::formatted`].
    #[inline]
    #[must_use]
    pub fn caret_byte(&self) -> usize {
        char_to_byte(&self.formatted, self.selection.focus)
    }

    /// Returns `true` while an active IME composition preedit is in progress.
    #[inline]
    #[must_use]
    pub const fn is_composing(&self) -> bool {
        self.composition.is_some()
    }

    /// Monotonic counter incremented on every mutation through [`InputMaskHandle::write`].
    #[inline]
    #[must_use]
    pub const fn write_epoch(&self) -> u64 {
        self.write_epoch
    }

    /// Current completion / validation state.
    #[inline]
    #[must_use]
    pub fn validation(&self) -> MaskValidationState {
        self.pattern.validate_normalized(&self.raw)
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
        if self.composition.is_none() {
            self.composition = Some((self.formatted.clone(), self.selection));
        }
    }

    /// Ends IME composition while preserving and re-normalizing the existing full buffer (never
    /// clobbering existing text with an empty cancel slice or partial preedit slice).
    pub fn finish_composition(&mut self) -> MaskEditResult {
        let Some((before, selection)) = self.composition.take() else {
            return self.snapshot(false);
        };
        let post = self.caret_byte();
        self.selection = selection;
        if before == self.formatted {
            return self.snapshot(false);
        }
        let current = std::mem::replace(&mut self.formatted, before);
        self.apply_change_at(&current, Some(post))
    }

    /// Sets a formatted or unmasked value. An exact display echo preserves the selection.
    pub fn set_value(&mut self, value: &str) -> MaskEditResult {
        if value == self.formatted {
            return self.snapshot(false);
        }
        self.commit_external(self.pattern.extract_raw(value), None)
    }

    /// Whether these normalized slots already describe the committed display.
    /// A typed literal prefix can be visible even when the slots are empty.
    #[must_use]
    pub fn matches_raw(&self, raw: &str) -> bool {
        raw == self.raw
            && self
                .pattern
                .formatted_chars(raw)
                .eq(self.committed_formatted().chars())
    }

    /// Sets unmasked characters. An echo of the stored slots is already normalized.
    pub fn set_raw(&mut self, raw: &str) -> MaskEditResult {
        if self.matches_raw(raw) {
            return self.snapshot(false);
        }
        self.commit_external(self.pattern.sanitize_raw(raw), None)
    }

    /// Processes a host text-change notification (`next_display`), computing exact mid-string
    /// insert, backspace/delete over literal delimiters, selection replacement, and paste
    /// semantics while preserving IME preedit untouched whenever [`Self::is_composing`] is `true`.
    pub fn apply_change(&mut self, next_display: &str) -> MaskEditResult {
        self.apply_change_at(next_display, None)
    }

    /// Reconcile the selection before an edit with the UTF-8 caret in its resulting buffer.
    pub fn apply_change_at(
        &mut self,
        next_display: &str,
        caret_byte: Option<usize>,
    ) -> MaskEditResult {
        let post = caret_byte.map(|offset| byte_to_char(next_display, offset));
        if self.is_composing() {
            let changed = self.formatted != next_display;
            self.formatted.clear();
            self.formatted.push_str(next_display);
            let end_c = post.unwrap_or_else(|| self.formatted.chars().count());
            self.selection = MaskSelection::caret(end_c);
            return self.snapshot(changed);
        }

        // Allow a leading delimiter to be typed over multiple events ("+" then "1").
        // When the first character is valid slot data, keep it as data.
        if self.raw.is_empty()
            && !next_display.is_empty()
            && let Some(kind) = self.pattern.slot_kind(0)
            && next_display.starts_with(|c| kind.accept(c).is_none())
            && next_display
                .chars()
                .enumerate()
                .all(|(i, c)| self.pattern.tokens().get(i) == Some(&MaskToken::Literal(c)))
        {
            let changed = self.formatted != next_display;
            next_display.clone_into(&mut self.formatted);
            self.selection = MaskSelection::caret(next_display.chars().count());
            return self.snapshot(changed);
        }
        if self.raw.is_empty() && next_display.is_empty() {
            return self.commit_raw(String::new(), 0, false);
        }
        let old_chars: Vec<char> = self.formatted.chars().collect();
        let new_chars: Vec<char> = next_display.chars().collect();
        let Some(span) = EditSpan::at_selection(&old_chars, &new_chars, self.selection, post)
        else {
            // The host set another text, as after autofill or a committed composition. Read all of
            // it and put the caret behind what changed.
            let changed_end =
                post.unwrap_or_else(|| EditSpan::shortest(&old_chars, &new_chars).new_end);
            let until_caret: String = new_chars[..changed_end].iter().collect();
            let raw = self.pattern.extract_raw(next_display);
            let caret = self.pattern.extract_raw(&until_caret).chars().count();
            return self.commit_raw(raw, caret, true);
        };

        let old_raw_len = self.raw.chars().count();
        let raw_start = self
            .pattern
            .raw_index_from_display_char(old_raw_len, span.start);
        let raw_end = self
            .pattern
            .raw_index_from_display_char(old_raw_len, span.old_end);
        let inserted: String = new_chars[span.start..span.new_end].iter().collect();

        // When the host removed only literals or guide slots, use the same direction
        // rules as an explicit key press. Forward Delete never reaches behind the caret.
        if inserted.is_empty() && span.start < span.old_end && raw_start == raw_end {
            return self.delete_selection(self.selection.start > span.start);
        }

        // The inserted segment is read from `raw_start` on, leaving out mask literals so pasting
        // "(555) 123-4567" or "12-34" works cleanly. When characters came in, the caret passes
        // adjacent delimiters so typing flows; after a deletion it stays behind the raw slot
        // that is left.
        let extracted = self.pattern.extract_raw_from_slot(&inserted, raw_start);
        if extracted.is_empty() && (!inserted.is_empty() || raw_start == raw_end) {
            // A rejected replacement must leave both the selected text and its direction intact.
            return self.snapshot(false);
        }
        self.replace_raw_range(raw_start, raw_end, &extracted, !extracted.is_empty())
    }

    /// Performs an explicit Backspace at the current selection (deleting the selected raw range or
    /// the raw slot immediately before the caret, automatically stepping backward over literals).
    pub fn apply_backspace(&mut self) -> MaskEditResult {
        self.delete_selection(true)
    }

    /// Deletes the selected slots, or the next filled slot for a collapsed caret.
    pub fn apply_delete(&mut self) -> MaskEditResult {
        self.delete_selection(false)
    }

    fn selected_slots(&self, raw_len: usize) -> (usize, usize) {
        let slot = |pos| self.pattern.raw_index_from_display_char(raw_len, pos);
        (slot(self.selection.start), slot(self.selection.end))
    }

    fn delete_selection(&mut self, backward: bool) -> MaskEditResult {
        if self.is_composing() {
            return self.snapshot(false);
        }
        let raw_len = self.raw.chars().count();
        let (mut start, mut end) = self.selected_slots(raw_len);
        if self.selection.is_collapsed() {
            if backward && start > 0 {
                start -= 1;
            } else if !backward && end < raw_len {
                end += 1;
            }
        }
        // A selected separator or guide can cover no slots. Only a collapsed
        // caret may extend a deletion to an adjacent digit.
        if start == end {
            self.selection = MaskSelection::caret(self.selection.start);
            return self.snapshot(false);
        }
        self.replace_raw_range(start, end, "", false)
    }

    /// Pastes `pasted` over the current selection, stripping matching literal delimiters and
    /// placing the caret cleanly after the pasted raw slots.
    pub fn apply_paste(&mut self, pasted: &str) -> MaskEditResult {
        if self.is_composing() {
            return self.snapshot(false);
        }
        let (start, end) = self.selected_slots(self.raw.chars().count());
        let extracted = self.pattern.extract_raw_from_slot(pasted, start);
        if !pasted.is_empty() && extracted.is_empty() {
            return self.snapshot(false);
        }
        self.replace_raw_range(start, end, &extracted, true)
    }

    fn replace_raw_range(
        &mut self,
        raw_start: usize,
        raw_end: usize,
        insert_raw: &str,
        advance_literals: bool,
    ) -> MaskEditResult {
        let mut combined: String = self.raw.chars().take(raw_start).collect();
        combined.push_str(insert_raw);
        let caret = raw_start + insert_raw.chars().count();
        self.copy_slots(raw_end, &self.pattern, caret, &mut combined);
        self.commit_raw(combined, caret, advance_literals)
    }

    // Existing output can move unchanged between identical slots, even for
    // custom transforms that cannot accept their own output a second time.
    fn copy_slots(&self, start: usize, target: &MaskPattern, dest: usize, out: &mut String) {
        let mut source = self.pattern.slots().zip(self.raw.chars()).skip(start);
        for kind in target.slots().skip(dest) {
            let Some(ch) = source.find_map(|(old, ch)| {
                if old == kind {
                    Some(ch)
                } else {
                    target.accept_raw(kind, ch)
                }
            }) else {
                break;
            };
            out.push(ch);
        }
    }

    // A parent can rewrite the just-typed character or regroup the same slots.
    // Keep an interior caret on the same side of any separator. Initial values
    // and writes at the end stay end-aligned, including when a guide is shown.
    fn commit_external(&mut self, raw: String, pattern: Option<MaskPattern>) -> MaskEditResult {
        let pos = self.caret_char();
        let raw_len = self.raw.chars().count();
        let slot = self.pattern.raw_index_from_display_char(raw_len, pos);
        let advance = self
            .pattern
            .token_index_of_slot(slot)
            .is_some_and(|next| next <= pos);
        if let Some(pattern) = pattern {
            self.pattern = pattern;
        }
        if slot == raw_len {
            self.commit_raw(raw, usize::MAX, false)
        } else {
            self.commit_raw(raw, slot, advance)
        }
    }

    /// Takes over `raw` with the caret behind its first `raw_caret` characters and, with
    /// `advance_literals`, behind the delimiters that follow, as long as a slot comes after them.
    fn commit_raw(
        &mut self,
        next_raw: String,
        raw_caret: usize,
        advance_literals: bool,
    ) -> MaskEditResult {
        let next_formatted = self.pattern.format_normalized(&next_raw);
        let raw_changed = next_raw != self.raw;
        let changed = raw_changed || next_formatted != self.formatted;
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
        MaskEditResult {
            raw_changed,
            ..self.snapshot(changed)
        }
    }

    fn snapshot(&self, changed: bool) -> MaskEditResult {
        MaskEditResult {
            formatted: self.formatted.clone(),
            raw: self.raw.clone(),
            caret_char: self.caret_char(),
            caret_byte: self.caret_byte(),
            validation: self.validation(),
            changed,
            raw_changed: false,
        }
    }
}
