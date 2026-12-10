//! Keyboard-navigable `@mention` suggestion listbox for [`super::MarkdownInput`].

use std::rc::Rc;

use nativeview_reactive::{LocalSignal, Memo};
use nativeview_style::StyleSpec;
use nativeview_tables::tables::{AriaRole, AriaTriState, Interaction};
use nativeview_text_input::TextSelection;
use nativeview_view::{AnyView, AriaProps, Match, Node, Text, View, table_fn};

use super::MarkdownMentionProvider;
use super::edit::MarkdownEdit;
use super::mention::{active_mention_query, apply_mention_completion};
use super::state::EditorState;

/// Keyboard navigation state of the suggestion list, keyed by the `@query` it belongs to
/// (`at` byte index + caret) so a new query starts at the first item and un-dismisses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct MentionNav {
    at: usize,
    caret: usize,
    index: usize,
    dismissed: bool,
}

/// An open suggestion list for the `@query` at `at..caret`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MentionMatch {
    pub at: usize,
    pub caret: usize,
    pub items: Vec<String>,
    pub active: usize,
}

/// `@mention` provider plus navigation state.
#[derive(Clone)]
pub(crate) struct Mentions {
    provider: MarkdownMentionProvider,
    nav: LocalSignal<MentionNav>,
    /// Caret to keep while an arrow key navigates the list: hosts that also move the native
    /// caret report a selection right after the key, which is reverted.
    arrow_pin: LocalSignal<Option<TextSelection>>,
    /// The open suggestion list at the editor caret (one provider call per text / caret change).
    open: Memo<Option<MentionMatch>>,
}

impl Mentions {
    pub(crate) fn new(provider: MarkdownMentionProvider, state: EditorState) -> Self {
        let nav = LocalSignal::new(MentionNav::default());
        let p = Rc::clone(&provider);
        let open = Memo::new(move || {
            let sel = state.selection.get();
            if !sel.is_collapsed() {
                return None;
            }
            let nav = nav.get();
            state
                .text
                .with(|t| matched_at(&p, t, sel.focus as usize, nav))
        });
        Self {
            provider,
            nav,
            arrow_pin: LocalSignal::new(None),
            open,
        }
    }

    /// Reactive open suggestion list at the editor's caret.
    pub(crate) fn matched(&self) -> Option<MentionMatch> {
        self.open.get()
    }

    /// The completion for an `Enter` / `Tab` inserted at caret `s` of `prev`, when the list is
    /// open there.
    pub(crate) fn complete_inserted(&self, prev: &str, s: usize, e: usize) -> Option<MarkdownEdit> {
        if s != e {
            return None;
        }
        let m = matched_at(&self.provider, prev, s, self.nav.peek())?;
        Some(apply_mention_completion(
            prev,
            m.at,
            m.caret,
            &m.items[m.active],
        ))
    }

    /// Handles `ArrowDown` / `ArrowUp` (wrapping) and `Escape` while the list is open;
    /// returns `true` when the key was consumed.
    pub(crate) fn handle_key(&self, state: EditorState, key: &str) -> bool {
        let Some(m) = self.open.peek() else {
            return false;
        };
        let len = m.items.len();
        let mut nav = MentionNav {
            at: m.at,
            caret: m.caret,
            index: m.active,
            dismissed: false,
        };
        match key {
            "ArrowDown" => nav.index = (m.active + 1) % len,
            "ArrowUp" => nav.index = (m.active + len - 1) % len,
            "Escape" => nav.dismissed = true,
            _ => return false,
        }
        if key != "Escape" {
            self.arrow_pin.set(Some(state.selection.peek()));
        }
        self.nav.set(nav);
        true
    }

    /// Drops the arrow-key caret pin (any other key, pointer down, or text change).
    pub(crate) fn unpin(&self) {
        if self.arrow_pin.peek().is_some() {
            self.arrow_pin.set(None);
        }
    }

    /// Reverts a host caret move caused by a list-navigation arrow key; returns `true` when
    /// `sel` was absorbed.
    pub(crate) fn absorb_selection(&self, state: EditorState, sel: TextSelection) -> bool {
        let Some(pin) = self.arrow_pin.peek() else {
            return false;
        };
        self.arrow_pin.set(None);
        if sel != pin {
            state.restore_selection(pin);
        }
        true
    }

    fn pick(state: EditorState, m: &MentionMatch, handle: &str) {
        let edit = state
            .text
            .with_untracked(|t| apply_mention_completion(t, m.at, m.caret, handle));
        state.commit(edit);
    }
}

/// The open suggestion list for `text` with the caret at `caret` (`None` when there is no query,
/// no suggestion, or the list was dismissed with `Escape`).
fn matched_at(
    provider: &MarkdownMentionProvider,
    text: &str,
    caret: usize,
    nav: MentionNav,
) -> Option<MentionMatch> {
    let (at, query) = active_mention_query(text, caret)?;
    let items = provider(query);
    let same = nav.at == at && nav.caret == caret;
    if items.is_empty() || (same && nav.dismissed) {
        return None;
    }
    let active = if same { nav.index % items.len() } else { 0 };
    Some(MentionMatch {
        at,
        caret,
        items,
        active,
    })
}

/// Stable DOM id of suggestion `index` for `aria-activedescendant`.
pub(crate) fn option_id(prefix: &str, index: usize) -> String {
    format!("{prefix}-mention-opt-{index}")
}

/// Renders the suggestion listbox (`role="listbox"` of `role="option"` rows).
pub(crate) fn mention_listbox(
    mentions: Mentions,
    state: EditorState,
    prefix: Rc<str>,
    class: impl Fn() -> StyleSpec + Clone + 'static,
    option_class: impl Fn(bool) -> StyleSpec + Clone + 'static,
) -> impl View {
    let m2 = mentions.clone();
    Match::new(
        move || m2.matched(),
        move |open: &Option<MentionMatch>| {
            let Some(m) = open.clone() else {
                return AnyView::empty();
            };
            let m = Rc::new(m);
            let rows: Vec<AnyView> = m
                .items
                .iter()
                .enumerate()
                .map(|(i, handle)| {
                    let active = i == m.active;
                    let (m_row, handle_row) = (Rc::clone(&m), handle.clone());
                    let option_class = option_class.clone();
                    AnyView::new(
                        Node::new()
                            .debug_id(option_id(&prefix, i))
                            .test_id(format!("{prefix}-mention-{handle}"))
                            .data_slot("md-input-mention-option")
                            .aria(AriaProps::new().role(AriaRole::Option).selected(Some(
                                if active {
                                    AriaTriState::True
                                } else {
                                    AriaTriState::False
                                },
                            )))
                            .with(table_fn(|tx, n| {
                                tx.edit::<Interaction>(n).keep_focus_on_press(true);
                            }))
                            .class(move || option_class(active))
                            .on_press(move |_| Mentions::pick(state, &m_row, &handle_row))
                            .child(Text(format!("@{handle}"))),
                    )
                })
                .collect();
            let cls = class.clone();
            AnyView::new(
                Node::new()
                    .debug_id(format!("{prefix}-mentions"))
                    .test_id(format!("{prefix}-mentions"))
                    .data_slot("md-input-mentions")
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::ListBox)
                            .label("Mention suggestions"),
                    )
                    .class(cls)
                    .children(rows),
            )
        },
    )
}

/// `aria-activedescendant` for the editor while the list is open.
pub(crate) fn active_descendant(mentions: &Mentions, prefix: &str) -> Option<String> {
    mentions.matched().map(|m| option_id(prefix, m.active))
}
