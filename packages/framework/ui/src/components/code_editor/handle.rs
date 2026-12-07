//! Reactive [`CodeEditorHandle`], [`use_code_editor`] hooks, and pluggable [`LineTokenizer`].

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_reactive::{batch, LocalSignal, Signal};

use super::state::CodeEditorState;
use super::tokens::{CodeEditorAction, CodeEditorConfig, CodeSelection, CodeSpan};

type LineTokenizerFn = dyn Fn(usize, &str) -> Vec<CodeSpan>;

/// Pluggable per-line syntax tokenizer mapping `(line_index, line_text)` into line-relative
/// [`CodeSpan`] byte ranges (zero coupling to heavy parser crates).
#[derive(Clone)]
pub struct LineTokenizer(Rc<LineTokenizerFn>);

impl LineTokenizer {
    /// Wraps a per-line tokenization closure.
    pub fn new(f: impl Fn(usize, &str) -> Vec<CodeSpan> + 'static) -> Self {
        Self(Rc::new(f))
    }

    /// Invokes the tokenizer for `line_idx` and `line_text`.
    #[inline]
    pub fn tokenize(&self, line_idx: usize, line_text: &str) -> Vec<CodeSpan> {
        (self.0)(line_idx, line_text)
    }
}

impl<F> From<F> for LineTokenizer
where
    F: Fn(usize, &str) -> Vec<CodeSpan> + 'static,
{
    fn from(f: F) -> Self {
        Self::new(f)
    }
}

/// Copyable reactive handle owning a [`CodeEditorState`] with separate `content_rev` and
/// `cursor_rev` revision signals so cursor movement never forces full document re-reads.
#[derive(Clone, Copy)]
pub struct CodeEditorHandle {
    state: LocalSignal<Rc<RefCell<CodeEditorState>>>,
    pub(super) content_rev: Signal<u64>,
    pub(super) cursor_rev: Signal<u64>,
    pub(super) read_only: Signal<bool>,
}

/// Allocates a scope-owned [`CodeEditorHandle`] initialized with `initial` text.
pub fn use_code_editor(initial: impl Into<Arc<str>>) -> CodeEditorHandle {
    use_code_editor_with(initial, CodeEditorConfig::default())
}

/// Allocates a scope-owned [`CodeEditorHandle`] initialized with `initial` text and `config`.
pub fn use_code_editor_with(
    initial: impl Into<Arc<str>>,
    config: CodeEditorConfig,
) -> CodeEditorHandle {
    let ro = config.read_only;
    CodeEditorHandle {
        state: LocalSignal::new(Rc::new(RefCell::new(CodeEditorState::with_config(
            initial, config,
        )))),
        content_rev: Signal::new(0),
        cursor_rev: Signal::new(0),
        read_only: Signal::new(ro),
    }
}

impl CodeEditorHandle {
    #[inline]
    pub(super) fn with_state<Out>(&self, f: impl FnOnce(&CodeEditorState) -> Out) -> Out {
        let rc = self.state.with_untracked(Rc::clone);
        let borrowed = rc.borrow();
        f(&borrowed)
    }

    #[inline]
    pub(super) fn with_state_mut<Out>(&self, f: impl FnOnce(&mut CodeEditorState) -> Out) -> Out {
        let rc = self.state.with_untracked(Rc::clone);
        let mut borrowed = rc.borrow_mut();
        f(&mut borrowed)
    }

    fn bump_content(&self) {
        batch(|| {
            self.content_rev
                .set(self.content_rev.peek().wrapping_add(1));
            self.cursor_rev.set(self.cursor_rev.peek().wrapping_add(1));
        });
    }

    fn bump_cursor(&self) {
        self.cursor_rev.set(self.cursor_rev.peek().wrapping_add(1));
    }

    /// Revision signal bumped whenever document text changes.
    #[inline]
    pub fn content_rev_signal(&self) -> Signal<u64> {
        self.content_rev
    }

    /// Revision signal bumped whenever caret position or selection range changes.
    #[inline]
    pub fn cursor_rev_signal(&self) -> Signal<u64> {
        self.cursor_rev
    }

    /// Materializes full document text (subscribes to `content_rev`).
    pub fn text(&self) -> String {
        let _ = self.content_rev.get();
        self.with_state(CodeEditorState::text)
    }

    /// Materializes full document text without reactive tracking.
    pub fn text_untracked(&self) -> String {
        self.with_state(CodeEditorState::text)
    }

    /// Returns total line count (subscribes to `content_rev`).
    pub fn line_count(&self) -> usize {
        let _ = self.content_rev.get();
        self.with_state(CodeEditorState::line_count)
    }

    /// Returns the content of `line_idx` without trailing newline.
    pub fn line_str(&self, line_idx: usize) -> Option<String> {
        let _ = self.content_rev.get();
        self.with_state(|s| s.line_str(line_idx).map(std::borrow::Cow::into_owned))
    }

    /// Returns current 0-based `(line, col)` caret position (subscribes to `cursor_rev`).
    pub fn cursor_line_col(&self) -> (usize, usize) {
        let _ = self.cursor_rev.get();
        self.with_state(CodeEditorState::cursor_line_col)
    }

    /// Returns current [`CodeSelection`] (subscribes to `cursor_rev`).
    pub fn selection(&self) -> CodeSelection {
        let _ = self.cursor_rev.get();
        self.with_state(CodeEditorState::selection)
    }

    /// Returns `true` when undo is available.
    pub fn can_undo(&self) -> bool {
        let _ = self.content_rev.get();
        self.with_state(CodeEditorState::can_undo)
    }

    /// Returns `true` when redo is available.
    pub fn can_redo(&self) -> bool {
        let _ = self.content_rev.get();
        self.with_state(CodeEditorState::can_redo)
    }

    /// Replaces the entire document text and resets cursor to `(0, 0)`.
    pub fn set_text(&self, next: impl Into<Arc<str>>) {
        self.with_state_mut(|s| s.set_text(next));
        self.bump_content();
    }

    /// Sets read-only mode reactively on the editor state.
    pub fn set_read_only(&self, read_only: bool) {
        self.with_state_mut(|s| s.set_read_only(read_only));
        if self.read_only.peek() != read_only {
            self.read_only.set(read_only);
        }
    }

    /// Returns whether the editor is currently read-only (subscribes reactively).
    #[inline]
    pub fn is_read_only(&self) -> bool {
        self.read_only.get()
    }

    /// Reactive signal tracking read-only state.
    #[inline]
    pub fn read_only_signal(&self) -> Signal<bool> {
        self.read_only
    }

    /// Returns `true` when `Tab` moves focus out of the editor (WCAG 2.1.2).
    pub fn tab_moves_focus(&self) -> bool {
        self.with_state(CodeEditorState::tab_moves_focus)
    }

    /// Enables or disables Tab focus-escape mode.
    pub fn set_tab_moves_focus(&self, enabled: bool) {
        self.with_state_mut(|s| s.set_tab_moves_focus(enabled));
    }

    /// Moves the caret to 0-based `(line, col)`, optionally extending selection.
    pub fn set_cursor_line_col(&self, line: usize, col: usize, extend: bool) -> bool {
        let changed = self.with_state_mut(|s| s.set_cursor_line_col(line, col, extend));
        if changed {
            self.bump_cursor();
        }
        changed
    }

    /// Selects the entire document.
    pub fn select_all(&self) -> bool {
        let changed = self.with_state_mut(CodeEditorState::select_all);
        if changed {
            self.bump_cursor();
        }
        changed
    }

    /// Inserts `text` at the caret (replacing any active selection).
    pub fn insert_text(&self, text: &str) -> bool {
        let changed = self.with_state_mut(|s| s.insert_text(text));
        if changed {
            self.bump_content();
        }
        changed
    }

    /// Inserts a smart auto-indented newline.
    pub fn insert_newline(&self) -> bool {
        let changed = self.with_state_mut(CodeEditorState::insert_newline);
        if changed {
            self.bump_content();
        }
        changed
    }

    /// Indents the current line or selection.
    pub fn indent(&self) -> bool {
        let changed = self.with_state_mut(CodeEditorState::indent);
        if changed {
            self.bump_content();
        }
        changed
    }

    /// Outdents the current line or selection.
    pub fn outdent(&self) -> bool {
        let changed = self.with_state_mut(CodeEditorState::outdent);
        if changed {
            self.bump_content();
        }
        changed
    }

    /// Undoes the last edit step.
    pub fn undo(&self) -> bool {
        let changed = self.with_state_mut(CodeEditorState::undo);
        if changed {
            self.bump_content();
        }
        changed
    }

    /// Redoes the last undone edit step.
    pub fn redo(&self) -> bool {
        let changed = self.with_state_mut(CodeEditorState::redo);
        if changed {
            self.bump_content();
        }
        changed
    }

    /// Dispatches a keyboard event into the underlying [`CodeEditorState`].
    pub fn handle_key(
        &self,
        key: &str,
        shift: bool,
        ctrl: bool,
        alt: bool,
        meta: bool,
    ) -> CodeEditorAction {
        let action = self.with_state_mut(|s| s.handle_key(key, shift, ctrl, alt, meta));
        self.notify_key_action(action);
        action
    }

    /// Dispatches a keyboard event with an explicit monotonic millisecond timestamp.
    pub fn handle_key_at(
        &self,
        key: &str,
        shift: bool,
        ctrl: bool,
        alt: bool,
        meta: bool,
        now_ms: u64,
    ) -> CodeEditorAction {
        let action = self.with_state_mut(|s| s.handle_key_at(key, shift, ctrl, alt, meta, now_ms));
        self.notify_key_action(action);
        action
    }

    fn notify_key_action(&self, action: CodeEditorAction) {
        match action {
            CodeEditorAction::None | CodeEditorAction::TabFocusModeToggled => {}
            CodeEditorAction::CursorMoved | CodeEditorAction::SelectionChanged => {
                self.bump_cursor();
            }
            CodeEditorAction::ContentChanged => {
                self.bump_content();
            }
        }
    }
}
