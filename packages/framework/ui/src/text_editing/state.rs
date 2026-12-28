//! [`TextEditorState`]: text, selection, undo steps, and the guards every editor on a native text
//! input needs, with a controlled or uncontrolled value.

use std::rc::Rc;

use nativeview_abi::EventFlags;
use nativeview_reactive::{Callback, CopyProp, LocalSignal, create_effect, untrack};
use nativeview_text_input::{
    TextInput as TextInputTable, TextInputEvent, TextRectQuery, TextSelection, TextSelectionRect,
    text_input_selection, text_input_selection_rect,
};
use nativeview_view::{ModifierList, TypedEventModifier, WhenModifier};

use crate::components::NativeTextInput;
use crate::undo_redo::{UndoRedoKeyAction, UndoRedoStack, coalesce_key};

use super::snapshot::{TextSnapshot, caret_after_change, locate_insertion, to_u32};

/// Undo steps an editor keeps.
const MAX_UNDO_STEPS: usize = 127;

/// Coalesce key of typing. A run ends at a word boundary, not after a time.
const TYPING: u64 = coalesce_key("text_editing.typing");

/// How an edit enters the undo steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextEditKind {
    /// Native typing: joins the step before it, until whitespace is typed before the caret or
    /// another kind of edit comes between.
    Typing,
    /// A command (formatting, completion): always a step of its own.
    Command,
}

impl UndoRedoStack<TextSnapshot> {
    /// Records an edit. Typing joins its run, so that undo goes back word by word; an unchanged
    /// text only updates the selection.
    pub fn push_edit(&mut self, edit: TextSnapshot, kind: TextEditKind) {
        if self.current().text == edit.text {
            self.current_mut().selection = edit.selection;
            return;
        }
        if kind == TextEditKind::Command {
            self.push(edit);
            return;
        }
        let caret = edit.text.floor_char_boundary(edit.selection.focus as usize);
        let word_ended = edit.text[..caret].ends_with(char::is_whitespace);
        self.push_coalesced(edit, TYPING, 0);
        if word_ended {
            self.end_burst();
        }
    }
}

/// Host-inserted text that [`TextEditorState`] offers to the input rules.
const RULE_INSERTS: [&str; 3] = ["\r\n", "\n", "\t"];

/// Host insertions of a `Tab` key.
const TAB_INSERTS: &[&str] = &["\t"];
/// Host insertions of an `Enter` key.
const ENTER_INSERTS: &[&str] = &["\r\n", "\n"];

/// What a controlled parent did with an offered text.
enum Verdict {
    /// Applied as offered (or uncontrolled).
    Accept,
    /// Kept its previous value (or the editor is read-only: controlled without `on_change`).
    Reject,
    /// Applied a different (normalized / transformed) value.
    Replace(String),
}

/// Handle to the reactive state of one editor on a native text input.
///
/// The host owns the caret, IME composition, and autocorrection while the user types; the state
/// accepts what it reports ([`Self::bind`]) and pushes a text back only for edits of its own.
///
/// With a controlled value, an edit counts once the parent applied it: a rejected one is reverted
/// and leaves no undo step, a normalized one records only the parent's value. A value the parent
/// sets by itself begins the undo steps anew.
///
/// The value belongs to this editor alone. A text that other people edit as well has no single
/// value to offer and an undo history of its own (`nativeview-editor`).
#[derive(Clone, Copy)]
pub struct TextEditorState {
    text: LocalSignal<String>,
    selection: LocalSignal<TextSelection>,
    value_gen: LocalSignal<u32>,
    selection_gen: LocalSignal<u32>,
    selection_rect: LocalSignal<Option<TextSelectionRect>>,
    live_selection_rect: LocalSignal<Option<TextSelectionRect>>,
    queried_selection_rect: LocalSignal<Option<TextSelectionRect>>,
    rect_query: LocalSignal<TextRectQuery>,
    rect_query_gen: LocalSignal<u32>,
    pending_rect_query: LocalSignal<bool>,
    track_rect: LocalSignal<bool>,
    history: LocalSignal<UndoRedoStack<TextSnapshot>>,
    composing: LocalSignal<bool>,
    /// Caret kept while an arrow key navigates a list: hosts that also move the native caret
    /// report a selection right after the key, which is reverted. Cleared by any text / selection
    /// push and every native change.
    pin: LocalSignal<Option<TextSelection>>,
    /// A `Tab` / `Enter` consumed on `KeyDown`: its possible host insertions and the text before
    /// the key, so a host that inserts it anyway is reverted instead of applying it twice.
    echo: LocalSignal<Option<(&'static [&'static str], String)>>,
    external: Option<CopyProp<Option<String>>>,
    on_change: Option<Callback<String>>,
}

impl TextEditorState {
    /// Creates the state in the current scope, seeded from the controlled `external` value when
    /// present, and keeps it in sync with later external changes.
    pub fn new(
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
            selection_rect: LocalSignal::new(None),
            live_selection_rect: LocalSignal::new(None),
            queried_selection_rect: LocalSignal::new(None),
            rect_query: LocalSignal::new(TextRectQuery::LiveSelection),
            rect_query_gen: LocalSignal::new(0),
            pending_rect_query: LocalSignal::new(false),
            track_rect: LocalSignal::new(false),
            history: LocalSignal::new(
                UndoRedoStack::new(TextSnapshot::new(initial, caret))
                    .with_max_depth(MAX_UNDO_STEPS),
            ),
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

    /// Tracks and borrows the text.
    pub fn with_text<R>(self, f: impl FnOnce(&str) -> R) -> R {
        self.text.with(|t| f(t))
    }

    /// Borrows the text without tracking it.
    pub fn peek_text<R>(self, f: impl FnOnce(&str) -> R) -> R {
        self.text.with_untracked(|t| f(t))
    }

    /// Tracks and returns the selection.
    pub fn selection(self) -> TextSelection {
        self.selection.get()
    }

    /// Returns the selection without tracking it.
    pub fn peek_selection(self) -> TextSelection {
        self.selection.peek()
    }

    /// Tracks and returns the latest host-reported caret/selection bounding rect (in surface
    /// logical coordinates), updated by both live caret moves (when [`Self::enable_selection_rect`]
    /// is enabled) and matching [`Self::query_rect`] answers.
    pub fn selection_rect(self) -> Option<TextSelectionRect> {
        self.selection_rect.get()
    }

    /// Returns the latest host-reported caret/selection bounding rect without tracking it.
    pub fn peek_selection_rect(self) -> Option<TextSelectionRect> {
        self.selection_rect.peek()
    }

    /// Tracks and returns the latest live (`query_gen == 0`) caret/selection bounding rect.
    pub fn live_selection_rect(self) -> Option<TextSelectionRect> {
        self.live_selection_rect.get()
    }

    /// Tracks and returns the latest explicit [`Self::query_rect`] answer matching the current
    /// `rect_query_gen` (stale generations are ignored).
    pub fn queried_selection_rect(self) -> Option<TextSelectionRect> {
        self.queried_selection_rect.get()
    }

    /// Enables live caret/selection bounding-rect reporting from the host (safe before or after
    /// [`Self::bind`]).
    pub fn enable_selection_rect(self) -> Self {
        self.track_rect.set(true);
        self
    }

    /// Requests an explicit bounding-rect query for `query` (live caret/selection or specific
    /// UTF-8 byte offset/range, e.g. the `@` trigger offset of a mention popover). Clears any
    /// previous [`Self::queried_selection_rect`] until the new generation arrives, and subscribes
    /// `SelectionRect` only until answered unless [`Self::enable_selection_rect`] is enabled.
    pub fn query_rect(self, query: TextRectQuery) {
        self.queried_selection_rect.set(None);
        self.pending_rect_query.set(true);
        self.rect_query.set(query);
        let next = self.rect_query_gen.peek().wrapping_add(1).max(1);
        self.rect_query_gen.set(next);
    }

    /// Tracks and borrows the undo steps.
    pub fn with_history<R>(self, f: impl FnOnce(&UndoRedoStack<TextSnapshot>) -> R) -> R {
        self.history.with(f)
    }

    /// Shows a controlled value that differs from the editor text. The undo steps begin anew: this
    /// change was not made in this editor, so undoing it, or anything before it, would take back
    /// what somebody else wrote.
    fn adopt_external(self, value: String) {
        if self.text.with_untracked(|t| *t == value) {
            return;
        }
        // A pending key echo refers to the replaced text.
        self.disarm_echo();
        let sel = self.selection.peek().clamp(&value);
        self.history
            .with_mut(|h| h.reset(TextSnapshot::new(value.clone(), sel)));
        self.show(value, sel);
    }

    /// Records `text` as a command step and pushes it with `sel` to the host.
    fn adopt(self, text: String, sel: TextSelection) {
        self.history.with_mut(|h| {
            h.push_edit(TextSnapshot::new(text.clone(), sel), TextEditKind::Command);
        });
        self.show(text, sel);
    }

    fn show(self, text: String, sel: TextSelection) {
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
        let TextSnapshot { text, selection } = self.history.with_untracked(|h| h.current().clone());
        self.show(text, selection);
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
    fn apply(self, edit: TextSnapshot, kind: TextEditKind, push_host: bool) {
        let TextSnapshot { text, selection } = edit;
        self.text.set(text.clone());
        self.selection.set(selection);
        match self.offer(&text) {
            Verdict::Accept => {
                self.history
                    .with_mut(|h| h.push_edit(TextSnapshot::new(text, selection), kind));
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
    pub fn commit(self, edit: TextSnapshot) {
        self.disarm_echo();
        self.apply(edit, TextEditKind::Command, true);
    }

    /// Goes one step back or forward and restores its text and selection; a controlled parent that
    /// rejects the step keeps the history where it was.
    pub fn step(self, action: UndoRedoKeyAction) {
        let redo = action == UndoRedoKeyAction::Redo;
        let Some(TextSnapshot { text, selection }) = self
            .history
            .with_untracked(|h| if redo { h.peek_redo() } else { h.peek_undo() }.cloned())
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
    fn restore_selection(self, sel: TextSelection) {
        self.selection.set(sel);
        self.selection_gen
            .set(self.selection_gen.peek().wrapping_add(1));
    }

    /// Records a standalone host-reported selection, reverting it instead when it is the native
    /// caret move of a pinned arrow key.
    fn native_selection(self, sel: TextSelection) {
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
    pub fn pin_selection(self) {
        self.pin.set(Some(self.selection.peek()));
    }

    /// Drops the arrow-key caret pin.
    fn unpin(self) {
        if self.pin.peek().is_some() {
            self.pin.set(None);
        }
    }

    /// Drops any pending key echo.
    fn disarm_echo(self) {
        if self.echo.with_untracked(Option::is_some) {
            self.echo.set(None);
        }
    }

    /// Handles one `KeyDown` with `run`, which returns whether it consumed the key; so does this
    /// function. During an IME composition every key belongs to the host.
    ///
    /// A consumed key whose host default inserts text remembers the text before it, so a host that
    /// inserts it anyway is reverted instead of applying the key twice.
    pub fn key_down(self, key: &str, flags: EventFlags, run: impl FnOnce(Self) -> bool) -> bool {
        self.unpin();
        self.disarm_echo();
        if self.composing.peek() || flags.contains(EventFlags::COMPOSING) {
            return false;
        }
        // Only unmodified `Tab` / `Enter` insert text by host default; `Shift+Tab` moves focus and
        // `Cmd/Ctrl+Enter` submits, so those never arm the guard.
        let inserts = match key {
            "Tab" if is_unmodified(flags) => TAB_INSERTS,
            "Enter" if is_unmodified(flags) => ENTER_INSERTS,
            _ => &[],
        };
        let before = (!inserts.is_empty()).then(|| self.text.with_untracked(Clone::clone));
        let consumed = run(self);
        if consumed && let Some(before) = before {
            self.echo.set(Some((inserts, before)));
        }
        consumed
    }

    /// Connects `input` to this state: value, selection, native changes, composition, and keys.
    ///
    /// `rule` may replace a line break or tab the host inserted by itself (soft keyboards and IMEs
    /// often send no key event): it gets the text before, what was inserted (`"\n"`, `"\r\n"` or
    /// `"\t"`), and the replaced range. `on_key` handles a key and returns whether it consumed it;
    /// see [`Self::key_down`].
    ///
    /// Sets the input's value, selection, `with` list, and its composition, pointer-down, and
    /// key-down listeners; set everything else on `input` before.
    pub fn bind(
        self,
        input: NativeTextInput,
        rule: impl Fn(&str, &str, usize, usize) -> Option<TextSnapshot> + 'static,
        on_key: impl Fn(Self, &str, EventFlags) -> bool + 'static,
    ) -> NativeTextInput {
        // Change and SelectionChange are handled directly so a change and the selection the host
        // reported with it arrive together.
        let events = ModifierList::new()
            .with(TypedEventModifier::<TextInputTable> {
                event: TextInputEvent::Change,
                listener: Rc::new(move |cx| {
                    let reported = text_input_selection(cx.event());
                    self.native_change(cx.event().text().to_owned(), reported, &rule);
                }),
            })
            .with(TypedEventModifier::<TextInputTable> {
                event: TextInputEvent::SelectionChange,
                listener: Rc::new(move |cx| {
                    if let Some(sel) = text_input_selection(cx.event()) {
                        self.native_selection(sel);
                    }
                }),
            })
            .with(WhenModifier::new(
                move || self.track_rect.get() || self.pending_rect_query.get(),
                move || TypedEventModifier::<TextInputTable> {
                    event: TextInputEvent::SelectionRect,
                    listener: Rc::new(move |cx| {
                        let Some(rect) = text_input_selection_rect(cx.event()) else {
                            return;
                        };
                        if rect.query_gen != 0 {
                            // Reject stale or out-of-order answers from superseded queries.
                            if rect.query_gen != self.rect_query_gen.peek() {
                                return;
                            }
                            self.pending_rect_query.set(false);
                            self.queried_selection_rect.set(Some(rect));
                            self.selection_rect.set(Some(rect));
                        } else if self.track_rect.peek() {
                            self.live_selection_rect.set(Some(rect));
                            self.selection_rect.set(Some(rect));
                        }
                    }),
                },
            ));
        input
            .value(move || self.text.get())
            .value_gen(move || self.value_gen.get())
            .selection(move || {
                self.selection_gen.get();
                Some(self.selection.peek())
            })
            .selection_gen(move || self.selection_gen.get())
            .rect_query(move || Some(self.rect_query.get()))
            .rect_query_gen(move || self.rect_query_gen.get())
            .with(events)
            .on_composition_start(move |_: String| self.composing.set(true))
            .on_composition_end(move |_: String| self.composing.set(false))
            .on_pointer_down(Rc::new(move |_| self.unpin()))
            .on_key_down(Rc::new(move |cx| {
                let (key, flags) = (cx.event().key(), cx.event().flags());
                if self.key_down(key, flags, |s| on_key(s, key, flags)) {
                    cx.prevent_default();
                    cx.stop_propagation();
                }
            }))
    }

    /// Handles a host text change with the selection it reported alongside (if any). When the
    /// change is a single inserted `\n` / `\t` and `rule` returns an edit for
    /// `(prev_text, inserted, start, end)`, that edit replaces the native change; otherwise the
    /// native text is accepted as typing.
    fn native_change(
        self,
        next: String,
        reported: Option<TextSelection>,
        rule: &dyn Fn(&str, &str, usize, usize) -> Option<TextSnapshot>,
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
                let caret = self
                    .text
                    .with_untracked(|prev| caret_after_change(prev, &next));
                TextSelection::collapsed(to_u32(caret))
            }
        };
        self.apply(TextSnapshot::new(next, sel), TextEditKind::Typing, false);
    }
}

/// Whether no modifier key is held.
pub(super) fn is_unmodified(flags: EventFlags) -> bool {
    !flags.intersects(
        EventFlags::MOD_META
            .union(EventFlags::MOD_CTRL)
            .union(EventFlags::MOD_ALT)
            .union(EventFlags::MOD_SHIFT),
    )
}
