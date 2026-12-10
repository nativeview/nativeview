//! [`EditorState`]: the reactive `(text, selection, value_gen, selection_gen, history)` handle
//! behind [`super::MarkdownInput`], with controlled / uncontrolled value reconciliation and the
//! native-change input rules.

use nativeview_reactive::{Callback, CopyProp, LocalSignal, create_effect, untrack};
use nativeview_text_input::TextSelection;

use super::actions::{MarkdownFormatAction, apply_markdown_format};
use super::edit::{MarkdownEdit, to_u32};
use super::history::{MarkdownEditKind, MarkdownEditorHistory};
use super::smart::locate_insertion;

/// Host-inserted text that [`EditorState::native_change`] offers to the input rules.
pub(crate) const RULE_INSERTS: [&str; 3] = ["\r\n", "\n", "\t"];

/// Copyable handle to one editor's reactive state.
#[derive(Clone, Copy)]
pub(crate) struct EditorState {
    pub text: LocalSignal<String>,
    pub selection: LocalSignal<TextSelection>,
    /// Selection before the most recent host selection report.
    prev_selection: LocalSignal<TextSelection>,
    /// The host reported a selection since the last native change.
    selection_reported: LocalSignal<bool>,
    pub value_gen: LocalSignal<u32>,
    pub selection_gen: LocalSignal<u32>,
    pub history: LocalSignal<MarkdownEditorHistory>,
    pub composing: LocalSignal<bool>,
    external: Option<CopyProp<Option<String>>>,
    on_change: Option<Callback<String>>,
}

impl EditorState {
    /// Creates the state, seeded from the controlled `external` value when present, and keeps
    /// it in sync with later external changes.
    pub(crate) fn new(
        initial_value: String,
        external: Option<CopyProp<Option<String>>>,
        on_change: Option<Callback<String>>,
    ) -> Self {
        let initial = external
            .and_then(|ext| untrack(|| ext.get()))
            .unwrap_or(initial_value);
        let caret = TextSelection::collapsed(to_u32(initial.len()));
        let state = Self {
            text: LocalSignal::new(initial.clone()),
            selection: LocalSignal::new(caret),
            prev_selection: LocalSignal::new(caret),
            selection_reported: LocalSignal::new(false),
            value_gen: LocalSignal::new(0),
            selection_gen: LocalSignal::new(0),
            history: LocalSignal::new(MarkdownEditorHistory::new(initial)),
            composing: LocalSignal::new(false),
            external,
            on_change,
        };
        if let Some(ext) = external {
            create_effect(move || {
                if let Some(value) = ext.get() {
                    state.adopt_external(value);
                }
            });
        }
        state
    }

    /// Applies a controlled value that differs from the editor text as an undoable command,
    /// pushing it to the host.
    fn adopt_external(self, value: String) {
        if self.text.with_untracked(|t| *t == value) {
            return;
        }
        let sel = self.selection.peek().clamp(&value);
        self.history.with_mut(|h| {
            h.push(
                MarkdownEdit::new(value.clone(), sel),
                MarkdownEditKind::Command,
            )
        });
        self.text.set(value);
        self.selection.set(sel);
        self.bump();
    }

    fn bump(self) {
        self.value_gen.set(self.value_gen.peek().wrapping_add(1));
        self.selection_gen
            .set(self.selection_gen.peek().wrapping_add(1));
    }

    /// Emits `on_change`; a controlled parent that did not accept `text` is reconciled back.
    fn notify(self, text: String) {
        if let Some(cb) = self.on_change {
            let _ = cb.try_call(text);
        }
        if let Some(ext) = self.external
            && let Some(value) = untrack(|| ext.get())
        {
            self.adopt_external(value);
        }
    }

    /// Records `edit` as an Undo step, pushes text + selection to the host, and notifies.
    pub(crate) fn commit(self, edit: MarkdownEdit) {
        let MarkdownEdit { text, selection } = edit;
        self.history.with_mut(|h| {
            h.push(
                MarkdownEdit::new(text.clone(), selection),
                MarkdownEditKind::Command,
            );
        });
        self.text.set(text.clone());
        self.selection.set(selection);
        self.bump();
        self.notify(text);
    }

    /// Applies a formatting action at the current selection.
    pub(crate) fn format(self, action: MarkdownFormatAction) {
        let edit = self
            .text
            .with_untracked(|t| apply_markdown_format(t, self.selection.peek(), action));
        self.commit(edit);
    }

    /// Steps the history backward (`redo == false`) or forward, restoring text and selection.
    pub(crate) fn undo_redo(self, redo: bool) {
        let restored = self.history.with_mut(|h| {
            if redo {
                h.redo().cloned()
            } else {
                h.undo().cloned()
            }
        });
        if let Some(MarkdownEdit { text, selection }) = restored {
            self.text.set(text.clone());
            self.selection.set(selection);
            self.bump();
            self.notify(text);
        }
    }

    /// Pushes `sel` back to the host without changing the text.
    pub(crate) fn restore_selection(self, sel: TextSelection) {
        self.selection.set(sel);
        self.selection_gen
            .set(self.selection_gen.peek().wrapping_add(1));
    }

    /// Records a host-reported selection.
    pub(crate) fn native_selection(self, sel: TextSelection) {
        self.prev_selection.set(self.selection.peek());
        self.selection.set(sel);
        self.selection_reported.set(true);
    }

    /// Handles a host text change. When the change is a single inserted `\n` / `\t` and `rule`
    /// returns an edit for `(prev_text, inserted, start, end)`, that edit replaces the native
    /// change; otherwise the native text is accepted as typing.
    pub(crate) fn native_change(
        self,
        next: String,
        rule: impl Fn(&str, &str, usize, usize) -> Option<MarkdownEdit>,
    ) {
        let reported = self.selection_reported.peek();
        self.selection_reported.set(false);
        let cur = self.selection.peek();
        let pre = if reported {
            self.prev_selection.peek()
        } else {
            cur
        };
        let pre_start = pre.ordered().0 as usize;
        let ruled = if self.composing.peek() {
            None
        } else {
            self.text.with_untracked(|prev| {
                RULE_INSERTS.iter().find_map(|ins| {
                    let hints = [cur.focus as usize, pre_start + ins.len()];
                    let (s, e) = locate_insertion(prev, &next, ins, hints)?;
                    rule(prev, ins, s, e)
                })
            })
        };
        if let Some(edit) = ruled {
            self.commit(edit);
            return;
        }
        let sel = if reported {
            cur
        } else {
            let caret = self.text.with_untracked(|prev| diff_caret(prev, &next));
            TextSelection::collapsed(to_u32(caret))
        };
        self.history.with_mut(|h| {
            h.push(
                MarkdownEdit::new(next.clone(), sel),
                MarkdownEditKind::Typing,
            );
        });
        self.text.set(next.clone());
        self.selection.set(sel);
        self.notify(next);
    }
}

/// Estimated caret after a native edit when the host did not report a selection: the end of
/// the changed region in `next`.
fn diff_caret(prev: &str, next: &str) -> usize {
    let (a, b) = (prev.as_bytes(), next.as_bytes());
    let prefix = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let max_suffix = a.len().min(b.len()) - prefix;
    let suffix = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(max_suffix)
        .take_while(|(x, y)| x == y)
        .count();
    next.floor_char_boundary(b.len() - suffix)
}
