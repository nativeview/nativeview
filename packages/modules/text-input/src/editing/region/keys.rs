//! Keys in a region: a field first does what it can do alone.

use nativeview_abi::{EventFlags, NodeId};
use nativeview_engine::TextExchange;
use nativeview_layout::{EditCtx, EditKeyInput, EditKeyOutcome};

use crate::region::{RegionSelection, TextCommand, TextPlace, region_fields};

use super::super::TextInputEditState;
use super::super::field::FieldText;
use super::super::key::{caret_after, handle_key_inner};
use super::super::ops::{
    CaretStep, FocusedKeyAction, classify_edit_key, sanitize_pasted_multiline,
};
use super::{ask, end_of, in_order, is_read_only, report, select, selection, text_in, text_of};

const DONE: EditKeyOutcome = EditKeyOutcome::Consumed {
    visual_changed: true,
};

/// Undo and redo, which only a region answers: a field alone leaves them to the app's own keys.
fn history(key: EditKeyInput<'_>) -> Option<TextCommand> {
    let has = |flag| key.flags.contains(flag);
    let primary = has(EventFlags::MOD_META) || has(EventFlags::MOD_CTRL);
    if !primary || has(EventFlags::MOD_ALT) {
        return None;
    }
    match (key.key, has(EventFlags::MOD_SHIFT)) {
        ("z", false) => Some(TextCommand::Undo),
        ("z" | "Z", true) => Some(TextCommand::Redo),
        ("y", false) if has(EventFlags::MOD_CTRL) => Some(TextCommand::Redo),
        _ => None,
    }
}

/// Where a step leads that its field has no place for.
fn beyond(
    st: &TextInputEditState,
    ctx: &EditCtx<'_>,
    fields: &[NodeId],
    from: NodeId,
    step: CaretStep,
    goal_x: Option<f32>,
) -> Option<TextPlace> {
    let ix = fields.iter().position(|&f| f == from)?;
    let first = || Some(TextPlace::new(*fields.first()?, 0));
    let last = || Some(end_of(st, ctx.store, *fields.last()?));
    let before = || fields.get(ix.checked_sub(1)?).copied();
    let behind = || fields.get(ix + 1).copied();
    // The line of a neighbor that is nearest, at the same horizontal place.
    let line_of = |field: NodeId, down: bool| {
        let rect = (ctx.rect_of)(field)?;
        let y = if down { rect.y } else { rect.y + rect.height };
        let value = text_of(st, ctx.store, field);
        let text = FieldText::new(ctx.store, ctx.text_measurer, field, rect, value, None);
        let at = text.hit(goal_x.unwrap_or(rect.x), y);
        Some(TextPlace::new(field, at as u32))
    };
    match step {
        CaretStep::Left | CaretStep::WordLeft => Some(end_of(st, ctx.store, before()?)),
        CaretStep::Right | CaretStep::WordRight => Some(TextPlace::new(behind()?, 0)),
        CaretStep::Up => before().map_or_else(first, |field| line_of(field, false)),
        CaretStep::Down => behind().map_or_else(last, |field| line_of(field, true)),
        CaretStep::TextStart => first(),
        CaretStep::TextEnd => last(),
        CaretStep::LineStart | CaretStep::LineEnd => None,
    }
}

fn move_caret(
    st: &mut TextInputEditState,
    ctx: &mut EditCtx<'_>,
    region: NodeId,
    fields: &[NodeId],
    step: CaretStep,
    extend: bool,
    goal_x: Option<f32>,
) -> EditKeyOutcome {
    let Some(now) = selection(st).filter(|_| st.focus.ime_preedit.is_none()) else {
        return EditKeyOutcome::Ignored;
    };
    let range = in_order(fields, now);
    let mut goal = None;
    let leaves = !extend && range.anchor.field != range.focus.field;
    let next = match step {
        // Without Shift, an arrow first leaves the selection at its edge.
        CaretStep::Left if leaves => Some(range.anchor),
        CaretStep::Right if leaves => Some(range.focus),
        CaretStep::TextStart | CaretStep::TextEnd => {
            beyond(st, ctx, fields, now.focus.field, step, None)
        }
        _ => {
            if leaves {
                let edge = match step {
                    CaretStep::Up | CaretStep::WordLeft | CaretStep::LineStart => range.anchor,
                    _ => range.focus,
                };
                select(st, ctx.store, fields, RegionSelection::caret(edge));
            }
            let field = st.focus.focused_node.unwrap_or(now.focus.field);
            let rect = (ctx.rect_of)(field).unwrap_or_default();
            let caret = st.focus.caret_byte_index.raw();
            let (at, x) = caret_after(st, ctx, field, rect, step, extend, goal_x);
            goal = x;
            match at.filter(|&at| at != caret || st.focus.selection_range().is_some() && !extend) {
                Some(at) => Some(TextPlace::new(field, at as u32)),
                None => beyond(st, ctx, fields, field, step, x),
            }
        }
    };
    let Some(next) = next else {
        return EditKeyOutcome::Ignored;
    };
    let anchor = if extend { now.anchor } else { next };
    let range = RegionSelection {
        anchor,
        focus: next,
    };
    if !select(st, ctx.store, fields, range) && !leaves {
        return EditKeyOutcome::Ignored;
    }
    st.goal_x = goal;
    report(st, ctx, region);
    DONE
}

pub(super) fn handle_key(
    st: &mut TextInputEditState,
    ctx: &mut EditCtx<'_>,
    region: NodeId,
    key: EditKeyInput<'_>,
    clipboard: &mut dyn TextExchange,
) -> EditKeyOutcome {
    let goal_x = st.goal_x.take();
    let fields = region_fields(ctx.store, region);
    let Some(now) = selection(st) else {
        return EditKeyOutcome::ForwardKeydown;
    };
    let range = in_order(&fields, now);
    let locked = is_read_only(ctx.store, region);
    let composing = st.focus.ime_preedit.is_some();
    let apart = range.anchor.field != range.focus.field;
    if let Some(command) = history(key) {
        if locked || composing {
            return EditKeyOutcome::Ignored;
        }
        ask(ctx, region, command, range, "");
        return DONE;
    }
    // Enter parts the text; with Shift it breaks the line and stays in the field.
    let breaks = key.key == "Enter" && !key.flags.contains(EventFlags::MOD_SHIFT);
    let action = classify_edit_key(key, true);
    let changes = !matches!(
        action,
        FocusedKeyAction::Move { .. }
            | FocusedKeyAction::SelectAll
            | FocusedKeyAction::Copy
            | FocusedKeyAction::Escape
            | FocusedKeyAction::ForwardKeydown
            | FocusedKeyAction::None
    );
    if locked && changes {
        return EditKeyOutcome::Ignored;
    }
    match action {
        FocusedKeyAction::Move { step, extend } => {
            return move_caret(st, ctx, region, &fields, step, extend, goal_x);
        }
        FocusedKeyAction::SelectAll => {
            let ends = fields.first().zip(fields.last()).filter(|_| !composing);
            let Some((&first, &last)) = ends else {
                return EditKeyOutcome::Ignored;
            };
            let all = RegionSelection {
                anchor: TextPlace::new(first, 0),
                focus: end_of(st, ctx.store, last),
            };
            if select(st, ctx.store, &fields, all) {
                report(st, ctx, region);
            }
            return DONE;
        }
        FocusedKeyAction::Copy | FocusedKeyAction::Cut => {
            if range.is_caret() {
                return EditKeyOutcome::Ignored;
            }
            let text = text_in(st, ctx.store, &fields, range);
            clipboard.set_text(&text);
            let cut = action == FocusedKeyAction::Cut;
            let command = if cut {
                TextCommand::Cut
            } else {
                TextCommand::Copy
            };
            ask(ctx, region, command, range, &text);
            return DONE;
        }
        FocusedKeyAction::Paste => {
            let mut pasted = false;
            clipboard.with_text(&mut |opt| {
                let Some(text) = opt else {
                    return;
                };
                ask(
                    ctx,
                    region,
                    TextCommand::Paste,
                    range,
                    &sanitize_pasted_multiline(text),
                );
                pasted = true;
            });
            return if pasted { DONE } else { EditKeyOutcome::Ignored };
        }
        FocusedKeyAction::Insert(ref text) if breaks || apart => {
            ask(ctx, region, TextCommand::Insert, range, text);
            return DONE;
        }
        FocusedKeyAction::Delete(step) if apart || range.is_caret() && !composing => {
            let caret = range.focus;
            let at_edge = caret.offset
                == if step.backward() {
                    0
                } else {
                    end_of(st, ctx.store, caret.field).offset
                };
            if apart || at_edge {
                let range = match at_edge && !apart {
                    true => {
                        let step = if step.backward() {
                            CaretStep::Left
                        } else {
                            CaretStep::Right
                        };
                        let other = beyond(st, ctx, &fields, caret.field, step, None);
                        let other = other.unwrap_or(caret);
                        in_order(
                            &fields,
                            RegionSelection {
                                anchor: caret,
                                focus: other,
                            },
                        )
                    }
                    false => range,
                };
                ask(ctx, region, TextCommand::Delete, range, "");
                return DONE;
            }
        }
        _ => {}
    }
    let field = now.focus.field;
    let rect = (ctx.rect_of)(field).unwrap_or_default();
    let done = handle_key_inner(st, ctx, field, rect, key, clipboard);
    if matches!(done, EditKeyOutcome::Consumed { .. }) {
        st.region.repaint.push(field);
        report(st, ctx, region);
    }
    done
}
