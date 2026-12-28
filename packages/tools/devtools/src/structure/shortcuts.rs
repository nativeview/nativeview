//! Global panel and scoped Elements-tree keyboard shortcuts for structural editing.

use nativeview_abi::{ValidatedEvent, key_names};
use nativeview_engine::devtools::SourcePlacement;
use nativeview_reactive::untrack;
use nativeview_view::EventCx;

use crate::state::DevToolsState;

fn handle_escape(state: &DevToolsState, cx: &mut EventCx<'_, ValidatedEvent<'_>>) -> bool {
    let had_anything = untrack(|| {
        state.source.structure.drag.with(Option::is_some)
            || state.has_structural_overlay_open()
            || state.editing.with(Option::is_some)
            || state.has_source_draft()
            || state.adding_variant()
    });
    if !had_anything {
        return false;
    }
    cx.prevent_default();
    state.close_structural_overlays();
    state.cancel_edit();
    state.cancel_source();
    state.cancel_add_variant();
    true
}

fn input_or_overlay_active(state: &DevToolsState, ev: &ValidatedEvent<'_>) -> bool {
    ev.in_text_input()
        || untrack(|| {
            state.editing.with(Option::is_some)
                || state.has_structural_overlay_open()
                || state.adding_variant()
                || state.has_source_draft()
        })
}

fn handle_undo_redo(state: &DevToolsState, cx: &mut EventCx<'_, ValidatedEvent<'_>>) -> bool {
    if !untrack(|| state.has_source()) {
        return false;
    }
    let ev = cx.event();
    let key = ev.key();
    let primary = ev.has_primary_modifier();
    let shift = ev.shift();
    let alt = ev.alt();
    let ctrl = ev.ctrl();
    let meta = ev.meta();

    if (primary && shift && !alt && key.eq_ignore_ascii_case("z"))
        || (ctrl && !meta && !alt && !shift && key.eq_ignore_ascii_case("y"))
    {
        if untrack(|| state.source_steps().1) {
            cx.prevent_default();
            state.redo_source();
            return true;
        }
        return false;
    }
    if primary && !shift && !alt && key.eq_ignore_ascii_case("z") {
        if untrack(|| state.source_steps().0) {
            cx.prevent_default();
            state.undo_source();
            return true;
        }
        return false;
    }
    false
}

/// Handles global panel-wide shortcuts on `nv-devtools-root`: `Escape` (cancelling drag, overlays,
/// field edits, source drafts, and variant form) and `Cmd/Ctrl+Z` / `Cmd/Ctrl+Shift+Z` / `Ctrl+Y`.
pub(crate) fn handle_root_keydown(
    state: &DevToolsState,
    cx: &mut EventCx<'_, ValidatedEvent<'_>>,
) -> bool {
    let ev = cx.event();
    if ev.is_composing() {
        return false;
    }
    if ev.key() == key_names::ESCAPE {
        return handle_escape(state, cx);
    }
    if input_or_overlay_active(state, ev) {
        return false;
    }
    handle_undo_redo(state, cx)
}

/// Handles scoped structural shortcuts on the Elements tree list.
///
/// Only calls `cx.prevent_default()` and returns `true` when the action is actually applicable.
pub(crate) fn handle_tree_keydown(
    state: &DevToolsState,
    cx: &mut EventCx<'_, ValidatedEvent<'_>>,
) -> bool {
    {
        let ev = cx.event();
        if ev.is_composing() {
            return false;
        }
        if ev.key() == key_names::ESCAPE {
            return handle_escape(state, cx);
        }
        if input_or_overlay_active(state, ev) || !untrack(|| state.has_source()) {
            return false;
        }
    }
    if handle_undo_redo(state, cx) {
        cx.stop_propagation();
        return true;
    }

    let ev = cx.event();
    let key = ev.key();
    let primary = ev.has_primary_modifier();
    let shift = ev.shift();
    let alt = ev.alt();

    if alt && !primary && !shift {
        let delta = match key {
            key_names::ARROW_UP => Some(-1),
            key_names::ARROW_DOWN => Some(1),
            _ => None,
        };
        if let Some(d) = delta
            && untrack(|| state.can_move_selected_sibling(d))
        {
            cx.prevent_default();
            state.move_selected_sibling(d);
            return true;
        }
        return false;
    }

    if !primary && !alt && !shift && matches!(key, key_names::BACKSPACE | key_names::DELETE) {
        if untrack(|| state.can_edit_selected_structure()) {
            cx.prevent_default();
            state.remove_selected_element();
            return true;
        }
        return false;
    }

    if primary && alt && !shift && key.eq_ignore_ascii_case("c") {
        if untrack(|| state.can_edit_selected_structure()) {
            cx.prevent_default();
            state.open_extract_form();
            return true;
        }
        return false;
    }

    if primary && !alt && key.eq_ignore_ascii_case("g") {
        if shift {
            if untrack(|| state.can_unwrap_selected()) {
                cx.prevent_default();
                state.unwrap_selected_element(false);
                return true;
            }
        } else if untrack(|| state.can_edit_selected_structure()) {
            cx.prevent_default();
            state.wrap_selected_element();
            return true;
        }
        return false;
    }

    if !primary && !alt && key.eq_ignore_ascii_case("i") {
        if untrack(|| state.can_edit_selected_structure()) {
            cx.prevent_default();
            state.open_insert_picker(SourcePlacement::InsideLast);
            return true;
        }
        return false;
    }

    false
}
