//! Headless [`CodeEditorState`] wrapping [`PieceTable`] with cursor, selection, indentation,
//! smart newline, word navigation, and undo/redo.

use std::borrow::Cow;
use std::sync::Arc;

use crate::components::interactive::monotonic_now_ms;
use crate::undo_redo::{coalesce_key, match_undo_redo_key, UndoRedoKeyAction};

use super::piece_table::PieceTable;
use super::tokens::{CodeEditorAction, CodeEditorConfig, CodeSelection};

const TYPING_COALESCE_BASE: u64 = coalesce_key("code_editor.typing");

#[inline]
fn is_printable_key(key: &str) -> bool {
    if key.is_empty() || key.chars().any(char::is_control) {
        return false;
    }
    let mut chars = key.chars();
    let _ = chars.next();
    if chars.next().is_none() {
        return true;
    }
    // Multi-scalar composed text (combining marks, ZWJ emoji, dead-key pairs): reject W3C named
    // keys which are always >= 2 ASCII alphanumeric characters (e.g. "Shift", "F12", "Dead").
    !key.bytes().all(|b| b.is_ascii_alphanumeric())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Whitespace,
    Word,
    Punctuation,
}

#[inline]
fn classify_char(ch: char) -> CharClass {
    if ch.is_whitespace() {
        CharClass::Whitespace
    } else if ch.is_alphanumeric() || ch == '_' {
        CharClass::Word
    } else {
        CharClass::Punctuation
    }
}

/// Headless code editor state wrapping [`PieceTable`] with cursor, selection, indentation,
/// smart newline, word navigation, and undo/redo.
#[derive(Debug, Clone)]
pub struct CodeEditorState {
    buffer: PieceTable,
    anchor_byte: usize,
    focus_byte: usize,
    preferred_col: Option<usize>,
    config: CodeEditorConfig,
    tab_moves_focus: bool,
    typing_burst_id: u64,
}

impl Default for CodeEditorState {
    fn default() -> Self {
        Self::new("")
    }
}

impl CodeEditorState {
    /// Creates a new editor initialized with `initial` text and [`CodeEditorConfig::default`].
    pub fn new(initial: impl Into<Arc<str>>) -> Self {
        Self::with_config(initial, CodeEditorConfig::default())
    }

    /// Creates a new editor with explicit [`CodeEditorConfig`].
    pub fn with_config(initial: impl Into<Arc<str>>, config: CodeEditorConfig) -> Self {
        Self {
            buffer: PieceTable::new(initial),
            anchor_byte: 0,
            focus_byte: 0,
            preferred_col: None,
            config: CodeEditorConfig {
                tab_width: config.tab_width.max(1),
                page_lines: config.page_lines.max(1),
                ..config
            },
            tab_moves_focus: !config.tab_inserts_indent,
            typing_burst_id: 0,
        }
    }

    #[inline]
    fn break_typing_burst(&mut self) {
        self.typing_burst_id = self.typing_burst_id.wrapping_add(1);
    }

    /// Returns `true` when `Tab` moves focus out of the editor instead of indenting (WCAG 2.1.2).
    #[inline] pub fn tab_moves_focus(&self) -> bool { !self.config.tab_inserts_indent || self.tab_moves_focus }
    /// Explicitly enables or disables Tab focus-escape mode.
    #[inline] pub fn set_tab_moves_focus(&mut self, enabled: bool) { self.tab_moves_focus = enabled; }

    /// Borrowed reference to the underlying [`PieceTable`].
    #[inline] pub fn buffer(&self) -> &PieceTable { &self.buffer }
    /// Current editor configuration.
    #[inline] pub fn config(&self) -> CodeEditorConfig { self.config }
    /// Updates read-only mode.
    #[inline] pub fn set_read_only(&mut self, read_only: bool) { self.config.read_only = read_only; }
    /// Updates page-step line count for `PageUp`/`PageDown`.
    #[inline] pub fn set_page_lines(&mut self, lines: usize) { self.config.page_lines = lines.max(1); }
    /// Total document UTF-8 byte length.
    #[inline] pub fn len_bytes(&self) -> usize { self.buffer.len_bytes() }
    /// Number of lines (`>= 1`).
    #[inline] pub fn line_count(&self) -> usize { self.buffer.line_count() }
    /// Materializes full document text.
    #[inline] pub fn text(&self) -> String { self.buffer.text() }
    /// Returns the content of 0-based `line_idx` without trailing newline.
    #[inline] pub fn line_str(&self, line_idx: usize) -> Option<Cow<'_, str>> { self.buffer.line_str(line_idx) }
    /// Current selection (`anchor_byte`, `focus_byte`).
    #[inline] pub fn selection(&self) -> CodeSelection {
        CodeSelection { anchor_byte: self.anchor_byte, focus_byte: self.focus_byte }
    }
    /// Stationary selection anchor byte offset.
    #[inline] pub fn anchor_byte(&self) -> usize { self.anchor_byte }
    /// Active caret (focus) byte offset.
    #[inline] pub fn focus_byte(&self) -> usize { self.focus_byte }
    /// Current caret `(line, char_col)` (0-based).
    #[inline] pub fn cursor_line_col(&self) -> (usize, usize) { self.buffer.byte_to_line_col(self.focus_byte) }
    /// Currently selected text (empty string when selection is collapsed).
    pub fn selected_text(&self) -> String {
        let sel = self.selection();
        if sel.is_collapsed() { String::new() } else { self.buffer.slice_str(sel.range()).into_owned() }
    }
    /// Returns `true` when undo is available.
    #[inline] pub fn can_undo(&self) -> bool { self.buffer.can_undo() }
    /// Returns `true` when redo is available.
    #[inline] pub fn can_redo(&self) -> bool { self.buffer.can_redo() }

    /// Replaces the entire buffer with `text`, resetting cursor/selection to `(0, 0)`.
    pub fn set_text(&mut self, text: impl Into<Arc<str>>) {
        self.buffer = PieceTable::new(text);
        self.anchor_byte = 0;
        self.focus_byte = 0;
        self.preferred_col = None;
        self.break_typing_burst();
    }

    /// Moves the caret to UTF-8 `byte_offset` (snapped to char boundary), optionally extending selection.
    pub fn set_cursor_byte(&mut self, byte_offset: usize, extend_selection: bool) -> bool {
        let next = self.buffer.clamp_char_boundary(byte_offset);
        let next_anchor = if extend_selection { self.anchor_byte } else { next };
        let changed = next != self.focus_byte || next_anchor != self.anchor_byte;
        self.focus_byte = next;
        self.anchor_byte = next_anchor;
        self.preferred_col = None;
        if changed { self.break_typing_burst(); }
        changed
    }

    /// Moves the caret to 0-based `(line, col)`, optionally extending selection.
    pub fn set_cursor_line_col(&mut self, line: usize, col: usize, extend_selection: bool) -> bool {
        let byte = self.buffer.line_col_to_byte(line, col);
        self.set_cursor_byte(byte, extend_selection)
    }

    /// Selects the entire document (`0..len_bytes()`).
    pub fn select_all(&mut self) -> bool {
        let end = self.buffer.len_bytes();
        let changed = self.anchor_byte != 0 || self.focus_byte != end;
        self.anchor_byte = 0;
        self.focus_byte = end;
        self.preferred_col = None;
        if changed { self.break_typing_burst(); }
        changed
    }

    /// Returns line-relative `(start_byte, end_byte)` of any active selection overlapping `line_idx`.
    pub fn line_selection_bytes(&self, line_idx: usize) -> Option<(usize, usize)> {
        let sel = self.selection();
        if sel.is_collapsed() {
            return None;
        }
        let line_start = self.buffer.line_start_byte(line_idx)?;
        let line_end = self.buffer.line_content_end_byte(line_idx)?;
        let s = sel.start_byte().max(line_start);
        let e = sel.end_byte().min(line_end);
        if s < e { Some((s - line_start, e - line_start)) } else { None }
    }

    fn prev_char_byte(&self, byte: usize) -> usize {
        if byte == 0 { return 0; }
        let (line, col) = self.buffer.byte_to_line_col(byte);
        if col > 0 {
            self.buffer.line_col_to_byte(line, col - 1)
        } else if line > 0 {
            self.buffer.line_content_end_byte(line - 1).unwrap_or(0)
        } else {
            0
        }
    }

    fn next_char_byte(&self, byte: usize) -> usize {
        let total = self.buffer.len_bytes();
        if byte >= total { return total; }
        let (line, col) = self.buffer.byte_to_line_col(byte);
        let line_len = self.buffer.line_str(line).map_or(0, |s| s.chars().count());
        if col < line_len {
            self.buffer.line_col_to_byte(line, col + 1)
        } else if line + 1 < self.buffer.line_count() {
            self.buffer.line_start_byte(line + 1).unwrap_or(total)
        } else {
            total
        }
    }

    fn word_left_byte(&self, byte: usize) -> usize {
        if byte == 0 { return 0; }
        let (line, _) = self.buffer.byte_to_line_col(byte);
        let line_start = self.buffer.line_start_byte(line).unwrap_or(0);
        if byte == line_start {
            return self.prev_char_byte(byte);
        }
        let content_end = self.buffer.line_content_end_byte(line).unwrap_or(byte);
        let prefix = self.buffer.slice_str(line_start..byte.min(content_end));
        let mut iter = prefix.char_indices().rev();
        let mut found: Option<(usize, CharClass)> = None;
        for (idx, ch) in iter.by_ref() {
            let cls = classify_char(ch);
            if cls != CharClass::Whitespace {
                found = Some((idx, cls));
                break;
            }
        }
        let Some((mut word_start, target_class)) = found else { return line_start; };
        for (idx, ch) in iter {
            if classify_char(ch) == target_class {
                word_start = idx;
            } else {
                break;
            }
        }
        line_start + word_start
    }

    fn word_right_byte(&self, byte: usize) -> usize {
        let total = self.buffer.len_bytes();
        if byte >= total { return total; }
        let (line, _) = self.buffer.byte_to_line_col(byte);
        let Some(line_end) = self.buffer.line_content_end_byte(line) else { return total; };
        if byte >= line_end {
            return self.next_char_byte(byte);
        }
        let suffix = self.buffer.slice_str(byte..line_end);
        let mut iter = suffix.char_indices();
        let mut target_class: Option<CharClass> = None;
        for (_, ch) in iter.by_ref() {
            let cls = classify_char(ch);
            if cls != CharClass::Whitespace {
                target_class = Some(cls);
                break;
            }
        }
        let Some(cls) = target_class else { return line_end; };
        for (idx, ch) in iter {
            if classify_char(ch) != cls {
                return byte + idx;
            }
        }
        line_end
    }

    /// Moves caret left by one character or word.
    pub fn move_left(&mut self, extend: bool, by_word: bool) -> bool {
        if !extend && !self.selection().is_collapsed() && !by_word {
            return self.set_cursor_byte(self.selection().start_byte(), false);
        }
        let next = if by_word { self.word_left_byte(self.focus_byte) } else { self.prev_char_byte(self.focus_byte) };
        self.set_cursor_byte(next, extend)
    }

    /// Moves caret right by one character or word.
    pub fn move_right(&mut self, extend: bool, by_word: bool) -> bool {
        if !extend && !self.selection().is_collapsed() && !by_word {
            return self.set_cursor_byte(self.selection().end_byte(), false);
        }
        let next = if by_word { self.word_right_byte(self.focus_byte) } else { self.next_char_byte(self.focus_byte) };
        self.set_cursor_byte(next, extend)
    }

    fn move_vertical(&mut self, lines: usize, up: bool, extend: bool) -> bool {
        let (cur_line, cur_col) = self.cursor_line_col();
        let pref = self.preferred_col.unwrap_or(cur_col);
        let max_line = self.buffer.line_count().saturating_sub(1);
        let next_line = if up {
            cur_line.saturating_sub(lines)
        } else {
            cur_line.saturating_add(lines).min(max_line)
        };
        let next_byte = self.buffer.line_col_to_byte(next_line, pref);
        let next_anchor = if extend { self.anchor_byte } else { next_byte };
        let changed = next_byte != self.focus_byte || next_anchor != self.anchor_byte;
        self.focus_byte = next_byte;
        self.anchor_byte = next_anchor;
        self.preferred_col = Some(pref);
        if changed { self.break_typing_burst(); }
        changed
    }

    /// Moves caret up one line, preserving preferred column.
    pub fn move_up(&mut self, extend: bool) -> bool { self.move_vertical(1, true, extend) }
    /// Moves caret down one line, preserving preferred column.
    pub fn move_down(&mut self, extend: bool) -> bool { self.move_vertical(1, false, extend) }
    /// Moves caret up one page (`config.page_lines`).
    pub fn move_page_up(&mut self, extend: bool) -> bool { self.move_vertical(self.config.page_lines, true, extend) }
    /// Moves caret down one page (`config.page_lines`).
    pub fn move_page_down(&mut self, extend: bool) -> bool { self.move_vertical(self.config.page_lines, false, extend) }

    /// Moves caret to the start of the current line (or document start when `doc == true`).
    pub fn move_home(&mut self, extend: bool, doc: bool) -> bool {
        let target = if doc {
            0
        } else {
            let (line, _) = self.cursor_line_col();
            self.buffer.line_start_byte(line).unwrap_or(0)
        };
        self.set_cursor_byte(target, extend)
    }

    /// Moves caret to the end of the current line (or document end when `doc == true`).
    pub fn move_end(&mut self, extend: bool, doc: bool) -> bool {
        let target = if doc {
            self.buffer.len_bytes()
        } else {
            let (line, _) = self.cursor_line_col();
            self.buffer.line_content_end_byte(line).unwrap_or_else(|| self.buffer.len_bytes())
        };
        self.set_cursor_byte(target, extend)
    }

    /// Inserts `text` at the caret (replacing any active selection in one atomic undo step).
    pub fn insert_text(&mut self, text: &str) -> bool {
        if self.config.read_only || (text.is_empty() && self.selection().is_collapsed()) {
            return false;
        }
        self.break_typing_burst();
        let before = self.selection();
        let start = self.buffer.replace_range_with_selection(before.range(), text, before);
        let next = start + text.len();
        self.anchor_byte = next;
        self.focus_byte = next;
        self.preferred_col = None;
        true
    }

    /// Inserts typed `text` using burst-coalesced undo grouping (`now_ms`) when the selection is
    /// collapsed; falls back to an atomic replace when replacing a selection.
    pub fn insert_text_coalesced(&mut self, text: &str, now_ms: u64) -> bool {
        if self.config.read_only || (text.is_empty() && self.selection().is_collapsed()) {
            return false;
        }
        let before = self.selection();
        if !before.is_collapsed() {
            return self.insert_text(text);
        }
        let group_key = TYPING_COALESCE_BASE.wrapping_add(self.typing_burst_id);
        let start = self.buffer.insert_coalesced_with_selection(
            before.focus_byte,
            text,
            group_key,
            now_ms,
            before,
        );
        let next = start + text.len();
        self.anchor_byte = next;
        self.focus_byte = next;
        self.preferred_col = None;
        true
    }

    /// Inserts a newline, automatically copying leading spaces/tabs from the current line when
    /// `config.auto_indent` is enabled.
    pub fn insert_newline(&mut self) -> bool {
        if self.config.read_only { return false; }
        let sel = self.selection();
        let mut insert_buf = String::from("\n");
        if self.config.auto_indent {
            let (line, _) = self.buffer.byte_to_line_col(sel.start_byte());
            if let Some(line_start) = self.buffer.line_start_byte(line) {
                for ch in self.buffer.slice_str(line_start..sel.start_byte()).chars() {
                    if ch == ' ' || ch == '\t' { insert_buf.push(ch); } else { break; }
                }
            }
        }
        self.insert_text(&insert_buf)
    }

    /// Deletes the active selection or the character/word immediately before the caret.
    pub fn backspace(&mut self, by_word: bool) -> bool {
        if self.config.read_only { return false; }
        let before = self.selection();
        let range = if !before.is_collapsed() {
            before.range()
        } else if before.focus_byte == 0 {
            return false;
        } else {
            let del_start = if by_word { self.word_left_byte(before.focus_byte) } else { self.prev_char_byte(before.focus_byte) };
            del_start..before.focus_byte
        };
        let after = CodeSelection::caret(range.start);
        if self.buffer.delete_with_selection(range, before, after) {
            self.anchor_byte = after.anchor_byte;
            self.focus_byte = after.focus_byte;
            self.preferred_col = None;
            self.break_typing_burst();
            true
        } else {
            false
        }
    }

    /// Deletes the active selection or the character/word immediately after the caret.
    pub fn delete_forward(&mut self, by_word: bool) -> bool {
        if self.config.read_only { return false; }
        let before = self.selection();
        let range = if !before.is_collapsed() {
            before.range()
        } else if before.focus_byte >= self.buffer.len_bytes() {
            return false;
        } else {
            let del_end = if by_word { self.word_right_byte(before.focus_byte) } else { self.next_char_byte(before.focus_byte) };
            before.focus_byte..del_end
        };
        let after = CodeSelection::caret(range.start);
        if self.buffer.delete_with_selection(range, before, after) {
            self.anchor_byte = after.anchor_byte;
            self.focus_byte = after.focus_byte;
            self.preferred_col = None;
            self.break_typing_burst();
            true
        } else {
            false
        }
    }

    fn indent_unit(&self) -> String {
        if self.config.use_spaces { " ".repeat(self.config.tab_width) } else { "\t".to_owned() }
    }

    /// Indents the caret or every line touched by a non-collapsed selection (`Tab`).
    pub fn indent(&mut self) -> bool {
        if self.config.read_only { return false; }
        let unit = self.indent_unit();
        let before = self.selection();
        if before.is_collapsed() {
            return self.insert_text(&unit);
        }
        self.break_typing_burst();
        let (start_line, _) = self.buffer.byte_to_line_col(before.start_byte());
        let (mut end_line, end_col) = self.buffer.byte_to_line_col(before.end_byte());
        if end_line > start_line && end_col == 0 { end_line -= 1; }
        self.buffer.begin_transaction_with_selection(before);
        let (mut add_anchor, mut add_focus) = (0usize, 0usize);
        for line in (start_line..=end_line).rev() {
            if let Some(ls) = self.buffer.line_start_byte(line) {
                self.buffer.insert(ls, &unit);
                if ls <= self.anchor_byte { add_anchor += unit.len(); }
                if ls <= self.focus_byte { add_focus += unit.len(); }
            }
        }
        self.anchor_byte = self.buffer.clamp_char_boundary(self.anchor_byte + add_anchor);
        self.focus_byte = self.buffer.clamp_char_boundary(self.focus_byte + add_focus);
        let after = self.selection();
        self.buffer.commit_transaction_with_selection(after);
        self.preferred_col = None;
        true
    }

    /// Outdents the current line or every line touched by the selection (`Shift+Tab`).
    pub fn outdent(&mut self) -> bool {
        if self.config.read_only { return false; }
        let before = self.selection();
        let (start_line, _) = self.buffer.byte_to_line_col(before.start_byte());
        let (mut end_line, end_col) = self.buffer.byte_to_line_col(before.end_byte());
        if !before.is_collapsed() && end_line > start_line && end_col == 0 { end_line -= 1; }
        let mut removals: Vec<(usize, usize)> = Vec::new();
        for line in start_line..=end_line {
            let Some(ls) = self.buffer.line_start_byte(line) else { continue };
            let Some(text) = self.buffer.line_str(line) else { continue };
            let remove_bytes = if text.starts_with('\t') {
                1
            } else {
                text.bytes().take(self.config.tab_width).take_while(|&b| b == b' ').count()
            };
            if remove_bytes > 0 { removals.push((ls, remove_bytes)); }
        }
        if removals.is_empty() { return false; }
        self.break_typing_burst();
        self.buffer.begin_transaction_with_selection(before);
        let (mut new_anchor, mut new_focus) = (self.anchor_byte, self.focus_byte);
        for &(ls, count) in removals.iter().rev() {
            self.buffer.delete(ls..ls + count);
            if new_anchor > ls { new_anchor -= count.min(new_anchor - ls); }
            if new_focus > ls { new_focus -= count.min(new_focus - ls); }
        }
        self.anchor_byte = self.buffer.clamp_char_boundary(new_anchor);
        self.focus_byte = self.buffer.clamp_char_boundary(new_focus);
        let after = self.selection();
        self.buffer.commit_transaction_with_selection(after);
        self.preferred_col = None;
        true
    }

    /// Undoes the last edit step, restoring exact caret/selection state from history.
    pub fn undo(&mut self) -> bool {
        if self.config.read_only || !self.buffer.undo() { return false; }
        let sel = self.buffer.current_selection();
        self.anchor_byte = self.buffer.clamp_char_boundary(sel.anchor_byte);
        self.focus_byte = self.buffer.clamp_char_boundary(sel.focus_byte);
        self.preferred_col = None;
        self.break_typing_burst();
        true
    }

    /// Redoes the last undone edit step, restoring exact caret/selection state from history.
    pub fn redo(&mut self) -> bool {
        if self.config.read_only || !self.buffer.redo() { return false; }
        let sel = self.buffer.current_selection();
        self.anchor_byte = self.buffer.clamp_char_boundary(sel.anchor_byte);
        self.focus_byte = self.buffer.clamp_char_boundary(sel.focus_byte);
        self.preferred_col = None;
        self.break_typing_burst();
        true
    }

    /// Returns `true` when `key` with the given modifiers belongs to the editor even at document
    /// boundaries (used by [`super::CodeEditor`] to stop propagation on boundary keys without
    /// trapping `Tab` in focus-escape mode or hijacking `Ctrl+Tab`/`Alt+Tab`).
    pub fn should_consume_key(&self, key: &str, _shift: bool, ctrl: bool, alt: bool, meta: bool) -> bool {
        match key {
            "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown"
            | "PageUp" | "PageDown" | "Home" | "End"
            | "Backspace" | "Delete" => !meta,
            "Tab" => !ctrl && !alt && !meta && !self.config.read_only && !self.tab_moves_focus(),
            "Enter" => !ctrl && !alt && !meta && !self.config.read_only,
            _ => false,
        }
    }

    /// Processes a W3C keyboard event (`KeyDown`) using the monotonic clock for typing coalescing.
    pub fn handle_key(&mut self, key: &str, shift: bool, ctrl: bool, alt: bool, meta: bool) -> CodeEditorAction {
        self.handle_key_at(key, shift, ctrl, alt, meta, monotonic_now_ms().max(0.0) as u64)
    }

    /// Processes a W3C keyboard event (`KeyDown`) with an explicit monotonic millisecond timestamp
    /// for deterministic typing-burst undo coalescing.
    pub fn handle_key_at(
        &mut self,
        key: &str,
        shift: bool,
        ctrl: bool,
        alt: bool,
        meta: bool,
        now_ms: u64,
    ) -> CodeEditorAction {
        if let Some(undo_action) = match_undo_redo_key(key, meta, ctrl, shift, alt, false) {
            let ok = match undo_action {
                UndoRedoKeyAction::Undo => self.undo(),
                UndoRedoKeyAction::Redo => self.redo(),
            };
            return if ok { CodeEditorAction::ContentChanged } else { CodeEditorAction::None };
        }
        let primary = ctrl || meta;
        if primary && !alt && matches!(key, "a" | "A") {
            return if self.select_all() { CodeEditorAction::SelectionChanged } else { CodeEditorAction::None };
        }
        // WCAG 2.1.2 keyboard focus escape: Ctrl+M toggles Tab focus movement; Escape arms it.
        if ctrl && !alt && !meta && !shift && matches!(key, "m" | "M") {
            self.tab_moves_focus = !self.tab_moves_focus;
            return CodeEditorAction::TabFocusModeToggled;
        }
        if key == "Escape" && !ctrl && !alt && !meta {
            if self.config.tab_inserts_indent && !self.tab_moves_focus {
                self.tab_moves_focus = true;
                return CodeEditorAction::TabFocusModeToggled;
            }
            return CodeEditorAction::None;
        }
        let nav = |changed: bool, ext: bool| {
            if !changed { CodeEditorAction::None } else if ext { CodeEditorAction::SelectionChanged } else { CodeEditorAction::CursorMoved }
        };
        match key {
            "ArrowLeft" => nav(self.move_left(shift, alt || ctrl), shift),
            "ArrowRight" => nav(self.move_right(shift, alt || ctrl), shift),
            "ArrowUp" => nav(self.move_up(shift), shift),
            "ArrowDown" => nav(self.move_down(shift), shift),
            "PageUp" => nav(self.move_page_up(shift), shift),
            "PageDown" => nav(self.move_page_down(shift), shift),
            "Home" => nav(self.move_home(shift, primary), shift),
            "End" => nav(self.move_end(shift, primary), shift),
            "Tab" if !ctrl && !alt && !meta => {
                if self.tab_moves_focus() || self.config.read_only {
                    CodeEditorAction::None
                } else if if shift { self.outdent() } else { self.indent() } {
                    CodeEditorAction::ContentChanged
                } else {
                    CodeEditorAction::None
                }
            }
            "Enter" if !ctrl && !alt && !meta => {
                if self.insert_newline() { CodeEditorAction::ContentChanged } else { CodeEditorAction::None }
            }
            "Backspace" => if self.backspace(alt || ctrl) { CodeEditorAction::ContentChanged } else { CodeEditorAction::None },
            "Delete" => if self.delete_forward(alt || ctrl) { CodeEditorAction::ContentChanged } else { CodeEditorAction::None },
            _ if !ctrl && !meta && is_printable_key(key) => {
                if self.insert_text_coalesced(key, now_ms) {
                    CodeEditorAction::ContentChanged
                } else {
                    CodeEditorAction::None
                }
            }
            _ => CodeEditorAction::None,
        }
    }
}
