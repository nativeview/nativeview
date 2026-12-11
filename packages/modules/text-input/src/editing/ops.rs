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

use super::geometry::{
    compute_text_input_inner_rect_for_measurer, compute_text_input_scroll_x,
    cursor_byte_index_at_local_x, cursor_byte_index_at_multiline_point, is_multiline_node,
    is_secure_node, is_text_input_node, raw_text_input_value, resolved_typography,
    single_line_text_style,
};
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

/// Deletes the active selection or the single UAX #29 extended grapheme cluster immediately
/// before `caret`.
pub fn delete_backward(
    current: &str,
    caret: usize,
    selection: Option<(usize, usize)>,
) -> Option<(String, usize)> {
    if let Some((raw_s, raw_e)) = selection {
        let s = clamp_grapheme_boundary(current, raw_s);
        let e = clamp_grapheme_boundary(current, raw_e.max(raw_s));
        if s < e {
            let mut out = String::with_capacity(current.len() - (e - s));
            out.push_str(&current[..s]);
            out.push_str(&current[e..]);
            return Some((out, s));
        }
    }
    let idx = clamp_grapheme_boundary(current, caret);
    if idx == 0 {
        return None;
    }
    let prev = prev_grapheme_boundary(current, idx);
    let mut out = String::with_capacity(current.len() - (idx - prev));
    out.push_str(&current[..prev]);
    out.push_str(&current[idx..]);
    Some((out, prev))
}

/// Deletes the active selection or the single UAX #29 extended grapheme cluster immediately
/// after `caret`.
pub fn delete_forward(
    current: &str,
    caret: usize,
    selection: Option<(usize, usize)>,
) -> Option<(String, usize)> {
    if let Some((raw_s, raw_e)) = selection {
        let s = clamp_grapheme_boundary(current, raw_s);
        let e = clamp_grapheme_boundary(current, raw_e.max(raw_s));
        if s < e {
            let mut out = String::with_capacity(current.len() - (e - s));
            out.push_str(&current[..s]);
            out.push_str(&current[e..]);
            return Some((out, s));
        }
    }
    let idx = clamp_grapheme_boundary(current, caret);
    if idx >= current.len() {
        return None;
    }
    let next = next_grapheme_boundary(current, idx);
    let mut out = String::with_capacity(current.len() - (next - idx));
    out.push_str(&current[..idx]);
    out.push_str(&current[next..]);
    Some((out, idx))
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

/// High-level editing action classified from a W3C key event inside a focused `TextInput`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FocusedKeyAction {
    /// Insert printable UTF-8 text at the caret (replacing any active selection).
    Insert(String),
    /// Delete backward (selection or preceding grapheme cluster).
    Backspace,
    /// Delete forward (selection or following grapheme cluster).
    Delete,
    /// Move caret one visual/grapheme step left.
    MoveLeft,
    /// Move caret one visual/grapheme step right.
    MoveRight,
    /// Move caret to the start of the line/value.
    MoveHome,
    /// Move caret to the end of the line/value.
    MoveEnd,
    /// Extend selection one step left.
    SelectLeft,
    /// Extend selection one step right.
    SelectRight,
    /// Extend selection to the start of the line/value.
    SelectHome,
    /// Extend selection to the end of the line/value.
    SelectEnd,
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

    match input.key {
        "Backspace" => FocusedKeyAction::Backspace,
        "Delete" => FocusedKeyAction::Delete,
        "ArrowLeft" => match (meta, shift) {
            (true, true) => FocusedKeyAction::SelectHome,
            (true, false) => FocusedKeyAction::MoveHome,
            (false, true) => FocusedKeyAction::SelectLeft,
            (false, false) => FocusedKeyAction::MoveLeft,
        },
        "ArrowRight" => match (meta, shift) {
            (true, true) => FocusedKeyAction::SelectEnd,
            (true, false) => FocusedKeyAction::MoveEnd,
            (false, true) => FocusedKeyAction::SelectRight,
            (false, false) => FocusedKeyAction::MoveRight,
        },
        "Home" => {
            if shift {
                FocusedKeyAction::SelectHome
            } else {
                FocusedKeyAction::MoveHome
            }
        }
        "End" => {
            if shift {
                FocusedKeyAction::SelectEnd
            } else {
                FocusedKeyAction::MoveEnd
            }
        }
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

pub(crate) fn move_caret_visual(
    measurer: &dyn TextMeasurer,
    text: &str,
    caret: usize,
    delta: i32,
    font_size: f32,
    font_weight: u16,
) -> usize {
    let style = single_line_text_style(font_size, font_weight);
    measurer.move_caret_visual(text, &style, caret, delta)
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
    state.focus.caret_byte_index = clamped;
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
    let committed = effective_value_str(state, store, node)?;
    let (font_size, font_weight) = resolved_typography(store, node);
    let text_rect =
        compute_text_input_inner_rect_for_measurer(measurer, store, node, visual_rect, font_size);
    let is_secure = is_secure_node(store, node);
    if is_multiline_node(store, node) && !is_secure {
        let caret = if state.focus.focused_node == Some(node) {
            state.focus.caret_byte_index
        } else {
            0
        };
        return Some(cursor_byte_index_at_multiline_point(
            measurer,
            committed,
            caret,
            font_size,
            font_weight,
            text_rect.width,
            text_rect.height,
            logical_x - text_rect.x,
            logical_y - text_rect.y,
        ));
    }
    let scroll_x = if state.focus.focused_node == Some(node) {
        compute_text_input_scroll_x(
            measurer,
            committed,
            state.focus.caret_byte_index,
            font_size,
            font_weight,
            is_secure,
            text_rect.width,
        )
    } else {
        0.0
    };
    let local_x = logical_x - text_rect.x + scroll_x;
    Some(cursor_byte_index_at_local_x(
        measurer,
        committed,
        font_size,
        font_weight,
        is_secure,
        local_x,
    ))
}

pub(crate) fn cursor_index_at_x_inner(
    state: &TextInputEditState,
    store: &NodeStore,
    measurer: &dyn TextMeasurer,
    node: NodeId,
    visual_rect: LayoutRect,
    logical_x: f32,
) -> Option<usize> {
    cursor_index_at_point_inner(
        state,
        store,
        measurer,
        node,
        visual_rect,
        logical_x,
        visual_rect.y + visual_rect.height * 0.5,
    )
}
