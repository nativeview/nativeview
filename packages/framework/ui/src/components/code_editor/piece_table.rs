//! Classic immutable-original + append-only-add-buffer [`PieceTable`] text buffer with
//! precomputed newline offset indices, UTF-8 boundary snapping, adjacent typing coalescing,
//! and bounded transactional undo/redo backed by [`UndoRedoStack`].
//!
//! Designed for 100,000+ line documents:
//! - Single-character edits split at most one piece and copy zero bytes of the original file.
//! - Consecutive typing at the end of an `Add` piece coalesces in place without growing piece count.
//! - `line_count()` is O(1); `line_start_byte()` and `line_str()` avoid O(file_len) scans and
//!   borrow directly (`Cow::Borrowed`, zero heap allocations) whenever a line lies inside one piece.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use crate::undo_redo::{UndoRedoStack, DEFAULT_COALESCE_WINDOW_MS, DEFAULT_UNDO_MAX_DEPTH};

use super::tokens::{ceil_char_boundary, floor_char_boundary, CodeSelection};

/// Source buffer referenced by a [`Piece`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BufferSource {
    Original,
    Add,
}

/// Contiguous UTF-8 slice within either the immutable `original` buffer or append-only `add` buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Piece {
    source: BufferSource,
    start: usize,
    len: usize,
    /// Index in the source buffer's sorted newline offset table of the first `\n` at or after `start`.
    first_nl: usize,
    /// Number of `\n` bytes inside `[start, start + len)`.
    nl_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PieceSnapshot {
    pieces: Vec<Piece>,
    total_bytes: usize,
    total_newlines: usize,
}

#[inline]
fn collect_newlines(text: &str, base_offset: usize, out: &mut Vec<usize>) {
    for (idx, &b) in text.as_bytes().iter().enumerate() {
        if b == b'\n' {
            out.push(base_offset + idx);
        }
    }
}

/// UTF-8-safe piece-table text buffer with fast line lookup, typing coalescing, and undo/redo.
#[derive(Debug, Clone)]
pub struct PieceTable {
    original: Arc<str>,
    original_newlines: Arc<[usize]>,
    add: String,
    add_newlines: Vec<usize>,
    pieces: Vec<Piece>,
    total_bytes: usize,
    total_newlines: usize,
    history: UndoRedoStack<(PieceSnapshot, CodeSelection)>,
}

impl Default for PieceTable {
    fn default() -> Self {
        Self::new("")
    }
}

impl PieceTable {
    /// Creates a new [`PieceTable`] seeded with immutable `original` text and default undo depth.
    pub fn new(original: impl Into<Arc<str>>) -> Self {
        Self::with_undo_config(original, DEFAULT_UNDO_MAX_DEPTH, DEFAULT_COALESCE_WINDOW_MS)
    }

    /// Creates a [`PieceTable`] with explicit bounded undo `max_depth` and `coalesce_window_ms`.
    pub fn with_undo_config(
        original: impl Into<Arc<str>>,
        max_depth: usize,
        coalesce_window_ms: u64,
    ) -> Self {
        let original: Arc<str> = original.into();
        let mut orig_nls = Vec::new();
        collect_newlines(&original, 0, &mut orig_nls);
        let total_bytes = original.len();
        let total_newlines = orig_nls.len();
        let mut pieces = Vec::new();
        if total_bytes > 0 {
            pieces.push(Piece {
                source: BufferSource::Original,
                start: 0,
                len: total_bytes,
                first_nl: 0,
                nl_count: total_newlines,
            });
        }
        let initial_snapshot = PieceSnapshot {
            pieces: pieces.clone(),
            total_bytes,
            total_newlines,
        };
        Self {
            original,
            original_newlines: Arc::from(orig_nls),
            add: String::new(),
            add_newlines: Vec::new(),
            pieces,
            total_bytes,
            total_newlines,
            history: UndoRedoStack::with_config(
                (initial_snapshot, CodeSelection::default()),
                max_depth,
                coalesce_window_ms,
            ),
        }
    }

    /// Total UTF-8 byte length of the current document.
    #[inline] pub fn len_bytes(&self) -> usize { self.total_bytes }
    /// Returns `true` when the document contains zero bytes.
    #[inline] pub fn is_empty(&self) -> bool { self.total_bytes == 0 }
    /// Number of logical lines (`>= 1`; an empty buffer has 1 empty line).
    #[inline] pub fn line_count(&self) -> usize { self.total_newlines + 1 }
    /// Number of internal piece slices currently active.
    #[inline] pub fn piece_count(&self) -> usize { self.pieces.len() }
    /// Returns `true` if [`Self::undo`] can step backward.
    #[inline] pub fn can_undo(&self) -> bool { self.history.can_undo() }
    /// Returns `true` if [`Self::redo`] can step forward.
    #[inline] pub fn can_redo(&self) -> bool { self.history.can_redo() }
    /// Returns the [`CodeSelection`] associated with the current history snapshot.
    #[inline] pub fn current_selection(&self) -> CodeSelection { self.history.current().1 }
    /// Ends the current typing burst: the next coalesced insert is a step of its own.
    pub fn end_burst(&mut self) { self.history.end_burst(); }
    /// Starts an undo transaction collapsing subsequent edits into one atomic undo step.
    pub fn begin_transaction(&mut self) { self.history.begin_transaction(); }
    /// Starts an undo transaction recording `before_sel` on the pre-transaction history entry.
    pub(super) fn begin_transaction_with_selection(&mut self, before_sel: CodeSelection) {
        if !self.history.in_transaction() { self.history.current_mut().1 = before_sel; }
        self.history.begin_transaction();
    }
    /// Commits the active undo transaction.
    pub fn commit_transaction(&mut self) -> bool { self.history.commit_transaction() }
    /// Commits the active undo transaction with `after_sel` recorded on the committed entry.
    pub(super) fn commit_transaction_with_selection(&mut self, after_sel: CodeSelection) -> bool {
        if self.history.in_transaction() { self.history.current_mut().1 = after_sel; }
        self.history.commit_transaction()
    }
    /// Aborts the active undo transaction and restores the state captured when it began.
    pub fn abort_transaction(&mut self) -> bool {
        if self.history.abort_transaction() { self.restore_current_snapshot(); true } else { false }
    }

    /// Materializes the entire document into a newly allocated [`String`].
    pub fn text(&self) -> String {
        let mut out = String::with_capacity(self.total_bytes);
        for piece in &self.pieces {
            out.push_str(self.piece_str(*piece));
        }
        out
    }

    #[inline] fn buffer_str(&self, source: BufferSource) -> &str {
        match source { BufferSource::Original => &self.original, BufferSource::Add => &self.add }
    }

    #[inline] fn buffer_newlines(&self, source: BufferSource) -> &[usize] {
        match source { BufferSource::Original => &self.original_newlines, BufferSource::Add => &self.add_newlines }
    }

    #[inline] fn piece_str(&self, piece: Piece) -> &str {
        &self.buffer_str(piece.source)[piece.start..piece.start + piece.len]
    }

    fn split_piece(&self, piece: Piece, rel: usize) -> (Piece, Piece) {
        debug_assert!(rel > 0 && rel < piece.len);
        let nls = self.buffer_newlines(piece.source);
        let slice_nls = &nls[piece.first_nl..piece.first_nl + piece.nl_count];
        let split_pos = piece.start + rel;
        let left_nl_count = slice_nls.partition_point(|&nl| nl < split_pos);
        let (left, right) = (
            Piece { source: piece.source, start: piece.start, len: rel, first_nl: piece.first_nl, nl_count: left_nl_count },
            Piece { source: piece.source, start: split_pos, len: piece.len - rel, first_nl: piece.first_nl + left_nl_count, nl_count: piece.nl_count - left_nl_count },
        );
        (left, right)
    }

    fn snap_offset(&self, byte_offset: usize, ceil: bool) -> usize {
        let clamped = byte_offset.min(self.total_bytes);
        if clamped == 0 || clamped == self.total_bytes {
            return clamped;
        }
        let mut acc = 0usize;
        for &piece in &self.pieces {
            let next = acc + piece.len;
            if clamped < next {
                let rel = clamped - acc;
                let s = self.piece_str(piece);
                return acc + if ceil { ceil_char_boundary(s, rel) } else { floor_char_boundary(s, rel) };
            }
            if clamped == next {
                return clamped;
            }
            acc = next;
        }
        self.total_bytes
    }

    #[inline] fn snap_offset_floor(&self, byte_offset: usize) -> usize { self.snap_offset(byte_offset, false) }
    #[inline] fn snap_offset_ceil(&self, byte_offset: usize) -> usize { self.snap_offset(byte_offset, true) }

    /// Snaps `byte_offset` downward to a valid UTF-8 character boundary within `0..=len_bytes()`.
    #[inline]
    pub fn clamp_char_boundary(&self, byte_offset: usize) -> usize {
        self.snap_offset_floor(byte_offset)
    }

    /// Returns the starting byte offset of 0-based `line_idx`, or `None` if out of bounds.
    pub fn line_start_byte(&self, line_idx: usize) -> Option<usize> {
        if line_idx == 0 {
            return Some(0);
        }
        if line_idx > self.total_newlines {
            return None;
        }
        let target_nl = line_idx - 1;
        let mut acc_bytes = 0usize;
        let mut acc_nls = 0usize;
        for &piece in &self.pieces {
            if target_nl < acc_nls + piece.nl_count {
                let local_nl = target_nl - acc_nls;
                let nl_buf_pos = self.buffer_newlines(piece.source)[piece.first_nl + local_nl];
                return Some(acc_bytes + (nl_buf_pos - piece.start) + 1);
            }
            acc_bytes += piece.len;
            acc_nls += piece.nl_count;
        }
        None
    }

    fn byte_at(&self, byte_offset: usize) -> Option<u8> {
        if byte_offset >= self.total_bytes { return None; }
        let mut acc = 0usize;
        for &piece in &self.pieces {
            let p_end = acc + piece.len;
            if byte_offset < p_end {
                return Some(self.buffer_str(piece.source).as_bytes()[piece.start + (byte_offset - acc)]);
            }
            acc = p_end;
        }
        None
    }

    /// Returns `(start_byte, end_byte)` for 0-based `line_idx` excluding any trailing `\n`.
    pub fn line_byte_range(&self, line_idx: usize) -> Option<(usize, usize)> {
        let start = self.line_start_byte(line_idx)?;
        let end = if line_idx < self.total_newlines {
            self.line_start_byte(line_idx + 1)?.saturating_sub(1)
        } else {
            self.total_bytes
        };
        Some((start, end))
    }

    /// Returns the exclusive end byte offset of 0-based `line_idx`'s visible content, excluding
    /// any `\n` and (on non-final lines) any `\r` immediately preceding `\n`.
    pub fn line_content_end_byte(&self, line_idx: usize) -> Option<usize> {
        let (start, end) = self.line_byte_range(line_idx)?;
        if line_idx < self.total_newlines && end > start && self.byte_at(end - 1) == Some(b'\r') {
            Some(end - 1)
        } else {
            Some(end)
        }
    }

    /// Returns the UTF-8 slice covering `range`, borrowing directly without allocation whenever
    /// the range falls within a single piece.
    pub fn slice_str(&self, range: Range<usize>) -> Cow<'_, str> {
        let start = self.snap_offset_floor(range.start);
        let end = self.snap_offset_floor(range.end).max(start);
        if start >= end {
            return Cow::Borrowed("");
        }
        let mut acc = 0usize;
        let mut owned: Option<String> = None;
        for &piece in &self.pieces {
            let p_end = acc + piece.len;
            if p_end <= start {
                acc = p_end;
                continue;
            }
            if acc >= end {
                break;
            }
            let local_start = start.saturating_sub(acc);
            let local_end = (end - acc).min(piece.len);
            let chunk = &self.piece_str(piece)[local_start..local_end];
            if owned.is_none() && end <= p_end {
                return Cow::Borrowed(chunk);
            }
            let buf = owned.get_or_insert_with(|| String::with_capacity(end - start));
            buf.push_str(chunk);
            acc = p_end;
        }
        match owned {
            Some(s) => Cow::Owned(s),
            None => Cow::Borrowed(""),
        }
    }

    /// Returns the content of 0-based `line_idx` without trailing `\n` or `\r\n`.
    ///
    /// Borrows directly (`Cow::Borrowed`, zero allocation) when the line resides in one piece.
    pub fn line_str(&self, line_idx: usize) -> Option<Cow<'_, str>> {
        let start = self.line_start_byte(line_idx)?;
        let end = self.line_content_end_byte(line_idx)?;
        Some(self.slice_str(start..end))
    }

    /// Converts a document byte offset into 0-based `(line, char_col)`.
    pub fn byte_to_line_col(&self, byte_offset: usize) -> (usize, usize) {
        let byte = self.snap_offset_floor(byte_offset);
        if byte == 0 || self.pieces.is_empty() {
            return (0, 0);
        }
        let mut acc_bytes = 0usize;
        let mut acc_nls = 0usize;
        let mut line = self.total_newlines;
        for &piece in &self.pieces {
            let p_end = acc_bytes + piece.len;
            if byte <= p_end {
                let rel = byte - acc_bytes;
                let nls = self.buffer_newlines(piece.source);
                let slice_nls = &nls[piece.first_nl..piece.first_nl + piece.nl_count];
                let local_nls = slice_nls.partition_point(|&nl| nl < piece.start + rel);
                line = acc_nls + local_nls;
                break;
            }
            acc_bytes = p_end;
            acc_nls += piece.nl_count;
        }
        let line_start = self.line_start_byte(line).unwrap_or(0);
        let content_end = self.line_content_end_byte(line).unwrap_or(byte);
        let col = self.slice_str(line_start..byte.min(content_end)).chars().count();
        (line, col)
    }

    /// Converts 0-based `(line, char_col)` into a valid UTF-8 document byte offset.
    pub fn line_col_to_byte(&self, line: usize, col: usize) -> usize {
        let clamped_line = line.min(self.total_newlines);
        let Some(start) = self.line_start_byte(clamped_line) else {
            return self.total_bytes;
        };
        let end = self.line_content_end_byte(clamped_line).unwrap_or(start);
        if col == 0 || start == end {
            return start;
        }
        let text = self.slice_str(start..end);
        match text.char_indices().nth(col) {
            Some((rel_byte, _)) => start + rel_byte,
            None => end,
        }
    }

    fn snapshot(&self) -> PieceSnapshot {
        PieceSnapshot {
            pieces: self.pieces.clone(),
            total_bytes: self.total_bytes,
            total_newlines: self.total_newlines,
        }
    }

    fn restore_current_snapshot(&mut self) {
        let (snap, _) = self.history.current();
        self.pieces.clear();
        self.pieces.extend_from_slice(&snap.pieces);
        self.total_bytes = snap.total_bytes;
        self.total_newlines = snap.total_newlines;
    }

    fn insert_inner(&mut self, byte_offset: usize, text: &str) -> (usize, bool) {
        let pos = self.snap_offset_floor(byte_offset);
        if text.is_empty() {
            return (pos, false);
        }

        let add_start = self.add.len();
        let first_nl = self.add_newlines.len();
        self.add.push_str(text);
        collect_newlines(text, add_start, &mut self.add_newlines);
        let added_nls = self.add_newlines.len() - first_nl;
        let added_len = text.len();

        // Fast path: append/coalesce directly into the previous `Add` piece if `pos` is right at
        // its end and it already terminates at `add_start`.
        let mut acc = 0usize;
        let mut insert_idx = self.pieces.len();
        let mut split_at: Option<(usize, usize)> = None;
        for (idx, &piece) in self.pieces.iter().enumerate() {
            let p_end = acc + piece.len;
            if pos == acc {
                insert_idx = idx;
                break;
            }
            if pos < p_end {
                split_at = Some((idx, pos - acc));
                break;
            }
            if pos == p_end {
                insert_idx = idx + 1;
                break;
            }
            acc = p_end;
        }

        if split_at.is_none() && insert_idx > 0 {
            let prev = &mut self.pieces[insert_idx - 1];
            if prev.source == BufferSource::Add && prev.start + prev.len == add_start {
                if prev.nl_count == 0 {
                    prev.first_nl = first_nl;
                }
                prev.len += added_len;
                prev.nl_count += added_nls;
                self.total_bytes += added_len;
                self.total_newlines += added_nls;
                return (pos, true);
            }
        }

        let new_piece = Piece {
            source: BufferSource::Add,
            start: add_start,
            len: added_len,
            first_nl,
            nl_count: added_nls,
        };

        if let Some((idx, rel)) = split_at {
            let (left, right) = self.split_piece(self.pieces[idx], rel);
            self.pieces[idx] = left;
            self.pieces.splice(idx + 1..idx + 1, [new_piece, right]);
        } else {
            self.pieces.insert(insert_idx, new_piece);
        }
        self.total_bytes += added_len;
        self.total_newlines += added_nls;
        (pos, true)
    }

    /// Inserts UTF-8 `text` at `byte_offset` (snapped to a char boundary) and records an undo step.
    ///
    /// Returns the actual snapped byte offset where `text` was inserted.
    pub fn insert(&mut self, byte_offset: usize, text: &str) -> usize {
        let pos = self.snap_offset_floor(byte_offset);
        self.insert_with_selection(pos, text, CodeSelection::caret(pos))
    }

    pub(super) fn insert_with_selection(
        &mut self,
        byte_offset: usize,
        text: &str,
        before_sel: CodeSelection,
    ) -> usize {
        let (pos, changed) = self.insert_inner(byte_offset, text);
        if changed {
            if !self.history.in_transaction() {
                self.history.current_mut().1 = before_sel;
            }
            let snap = self.snapshot();
            self.history.push((snap, CodeSelection::caret(pos + text.len())));
        }
        pos
    }

    /// Inserts `text` with burst-coalesced undo grouping (`group_key`, `now_ms`).
    pub fn insert_coalesced(
        &mut self,
        byte_offset: usize,
        text: &str,
        group_key: u64,
        now_ms: u64,
    ) -> usize {
        let pos = self.snap_offset_floor(byte_offset);
        self.insert_coalesced_with_selection(pos, text, group_key, now_ms, CodeSelection::caret(pos))
    }

    pub(super) fn insert_coalesced_with_selection(
        &mut self,
        byte_offset: usize,
        text: &str,
        group_key: u64,
        now_ms: u64,
        before_sel: CodeSelection,
    ) -> usize {
        let coalescing = self.history.will_coalesce(group_key, now_ms);
        let (pos, changed) = self.insert_inner(byte_offset, text);
        if changed {
            if !coalescing && !self.history.in_transaction() {
                self.history.current_mut().1 = before_sel;
            }
            let snap = self.snapshot();
            self.history.push_coalesced((snap, CodeSelection::caret(pos + text.len())), group_key, now_ms);
        }
        pos
    }

    /// Deletes bytes in `range` (snapping start down and end up to valid UTF-8 char boundaries)
    /// and records an undo step. Returns `true` if any bytes were removed.
    pub fn delete(&mut self, range: Range<usize>) -> bool {
        let before = CodeSelection {
            anchor_byte: self.snap_offset_floor(range.start),
            focus_byte: self.snap_offset_ceil(range.end).min(self.total_bytes),
        };
        let after = CodeSelection::caret(before.anchor_byte);
        self.delete_with_selection(range, before, after)
    }

    pub(super) fn delete_with_selection(
        &mut self,
        range: Range<usize>,
        before_sel: CodeSelection,
        after_sel: CodeSelection,
    ) -> bool {
        if range.start >= range.end || range.start >= self.total_bytes {
            return false;
        }
        let start = self.snap_offset_floor(range.start);
        let end = self.snap_offset_ceil(range.end).min(self.total_bytes);
        if start >= end {
            return false;
        }

        let mut next_pieces = Vec::with_capacity(self.pieces.len() + 1);
        let mut acc = 0usize;
        let mut removed_bytes = 0usize;
        let mut removed_nls = 0usize;

        for &piece in &self.pieces {
            let p_start = acc;
            let p_end = acc + piece.len;
            acc = p_end;

            if p_end <= start || p_start >= end {
                next_pieces.push(piece);
                continue;
            }
            if p_start >= start && p_end <= end {
                removed_bytes += piece.len;
                removed_nls += piece.nl_count;
                continue;
            }
            if p_start < start && p_end > end {
                let (left, rest) = self.split_piece(piece, start - p_start);
                let (mid, right) = self.split_piece(rest, end - start);
                removed_bytes += mid.len;
                removed_nls += mid.nl_count;
                next_pieces.push(left);
                next_pieces.push(right);
            } else if p_start < start {
                let (left, right) = self.split_piece(piece, start - p_start);
                removed_bytes += right.len;
                removed_nls += right.nl_count;
                next_pieces.push(left);
            } else {
                let (left, right) = self.split_piece(piece, end - p_start);
                removed_bytes += left.len;
                removed_nls += left.nl_count;
                next_pieces.push(right);
            }
        }

        if removed_bytes == 0 {
            return false;
        }
        if !self.history.in_transaction() {
            self.history.current_mut().1 = before_sel;
        }
        self.pieces = next_pieces;
        self.total_bytes -= removed_bytes;
        self.total_newlines -= removed_nls;
        let snap = self.snapshot();
        self.history.push((snap, after_sel));
        true
    }

    /// Replaces `range` with `text` inside a single atomic undo step, returning the insertion start.
    pub fn replace_range(&mut self, range: Range<usize>, text: &str) -> usize {
        let start = self.snap_offset_floor(range.start);
        let before = CodeSelection {
            anchor_byte: start,
            focus_byte: self.snap_offset_ceil(range.end).min(self.total_bytes),
        };
        self.replace_range_with_selection(range, text, before)
    }

    pub(super) fn replace_range_with_selection(
        &mut self,
        range: Range<usize>,
        text: &str,
        before_sel: CodeSelection,
    ) -> usize {
        let start = self.snap_offset_floor(range.start);
        let has_delete = range.start < range.end && range.start < self.total_bytes;
        if !has_delete && text.is_empty() {
            return start;
        }
        self.begin_transaction_with_selection(before_sel);
        if has_delete {
            self.delete_with_selection(range, before_sel, CodeSelection::caret(start));
        }
        let pos = if !text.is_empty() {
            self.insert_with_selection(start, text, before_sel)
        } else {
            start
        };
        self.commit_transaction_with_selection(CodeSelection::caret(pos + text.len()));
        pos
    }

    /// Reverts the most recent edit step. Returns `true` when state changed.
    pub fn undo(&mut self) -> bool {
        if self.history.undo().is_some() { self.restore_current_snapshot(); true } else { false }
    }

    /// Re-applies the most recently undone edit step. Returns `true` when state changed.
    pub fn redo(&mut self) -> bool {
        if self.history.redo().is_some() { self.restore_current_snapshot(); true } else { false }
    }
}
