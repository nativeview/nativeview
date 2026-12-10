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

/// Host insertions of a `Tab` key.
pub(crate) const TAB_INSERTS: &[&str] = &["\t"];
/// Host insertions of an `Enter` key.
pub(crate) const ENTER_INSERTS: &[&str] = &["\r\n", "\n"];

/// What a controlled parent did with an offered text.
enum Verdict {
    /// Applied as offered (or uncontrolled).
    Accept,
    /// Kept its previous value (or the editor is read-only: controlled without `on_change`).
    Reject,
    /// Applied a different (normalized / transformed) value.
    Replace(String),
}

/// Copyable handle to one editor's reactive state.
#[derive(Clone, Copy)]
pub(crate) struct EditorState {
    pub text: LocalSignal<String>,
    pub selection: LocalSignal<TextSelection>,
    pub value_gen: LocalSignal<u32>,
    pub selection_gen: LocalSignal<u32>,
    pub history: LocalSignal<MarkdownEditorHistory>,
    pub composing: LocalSignal<bool>,
    /// Caret kept while an `@mention` arrow key navigates the list: hosts that also move the
    /// native caret report a selection right after the key, which is reverted. Cleared by any
    /// text / selection push and every native change.
    pin: LocalSignal<Option<TextSelection>>,
    /// A `Tab` / `Enter` consumed on `KeyDown`: its possible host insertions and the text before
    /// the key, so a host that inserts it anyway is reverted instead of applying it twice.
    echo: LocalSignal<Option<(&'static [&'static str], String)>>,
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
            value_gen: LocalSignal::new(0),
            selection_gen: LocalSignal::new(0),
            history: LocalSignal::new(MarkdownEditorHistory::new(initial)),
            composing: LocalSignal::new(false),
            pin: LocalSignal::new(None),
            echo: LocalSignal::new(None),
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

    /// Applies a controlled value that differs from the editor text as an undoable command.
    fn adopt_external(self, value: String) {
        if self.text.with_untracked(|t| *t == value) {
            return;
        }
        // A pending key echo refers to the replaced text.
        self.disarm_echo();
        let sel = self.selection.peek().clamp(&value);
        self.adopt(value, sel);
    }

    /// Records `text` as a command step and pushes it with `sel` to the host.
    fn adopt(self, text: String, sel: TextSelection) {
        self.history.with_mut(|h| {
            h.push(
                MarkdownEdit::new(text.clone(), sel),
                MarkdownEditKind::Command,
            );
        });
        self.text.set(text);
        self.selection.set(sel);
        self.bump();
    }

    fn bump(self) {
        self.unpin();
        self.value_gen.set(self.value_gen.peek().wrapping_add(1));
        self.selection_gen
            .set(self.selection_gen.peek().wrapping_add(1));
    }

    /// Shows the current history entry again (after a rejected edit).
    fn rollback(self) {
        let MarkdownEdit { text, selection } = self.history.with_untracked(|h| h.current().clone());
        self.text.set(text);
        self.selection.set(selection);
        self.bump();
    }

    /// Emits `on_change` with the (already shown) `text` and reports what a controlled parent
    /// made of it. The history's current entry still holds the previous value.
    fn offer(self, text: &str) -> Verdict {
        if let Some(cb) = self.on_change {
            let _ = cb.try_call(text.to_owned());
        }
        let Some(value) = self.external.and_then(|ext| untrack(|| ext.get())) else {
            return Verdict::Accept;
        };
        if value == text {
            Verdict::Accept
        } else if self.history.with_untracked(|h| h.current().text == value) {
            Verdict::Reject
        } else {
            Verdict::Replace(value)
        }
    }

    /// Shows `edit`, offers it to the parent, and records only what the parent accepted: a
    /// rejected edit leaves no history entry, a replaced one records just the parent's value.
    /// `push_host` re-sends an accepted edit to the host (commands; typing is already there).
    fn apply(self, edit: MarkdownEdit, kind: MarkdownEditKind, push_host: bool) {
        let MarkdownEdit { text, selection } = edit;
        self.text.set(text.clone());
        self.selection.set(selection);
        match self.offer(&text) {
            Verdict::Accept => {
                self.history
                    .with_mut(|h| h.push(MarkdownEdit::new(text, selection), kind));
                if push_host {
                    self.bump();
                }
            }
            Verdict::Reject => self.rollback(),
            Verdict::Replace(value) => {
                let sel = selection.clamp(&value);
                self.adopt(value, sel);
            }
        }
    }

    /// Records `edit` as an Undo step, pushes text + selection to the host, and notifies.
    pub(crate) fn commit(self, edit: MarkdownEdit) {
        self.disarm_echo();
        self.apply(edit, MarkdownEditKind::Command, true);
    }

    /// Applies a formatting action at the current selection.
    pub(crate) fn format(self, action: MarkdownFormatAction) {
        let edit = self
            .text
            .with_untracked(|t| apply_markdown_format(t, self.selection.peek(), action));
        self.commit(edit);
    }

    /// Steps the history backward (`redo == false`) or forward, restoring text and selection;
    /// a controlled parent that rejects the step keeps the history where it was.
    pub(crate) fn undo_redo(self, redo: bool) {
        let Some(MarkdownEdit { text, selection }) =
            self.history.with_untracked(|h| h.peek_step(redo).cloned())
        else {
            return;
        };
        self.text.set(text.clone());
        self.selection.set(selection);
        let verdict = self.offer(&text);
        if matches!(verdict, Verdict::Reject) {
            self.rollback();
            return;
        }
        self.history.with_mut(|h| {
            if redo {
                h.redo();
            } else {
                h.undo();
            }
        });
        match verdict {
            Verdict::Replace(value) => {
                let sel = selection.clamp(&value);
                self.adopt(value, sel);
            }
            _ => self.bump(),
        }
    }

    /// Pushes `sel` back to the host without changing the text.
    pub(crate) fn restore_selection(self, sel: TextSelection) {
        self.selection.set(sel);
        self.selection_gen
            .set(self.selection_gen.peek().wrapping_add(1));
    }

    /// Records a standalone host-reported selection, reverting it instead when it is the native
    /// caret move of a pinned `@mention` arrow key.
    pub(crate) fn native_selection(self, sel: TextSelection) {
        if let Some(pin) = self.pin.peek() {
            self.pin.set(None);
            if sel != pin {
                self.restore_selection(pin);
            }
            return;
        }
        self.selection.set(sel);
    }

    /// Pins the current selection against the host caret move of a list-navigation key.
    pub(crate) fn pin_selection(self) {
        self.pin.set(Some(self.selection.peek()));
    }

    /// Drops the arrow-key caret pin.
    pub(crate) fn unpin(self) {
        if self.pin.peek().is_some() {
            self.pin.set(None);
        }
    }

    /// Starts a `KeyDown`: drops the caret pin and any pending key echo.
    pub(crate) fn key_down(self) {
        self.unpin();
        self.disarm_echo();
    }

    /// Drops any pending key echo.
    fn disarm_echo(self) {
        if self.echo.with_untracked(Option::is_some) {
            self.echo.set(None);
        }
    }

    /// Runs the `KeyDown` handler `edit` (returns whether it consumed the key). A consumed key
    /// whose host default would insert one of `inserts` remembers the pre-key text, so a host
    /// that inserts it anyway is reverted instead of applying the key twice.
    pub(crate) fn key_command(
        self,
        inserts: &'static [&'static str],
        edit: impl FnOnce(Self) -> bool,
    ) -> bool {
        let before = (!inserts.is_empty()).then(|| self.text.with_untracked(Clone::clone));
        let consumed = edit(self);
        if consumed && let Some(before) = before {
            self.echo.set(Some((inserts, before)));
        }
        consumed
    }

    /// Handles a host text change with the selection it reported alongside (if any). When the
    /// change is a single inserted `\n` / `\t` and `rule` returns an edit for
    /// `(prev_text, inserted, start, end)`, that edit replaces the native change; otherwise the
    /// native text is accepted as typing.
    pub(crate) fn native_change(
        self,
        next: String,
        reported: Option<TextSelection>,
        rule: impl Fn(&str, &str, usize, usize) -> Option<MarkdownEdit>,
    ) {
        self.unpin();
        let pre = self.selection.peek();
        let pre_start = pre.ordered().0 as usize;
        let caret_hint = |ins: &str| reported.map_or(pre_start + ins.len(), |s| s.focus as usize);
        let echo = if self.echo.with_untracked(Option::is_some) {
            self.echo.with_mut(Option::take)
        } else {
            None
        };
        if let Some((inserts, before)) = echo {
            let echoed = inserts.iter().any(|ins| {
                let hints = [caret_hint(ins), pre_start + ins.len()];
                locate_insertion(&before, &next, ins, hints).is_some()
                    || self
                        .text
                        .with_untracked(|t| locate_insertion(t, &next, ins, hints).is_some())
            });
            if echoed {
                self.bump();
                return;
            }
        }
        let ruled = if self.composing.peek() {
            None
        } else {
            self.text.with_untracked(|prev| {
                RULE_INSERTS.iter().find_map(|ins| {
                    let hints = [caret_hint(ins), pre_start + ins.len()];
                    let (s, e) = locate_insertion(prev, &next, ins, hints)?;
                    rule(prev, ins, s, e)
                })
            })
        };
        if let Some(edit) = ruled {
            self.commit(edit);
            return;
        }
        let sel = match reported {
            Some(sel) => sel.clamp(&next),
            None => {
                let caret = self.text.with_untracked(|prev| diff_caret(prev, &next));
                TextSelection::collapsed(to_u32(caret))
            }
        };
        self.apply(
            MarkdownEdit::new(next, sel),
            MarkdownEditKind::Typing,
            false,
        );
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
