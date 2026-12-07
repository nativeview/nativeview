//! Headless [`CodeEditorState`] wrapping [`PieceTable`] with cursor, selection, indentation,
//! smart newline, word navigation, and undo/redo.

use std::borrow::Cow;
use std::sync::Arc;

use super::piece_table::PieceTable;
use super::tokens::{CodeEditorAction, CodeEditorConfig, CodeSelection};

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
        }
    }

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
    }

    /// Moves the caret to UTF-8 `byte_offset` (snapped to char boundary), optionally extending selection.
    pub fn set_cursor_byte(&mut self, byte_offset: usize, extend_selection: bool) -> bool {
        let next = self.buffer.clamp_char_boundary(byte_offset);
        let next_anchor = if extend_selection { self.anchor_byte } else { next };
        let changed = next != self.focus_byte || next_anchor != self.anchor_byte;
        self.focus_byte = next;
        self.anchor_byte = next_anchor;
        self.preferred_col = None;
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
        changed
    }

    /// Returns line-relative `(start_byte, end_byte)` of any active selection overlapping `line_idx`.
    pub fn line_selection_bytes(&self, line_idx: usize) -> Option<(usize, usize)> {
        let sel = self.selection();
        if sel.is_collapsed() {
            return None;
        }
        let (line_start, line_end) = self.buffer.line_byte_range(line_idx)?;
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
            self.buffer.line_byte_range(line - 1).map_or(0, |(_, e)| e)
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
        let prefix = self.buffer.slice_str(line_start..byte);
        let chars: Vec<(usize, char)> = prefix.char_indices().collect();
        let mut idx = chars.len();
        while idx > 0 && classify_char(chars[idx - 1].1) == CharClass::Whitespace { idx -= 1; }
        if idx == 0 { return line_start; }
        let target_class = classify_char(chars[idx - 1].1);
        while idx > 0 && classify_char(chars[idx - 1].1) == target_class { idx -= 1; }
        line_start + chars[idx].0
    }

    fn word_right_byte(&self, byte: usize) -> usize {
        let total = self.buffer.len_bytes();
        if byte >= total { return total; }
        let (line, _) = self.buffer.byte_to_line_col(byte);
        let Some((_, line_end)) = self.buffer.line_byte_range(line) else { return total; };
        if byte >= line_end {
            return self.next_char_byte(byte);
        }
        let suffix = self.buffer.slice_str(byte..line_end);
        let chars: Vec<(usize, char)> = suffix.char_indices().collect();
        let mut idx = 0usize;
        while idx < chars.len() && classify_char(chars[idx].1) == CharClass::Whitespace { idx += 1; }
        if idx >= chars.len() { return line_end; }
        let target_class = classify_char(chars[idx].1);
        while idx < chars.len() && classify_char(chars[idx].1) == target_class { idx += 1; }
        if idx < chars.len() { byte + chars[idx].0 } else { line_end }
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

    fn move_vertical(&mut self, delta_lines: isize, extend: bool) -> bool {
        let (cur_line, cur_col) = self.cursor_line_col();
        let pref = self.preferred_col.unwrap_or(cur_col);
        let max_line = self.buffer.line_count().saturating_sub(1);
        let next_line = if delta_lines < 0 {
            cur_line.saturating_sub(delta_lines.unsigned_abs())
        } else {
            cur_line.saturating_add(delta_lines as usize).min(max_line)
        };
        let next_byte = self.buffer.line_col_to_byte(next_line, pref);
        let next_anchor = if extend { self.anchor_byte } else { next_byte };
        let changed = next_byte != self.focus_byte || next_anchor != self.anchor_byte;
        self.focus_byte = next_byte;
        self.anchor_byte = next_anchor;
        self.preferred_col = Some(pref);
        changed
    }

    /// Moves caret up one line, preserving preferred column.
    pub fn move_up(&mut self, extend: bool) -> bool { self.move_vertical(-1, extend) }
    /// Moves caret down one line, preserving preferred column.
    pub fn move_down(&mut self, extend: bool) -> bool { self.move_vertical(1, extend) }
    /// Moves caret up one page (`config.page_lines`).
    pub fn move_page_up(&mut self, extend: bool) -> bool { self.move_vertical(-(self.config.page_lines as isize), extend) }
    /// Moves caret down one page (`config.page_lines`).
    pub fn move_page_down(&mut self, extend: bool) -> bool { self.move_vertical(self.config.page_lines as isize, extend) }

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
            self.buffer.line_byte_range(line).map_or(self.buffer.len_bytes(), |(_, e)| e)
        };
        self.set_cursor_byte(target, extend)
    }

    /// Inserts `text` at the caret (replacing any active selection in one atomic undo step).
    pub fn insert_text(&mut self, text: &str) -> bool {
        if self.config.read_only || (text.is_empty() && self.selection().is_collapsed()) {
            return false;
        }
        let sel = self.selection();
        let start = self.buffer.replace_range(sel.range(), text);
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
        let sel = self.selection();
        let range = if !sel.is_collapsed() {
            sel.range()
        } else if sel.focus_byte == 0 {
            return false;
        } else {
            let del_start = if by_word { self.word_left_byte(sel.focus_byte) } else { self.prev_char_byte(sel.focus_byte) };
            del_start..sel.focus_byte
        };
        if self.buffer.delete(range.clone()) {
            self.anchor_byte = range.start;
            self.focus_byte = range.start;
            self.preferred_col = None;
            true
        } else {
            false
        }
    }

    /// Deletes the active selection or the character/word immediately after the caret.
    pub fn delete_forward(&mut self, by_word: bool) -> bool {
        if self.config.read_only { return false; }
        let sel = self.selection();
        let range = if !sel.is_collapsed() {
            sel.range()
        } else if sel.focus_byte >= self.buffer.len_bytes() {
            return false;
        } else {
            let del_end = if by_word { self.word_right_byte(sel.focus_byte) } else { self.next_char_byte(sel.focus_byte) };
            sel.focus_byte..del_end
        };
        if self.buffer.delete(range.clone()) {
            self.anchor_byte = range.start;
            self.focus_byte = range.start;
            self.preferred_col = None;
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
        let sel = self.selection();
        if sel.is_collapsed() {
            return self.insert_text(&unit);
        }
        let (start_line, _) = self.buffer.byte_to_line_col(sel.start_byte());
        let (mut end_line, end_col) = self.buffer.byte_to_line_col(sel.end_byte());
        if end_line > start_line && end_col == 0 { end_line -= 1; }
        self.buffer.begin_transaction();
        let (mut add_anchor, mut add_focus) = (0usize, 0usize);
        for line in (start_line..=end_line).rev() {
            if let Some(ls) = self.buffer.line_start_byte(line) {
                self.buffer.insert(ls, &unit);
                if ls <= self.anchor_byte { add_anchor += unit.len(); }
                if ls <= self.focus_byte { add_focus += unit.len(); }
            }
        }
        self.buffer.commit_transaction();
        self.anchor_byte = self.buffer.clamp_char_boundary(self.anchor_byte + add_anchor);
        self.focus_byte = self.buffer.clamp_char_boundary(self.focus_byte + add_focus);
        self.preferred_col = None;
        true
    }

    /// Outdents the current line or every line touched by the selection (`Shift+Tab`).
    pub fn outdent(&mut self) -> bool {
        if self.config.read_only { return false; }
        let sel = self.selection();
        let (start_line, _) = self.buffer.byte_to_line_col(sel.start_byte());
        let (mut end_line, end_col) = self.buffer.byte_to_line_col(sel.end_byte());
        if !sel.is_collapsed() && end_line > start_line && end_col == 0 { end_line -= 1; }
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
        self.buffer.begin_transaction();
        let (mut new_anchor, mut new_focus) = (self.anchor_byte, self.focus_byte);
        for &(ls, count) in removals.iter().rev() {
            self.buffer.delete(ls..ls + count);
            if new_anchor > ls { new_anchor -= count.min(new_anchor - ls); }
            if new_focus > ls { new_focus -= count.min(new_focus - ls); }
        }
        self.buffer.commit_transaction();
        self.anchor_byte = self.buffer.clamp_char_boundary(new_anchor);
        self.focus_byte = self.buffer.clamp_char_boundary(new_focus);
        self.preferred_col = None;
        true
    }

    /// Undoes the last edit step, clamping caret/selection cleanly into valid document bounds.
    pub fn undo(&mut self) -> bool {
        if self.config.read_only || !self.buffer.undo() { return false; }
        let clamped = self.buffer.clamp_char_boundary(self.focus_byte);
        self.anchor_byte = clamped;
        self.focus_byte = clamped;
        self.preferred_col = None;
        true
    }

    /// Redoes the last undone edit step, clamping caret/selection cleanly into valid document bounds.
    pub fn redo(&mut self) -> bool {
        if self.config.read_only || !self.buffer.redo() { return false; }
        let clamped = self.buffer.clamp_char_boundary(self.focus_byte);
        self.anchor_byte = clamped;
        self.focus_byte = clamped;
        self.preferred_col = None;
        true
    }

    /// Processes a W3C keyboard event (`KeyDown`), returning the resulting [`CodeEditorAction`].
    pub fn handle_key(
        &mut self,
        key: &str,
        shift: bool,
        ctrl: bool,
        alt: bool,
        meta: bool,
    ) -> CodeEditorAction {
        let primary = ctrl || meta;
        if primary && !alt {
            match key {
                "a" | "A" => return if self.select_all() { CodeEditorAction::SelectionChanged } else { CodeEditorAction::None },
                "z" | "Z" => {
                    let ok = if shift { self.redo() } else { self.undo() };
                    return if ok { CodeEditorAction::ContentChanged } else { CodeEditorAction::None };
                }
                "y" | "Y" if ctrl && !shift => {
                    return if self.redo() { CodeEditorAction::ContentChanged } else { CodeEditorAction::None };
                }
                _ => {}
            }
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
            "Tab" => if if shift { self.outdent() } else { self.indent() } { CodeEditorAction::ContentChanged } else { CodeEditorAction::None },
            "Enter" => if self.insert_newline() { CodeEditorAction::ContentChanged } else { CodeEditorAction::None },
            "Backspace" => if self.backspace(alt || ctrl) { CodeEditorAction::ContentChanged } else { CodeEditorAction::None },
            "Delete" => if self.delete_forward(alt || ctrl) { CodeEditorAction::ContentChanged } else { CodeEditorAction::None },
            _ if !ctrl && !meta && !alt => {
                let mut chars = key.chars();
                if let (Some(ch), None) = (chars.next(), chars.next())
                    && !ch.is_control()
                    && self.insert_text(key)
                {
                    CodeEditorAction::ContentChanged
                } else {
                    CodeEditorAction::None
                }
            }
            _ => CodeEditorAction::None,
        }
    }
}
