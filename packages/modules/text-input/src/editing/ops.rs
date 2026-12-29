//! Pure UAX #29 grapheme-safe UTF-8 editing, paste line-ending normalization, W3C key
//! classification, and geometry/value helpers for [`super::TextInputEditController`].

use nativeview_abi::{EventBatchBuf, EventFlags, NodeId, SurfaceId, TimestampUs};
use nativeview_engine::editing::{
    clamp_grapheme_boundary, grapheme_count, grapheme_prefix, next_grapheme_boundary,
    normalize_line_endings, prev_grapheme_boundary,
};
use nativeview_engine::LayoutRect;
use nativeview_layout::{EditCtx, EditKeyInput, TextMeasurer};
use nativeview_store::NodeStore;

use crate::{TextInputEvent, TextInputEventBufExt, TextSelection};

use super::field::FieldText;
use super::geometry::{is_text_input_node, raw_text_input_value};
use super::TextInputEditState;

/// The part of `inserted` that fits `max_length` grapheme clusters (`None`: all of it) once it
/// replaces `selection` (or lands at the caret) in `current`, like `maxlength` on the native
/// hosts: a value already over the limit never grows.
pub fn clamp_to_max_length<'a>(
    current: &str,
    selection: Option<(usize, usize)>,
    inserted: &'a str,
    max_length: Option<usize>,
) -> &'a str {
    let Some(max) = max_length else {
        return inserted;
    };
    let removed = selection.map_or(0, |(s, e)| {
        let (s, e) = (
            clamp_grapheme_boundary(current, s),
            clamp_grapheme_boundary(current, e.max(s)),
        );
        grapheme_count(&current[s..e])
    });
    grapheme_prefix(inserted, max.saturating_sub(grapheme_count(current) - removed))
}

/// Inserts `inserted` at a UAX #29 grapheme-clamped `caret` (or replacing `selection`), returning
/// `(new_text, new_caret_byte_index)`.
pub fn insert_text_at(
    current: &str,
    caret: usize,
    selection: Option<(usize, usize)>,
    inserted: &str,
) -> (String, usize) {
    if let Some((raw_s, raw_e)) = selection {
        let s = clamp_grapheme_boundary(current, raw_s);
        let e = clamp_grapheme_boundary(current, raw_e.max(raw_s));
        let mut out = String::with_capacity(current.len() - (e - s) + inserted.len());
        out.push_str(&current[..s]);
        out.push_str(inserted);
        out.push_str(&current[e..]);
        return (out, s + inserted.len());
    }
    let idx = clamp_grapheme_boundary(current, caret);
    let mut out = String::with_capacity(current.len() + inserted.len());
    out.push_str(&current[..idx]);
    out.push_str(inserted);
    out.push_str(&current[idx..]);
    (out, idx + inserted.len())
}

fn delete_grapheme<const BACKWARD: bool>(
    current: &str,
    caret: usize,
    selection: Option<(usize, usize)>,
) -> Option<(String, usize)> {
    let (start, end) = match selection {
        Some((raw_s, raw_e)) => {
            let s = clamp_grapheme_boundary(current, raw_s);
            let e = clamp_grapheme_boundary(current, raw_e.max(raw_s));
            if s < e {
                (s, e)
            } else {
                single_grapheme_span::<BACKWARD>(current, caret)?
            }
        }
        None => single_grapheme_span::<BACKWARD>(current, caret)?,
    };
    let mut out = String::with_capacity(current.len() - (end - start));
    out.push_str(&current[..start]);
    out.push_str(&current[end..]);
    Some((out, start))
}

#[inline]
fn single_grapheme_span<const BACKWARD: bool>(current: &str, caret: usize) -> Option<(usize, usize)> {
    let idx = clamp_grapheme_boundary(current, caret);
    if BACKWARD {
        (idx > 0).then(|| (prev_grapheme_boundary(current, idx), idx))
    } else {
        (idx < current.len()).then(|| (idx, next_grapheme_boundary(current, idx)))
    }
}

/// Deletes the active selection or the single UAX #29 extended grapheme cluster immediately
/// before `caret`.
pub fn delete_backward(
    current: &str,
    caret: usize,
    selection: Option<(usize, usize)>,
) -> Option<(String, usize)> {
    delete_grapheme::<true>(current, caret, selection)
}

/// Deletes the active selection or the single UAX #29 extended grapheme cluster immediately
/// after `caret`.
pub fn delete_forward(
    current: &str,
    caret: usize,
    selection: Option<(usize, usize)>,
) -> Option<(String, usize)> {
    delete_grapheme::<false>(current, caret, selection)
}

/// Returns `true` if `s` is non-empty and contains no Unicode control characters.
#[inline]
pub fn is_printable_text(s: &str) -> bool {
    !s.is_empty() && !s.chars().any(|c| c.is_control())
}

/// Normalizes `\r\n` and `\r` to `\n`, collapses line breaks and tabs into single spaces for
/// single-line `TextInput` paste, and strips non-printable control characters.
pub fn sanitize_pasted_single_line(raw: &str) -> String {
    let normalized = normalize_line_endings(raw);
    let mut out = String::with_capacity(normalized.len());
    for ch in normalized.chars() {
        if ch == '\n' || ch == '\t' {
            out.push(' ');
        } else if !ch.is_control() {
            out.push(ch);
        }
    }
    out
}

/// Normalizes `\r\n` and `\r` into `\n` for multiline `TextInput` paste while preserving `\n` and
/// `\t` and stripping other non-printable control characters.
pub fn sanitize_pasted_multiline(raw: &str) -> String {
    let normalized = normalize_line_endings(raw);
    let mut out = String::with_capacity(normalized.len());
    for ch in normalized.chars() {
        if ch == '\n' || ch == '\t' || !ch.is_control() {
            out.push(ch);
        }
    }
    out
}

/// Where a key moves the caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaretStep {
    /// One character to the left on screen.
    Left,
    /// One character to the right on screen.
    Right,
    /// To the edge of the word on the left.
    WordLeft,
    /// To the edge of the word on the right.
    WordRight,
    /// Start of the line on screen.
    LineStart,
    /// End of the line on screen.
    LineEnd,
    /// One line up on screen, or to the start from the first line.
    Up,
    /// One line down on screen, or to the end from the last line.
    Down,
    /// Start of the value.
    TextStart,
    /// End of the value.
    TextEnd,
}

/// What a key deletes when nothing is selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteStep {
    /// The character before the caret.
    Backward,
    /// The character after the caret.
    Forward,
    /// Back to the start of the word.
    WordBackward,
    /// Up to the end of the word.
    WordForward,
    /// Back to the start of the line on screen.
    LineBackward,
}

impl DeleteStep {
    pub(crate) fn backward(self) -> bool {
        matches!(self, Self::Backward | Self::WordBackward | Self::LineBackward)
    }
}

/// High-level editing action classified from a W3C key event inside a focused `TextInput`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FocusedKeyAction {
    /// Insert printable UTF-8 text at the caret (replacing any active selection).
    Insert(String),
    /// Delete the selection, or what the step covers.
    Delete(DeleteStep),
    /// Move the caret.
    Move {
        /// Where to.
        step: CaretStep,
        /// Keep the other end of the selection where it is (Shift).
        extend: bool,
    },
    /// Select the entire text value.
    SelectAll,
    /// Copy the active selection to the clipboard.
    Copy,
    /// Cut the active selection to the clipboard.
    Cut,
    /// Paste sanitized clipboard text at the caret.
    Paste,
    /// Submit the focused single-line text input (`Enter`).
    Submit,
    /// Dismiss or blur on `Escape`.
    Escape,
    /// Forward the keydown event to the host / focus traversal without editing.
    ForwardKeydown,
    /// Ignore the key event.
    None,
}

/// Classifies a W3C key press inside a focused `TextInput`: unmodified `Enter` submits a
/// single-line input and inserts a line break into a `multiline` one, like `<input>` /
/// `<textarea>`; `Cmd` / `Ctrl` / `Alt+Enter` is forwarded to the app's `KeyDown`.
pub fn classify_edit_key(input: EditKeyInput<'_>, multiline: bool) -> FocusedKeyAction {
    let meta = input.flags.contains(EventFlags::MOD_META);
    let ctrl = input.flags.contains(EventFlags::MOD_CTRL);
    let shift = input.flags.contains(EventFlags::MOD_SHIFT);
    let alt = input.flags.contains(EventFlags::MOD_ALT);
    let primary = meta || ctrl;

    let go = |step| FocusedKeyAction::Move { step, extend: shift };
    // Command moves by lines (macOS), Option and Ctrl by words.
    let by_word = ctrl || alt;

    match input.key {
        "Backspace" => FocusedKeyAction::Delete(if meta {
            DeleteStep::LineBackward
        } else if by_word {
            DeleteStep::WordBackward
        } else {
            DeleteStep::Backward
        }),
        "Delete" => FocusedKeyAction::Delete(if by_word {
            DeleteStep::WordForward
        } else {
            DeleteStep::Forward
        }),
        "ArrowLeft" if meta => go(CaretStep::LineStart),
        "ArrowRight" if meta => go(CaretStep::LineEnd),
        "ArrowLeft" if by_word => go(CaretStep::WordLeft),
        "ArrowRight" if by_word => go(CaretStep::WordRight),
        "ArrowLeft" => go(CaretStep::Left),
        "ArrowRight" => go(CaretStep::Right),
        "ArrowUp" if multiline && meta => go(CaretStep::TextStart),
        "ArrowDown" if multiline && meta => go(CaretStep::TextEnd),
        "ArrowUp" if multiline && !by_word => go(CaretStep::Up),
        "ArrowDown" if multiline && !by_word => go(CaretStep::Down),
        "Home" if primary => go(CaretStep::TextStart),
        "End" if primary => go(CaretStep::TextEnd),
        "Home" => go(CaretStep::LineStart),
        "End" => go(CaretStep::LineEnd),
        "Enter" if primary || alt => FocusedKeyAction::ForwardKeydown,
        "Enter" if multiline => FocusedKeyAction::Insert("\n".to_string()),
        "Enter" => FocusedKeyAction::Submit,
        "Escape" => FocusedKeyAction::Escape,
        "Tab" | "ArrowUp" | "ArrowDown" => FocusedKeyAction::ForwardKeydown,
        " " => {
            if primary || alt {
                FocusedKeyAction::ForwardKeydown
            } else {
                FocusedKeyAction::Insert(" ".to_string())
            }
        }
        "" => {
            if primary || alt {
                return FocusedKeyAction::ForwardKeydown;
            }
            if let Some(t) = input.text.filter(|s| is_printable_text(s)) {
                FocusedKeyAction::Insert(t.to_owned())
            } else {
                FocusedKeyAction::ForwardKeydown
            }
        }
        key => {
            let is_single_char_key = key.chars().count() == 1;
            if is_single_char_key {
                if primary && !alt && !shift {
                    let is_ascii_letter =
                        key.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
                    if key.eq_ignore_ascii_case("a") || (!is_ascii_letter && input.code == "KeyA") {
                        return FocusedKeyAction::SelectAll;
                    }
                    if key.eq_ignore_ascii_case("c") || (!is_ascii_letter && input.code == "KeyC") {
                        return FocusedKeyAction::Copy;
                    }
                    if key.eq_ignore_ascii_case("x") || (!is_ascii_letter && input.code == "KeyX") {
                        return FocusedKeyAction::Cut;
                    }
                    if key.eq_ignore_ascii_case("v") || (!is_ascii_letter && input.code == "KeyV") {
                        return FocusedKeyAction::Paste;
                    }
                }
                if primary || alt {
                    return FocusedKeyAction::ForwardKeydown;
                }
                if let Some(t) = input.text.filter(|s| is_printable_text(s)) {
                    FocusedKeyAction::Insert(t.to_owned())
                } else if is_printable_text(key) {
                    FocusedKeyAction::Insert(key.to_owned())
                } else {
                    FocusedKeyAction::None
                }
            } else if primary || alt {
                FocusedKeyAction::ForwardKeydown
            } else if let Some(t) = input.text.filter(|s| is_printable_text(s)) {
                FocusedKeyAction::Insert(t.to_owned())
            } else {
                FocusedKeyAction::ForwardKeydown
            }
        }
    }
}

pub(crate) fn effective_value_str<'a>(
    state: &'a TextInputEditState,
    store: &'a NodeStore,
    id: NodeId,
) -> Option<&'a str> {
    if !is_text_input_node(store, id) {
        return None;
    }
    if state.focus.focused_node == Some(id)
        && let Some(ref v) = state.focus.uncontrolled_value
    {
        return Some(v.as_str());
    }
    Some(raw_text_input_value(store, id))
}

pub(crate) fn effective_value(
    state: &TextInputEditState,
    store: &NodeStore,
    id: NodeId,
) -> Option<String> {
    effective_value_str(state, store, id).map(str::to_owned)
}

pub(crate) fn apply_text_change(
    state: &mut TextInputEditState,
    ctx: &mut EditCtx<'_>,
    node: NodeId,
    new_value: String,
    new_caret: usize,
    composition_end: Option<&str>,
) {
    let clamped = clamp_grapheme_boundary(&new_value, new_caret);
    state.consume_pending_selection();
    state.focus.ime_preedit = None;
    state.focus.ime_preedit_cursor = None;
    state.focus.uncontrolled_value = Some(new_value.clone());
    state.focus.caret_byte_index = nativeview_engine::editing::CaretByteIndex(clamped);
    state.focus.selection_anchor = clamped;
    state.bump_focus_gen();
    if let Some(committed) = composition_end {
        ctx.events.push_composition(
            ctx.surface_id,
            node,
            ctx.timestamp,
            TextInputEvent::CompositionEnd,
            committed,
        );
    }
    ctx.events.push_text_change_with_selection(
        ctx.surface_id,
        node,
        ctx.timestamp,
        &new_value,
        TextSelection::collapsed(clamped as u32),
    );
}

/// Ends the active preedit without inserting text (replaying any controlled selection deferred
/// while composing) and emits an empty `CompositionEnd`. Returns `false` when not composing.
pub(crate) fn cancel_preedit_and_emit(
    state: &mut TextInputEditState,
    events: &mut EventBatchBuf,
    surface_id: SurfaceId,
    node: NodeId,
    timestamp: TimestampUs,
) -> bool {
    if state.focus.ime_preedit.is_none() {
        return false;
    }
    state.cancel_preedit();
    events.push_composition(surface_id, node, timestamp, TextInputEvent::CompositionEnd, "");
    true
}

pub(crate) fn cursor_index_at_point_inner(
    state: &TextInputEditState,
    store: &NodeStore,
    measurer: &dyn TextMeasurer,
    node: NodeId,
    visual_rect: LayoutRect,
    logical_x: f32,
    logical_y: f32,
) -> Option<usize> {
    let value = effective_value_str(state, store, node)?;
    let focus = (state.focus.focused_node == Some(node)).then_some(&state.focus);
    let field = FieldText::new(store, measurer, node, visual_rect, value, focus);
    Some(field.hit(logical_x, logical_y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_backward_and_forward_handle_graphemes_selections_and_bounds() {
        // Empty string & start/end boundaries are no-ops and allocate zero times.
        let (no_ops, allocs) = nativeview_test_support::count_allocs(|| {
            let a = delete_backward("", 0, None);
            let b = delete_forward("", 0, None);
            let c = delete_backward("abc", 0, None);
            let d = delete_forward("abc", 3, None);
            let e = delete_forward("abc", 99, None);
            let f = delete_backward("abc", 0, Some((2, 2)));
            let g = delete_forward("abc", 3, Some((2, 1)));
            (a, b, c, d, e, f, g)
        });
        assert_eq!(no_ops, (None, None, None, None, None, None, None));
        assert_eq!(allocs, 0, "no-op boundary deletions must allocate 0 times");

        // Multi-byte UTF-8: combining diacritic + ZWJ emoji family + regional flag + CRLF.
        let family = "👨\u{200d}👩\u{200d}👧\u{200d}👦";
        let s = format!("e\u{0301}{family}🇺🇸\r\nx");
        let after_e = "e\u{0301}".len();
        let after_family = after_e + family.len();
        let after_flag = after_family + "🇺🇸".len();
        let after_crlf = after_flag + 2;

        // Forward deletes entire combining grapheme, ZWJ family, flag, and CRLF atomically.
        let (out, c) = delete_forward(&s, 0, None).unwrap();
        assert_eq!(c, 0);
        assert_eq!(out, format!("{family}🇺🇸\r\nx"));

        // Mid-cluster byte offset clamps to cluster start before deleting forward.
        let (out, c) = delete_forward(&s, after_e + 2, None).unwrap();
        assert_eq!(c, after_e);
        assert_eq!(out, "e\u{0301}🇺🇸\r\nx");

        let (out, c) = delete_forward(&s, after_flag, None).unwrap();
        assert_eq!(c, after_flag);
        assert_eq!(out, format!("e\u{0301}{family}🇺🇸x"));

        // Backward deletes entire CRLF, flag, ZWJ family, and combining grapheme atomically.
        let (out, c) = delete_backward(&s, after_crlf, None).unwrap();
        assert_eq!(c, after_flag);
        assert_eq!(out, format!("e\u{0301}{family}🇺🇸x"));

        let (out, c) = delete_backward(&s, after_family, None).unwrap();
        assert_eq!(c, after_e);
        assert_eq!(out, "e\u{0301}🇺🇸\r\nx");

        // Active non-empty selection deletes the clamped range regardless of direction.
        let (sel_b, cb) = delete_backward(&s, after_crlf, Some((after_e + 1, after_flag))).unwrap();
        let (sel_f, cf) = delete_forward(&s, 0, Some((after_e + 1, after_flag))).unwrap();
        assert_eq!((sel_b.as_str(), cb), (sel_f.as_str(), cf));
        assert_eq!(cb, after_e);
        assert_eq!(sel_b, "e\u{0301}\r\nx");

        // Collapsed/reversed selection falls back to directional single-grapheme deletion.
        let (fb_b, cfb) = delete_backward("abc", 2, Some((2, 1))).unwrap();
        assert_eq!((fb_b.as_str(), cfb), ("ac", 1));
        let (fb_f, cff) = delete_forward("abc", 1, Some((2, 1))).unwrap();
        assert_eq!((fb_f.as_str(), cff), ("ac", 1));
    }
}
