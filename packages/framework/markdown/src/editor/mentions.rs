//! `@mention` query detection ([`active_mention_query`]) and completion
//! ([`apply_mention_completion`]), plus the keyboard-navigable suggestion listbox of
//! [`super::MarkdownInput`].

use std::rc::Rc;

use nativeview_hash::xxh64;
use nativeview_reactive::{LocalSignal, Memo, create_effect};
use nativeview_style::StyleSpec;
use nativeview_abi::InteractionEvent;
use nativeview_tables::tables::{AriaRole, AriaTriState, Interaction};
use nativeview_text_input::TextSelection;
use nativeview_view::{AnyView, AriaProps, Match, Node, Text, View, table_fn};

use super::MarkdownMentionProvider;
use super::edit::{MarkdownEdit, to_u32};
use super::state::EditorState;

/// Detects an active `@mention` query ending at `cursor`, returning `(at_byte_index, query)`.
///
/// Only triggers when `@` sits at the start of the buffer or after whitespace / opening
/// punctuation, and the query contains only handle characters (alphanumeric, `_`, `-`, `.`).
#[must_use]
pub fn active_mention_query(text: &str, cursor: usize) -> Option<(usize, &str)> {
    let end = text.floor_char_boundary(cursor.min(text.len()));
    let before = &text[..end];
    let at_idx = before.rfind('@')?;
    let query = &before[at_idx + 1..];
    if !query
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        return None;
    }
    if at_idx > 0 {
        let prev = before[..at_idx].chars().next_back()?;
        if !(prev.is_whitespace() || matches!(prev, '(' | '[' | '{' | '>' | ':')) {
            return None;
        }
    }
    Some((at_idx, query))
}

/// Replaces the `@query` spanning `at_byte_index..cursor` with `@handle ` and places the caret
/// after the trailing space.
#[must_use]
pub fn apply_mention_completion(
    text: &str,
    at_byte_index: usize,
    cursor: usize,
    handle: &str,
) -> MarkdownEdit {
    let start = text.floor_char_boundary(at_byte_index.min(text.len()));
    let end = text.floor_char_boundary(cursor.min(text.len())).max(start);
    let clean = handle.trim().trim_start_matches('@');
    let mut out = String::with_capacity(text.len() + clean.len() + 2);
    out.push_str(&text[..start]);
    out.push('@');
    out.push_str(clean);
    out.push(' ');
    let caret = to_u32(out.len());
    out.push_str(&text[end..]);
    MarkdownEdit::new(out, TextSelection::collapsed(caret))
}

/// Identity of an `@query`: its `@` byte index and the `xxh64` of the query text.
type QueryKey = (usize, u64);

/// The `@query` at a collapsed caret with its suggestions (`at..caret` is the query range).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Suggestions {
    key: QueryKey,
    at: usize,
    caret: usize,
    items: Vec<String>,
}

/// Runs `provider` for the `@query` at `sel` in `text`.
fn suggestions(
    provider: &MarkdownMentionProvider,
    text: &str,
    sel: TextSelection,
) -> Option<Suggestions> {
    if !sel.is_collapsed() {
        return None;
    }
    let (at, query) = active_mention_query(text, sel.focus as usize)?;
    Some(Suggestions {
        key: (at, xxh64(query.as_bytes(), 0)),
        at,
        caret: at + 1 + query.len(),
        items: provider(query),
    })
}

/// Keyboard navigation state of the suggestion list for the query `key`; reset to the first
/// item (not dismissed) whenever the query text changes or disappears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct MentionNav {
    key: Option<QueryKey>,
    index: usize,
    dismissed: bool,
}

/// An open suggestion list for the `@query` at `at..caret`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MentionMatch {
    key: QueryKey,
    pub at: usize,
    pub caret: usize,
    pub items: Vec<String>,
    pub active: usize,
}

/// The open list for `found` under `nav` (`None` without suggestions or when dismissed).
fn open_list(found: &Suggestions, nav: MentionNav) -> Option<MentionMatch> {
    let same = nav.key == Some(found.key);
    if found.items.is_empty() || (same && nav.dismissed) {
        return None;
    }
    Some(MentionMatch {
        key: found.key,
        at: found.at,
        caret: found.caret,
        items: found.items.clone(),
        active: if same {
            nav.index % found.items.len()
        } else {
            0
        },
    })
}

/// `@mention` provider plus navigation state.
#[derive(Clone)]
pub(crate) struct Mentions {
    provider: MarkdownMentionProvider,
    nav: LocalSignal<MentionNav>,
    /// The open suggestion list at the editor caret.
    open: Memo<Option<MentionMatch>>,
}

impl Mentions {
    pub(crate) fn new(provider: MarkdownMentionProvider, state: EditorState) -> Self {
        let nav = LocalSignal::new(MentionNav::default());
        let p = Rc::clone(&provider);
        // One provider call per text / caret change; navigation keys only re-derive `open`.
        let found = Memo::new(move || {
            let sel = state.selection.get();
            state.text.with(|t| suggestions(&p, t, sel))
        });
        create_effect(move || {
            let key = found.with(|f| f.as_ref().map(|f| f.key));
            if nav.peek().key != key {
                nav.set(MentionNav {
                    key,
                    ..MentionNav::default()
                });
            }
        });
        let open = Memo::new(move || {
            let nav = nav.get();
            found.with(|f| f.as_ref().and_then(|f| open_list(f, nav)))
        });
        Self {
            provider,
            nav,
            open,
        }
    }

    /// Reactive open suggestion list at the editor's caret.
    pub(crate) fn matched(&self) -> Option<MentionMatch> {
        self.open.get()
    }

    /// The completion for an `Enter` / `Tab` the host inserted at caret `s` of `prev` without a
    /// key event (soft keyboards), when the list is open there.
    pub(crate) fn complete_inserted(&self, prev: &str, s: usize, e: usize) -> Option<MarkdownEdit> {
        let sel = TextSelection::new(to_u32(s), to_u32(e));
        let found = suggestions(&self.provider, prev, sel)?;
        let m = open_list(&found, self.nav.peek())?;
        Some(apply_mention_completion(
            prev,
            m.at,
            m.caret,
            &m.items[m.active],
        ))
    }

    /// Handles an unmodified `ArrowDown` / `ArrowUp` (wrapping), `Escape`, and `Enter` / `Tab`
    /// (completes the active item) while the list is open; returns `true` when consumed.
    pub(crate) fn handle_key(&self, state: EditorState, key: &str) -> bool {
        let Some(m) = self.open.peek() else {
            return false;
        };
        let len = m.items.len();
        let mut nav = MentionNav {
            key: Some(m.key),
            index: m.active,
            dismissed: false,
        };
        match key {
            "ArrowDown" => nav.index = (m.active + 1) % len,
            "ArrowUp" => nav.index = (m.active + len - 1) % len,
            "Escape" => nav.dismissed = true,
            "Enter" | "Tab" => {
                Self::pick(state, &m, &m.items[m.active]);
                return true;
            }
            _ => return false,
        }
        if key != "Escape" {
            state.pin_selection();
        }
        self.nav.set(nav);
        true
    }

    /// Makes `index` of the open list `m` the active option: the pointer and the arrow keys
    /// move one highlight (and `aria-activedescendant`), never two.
    fn set_active(&self, m: &MentionMatch, index: usize) {
        if m.active != index {
            self.nav.set(MentionNav {
                key: Some(m.key),
                index,
                dismissed: false,
            });
        }
    }

    fn pick(state: EditorState, m: &MentionMatch, handle: &str) {
        let edit = state
            .text
            .with_untracked(|t| apply_mention_completion(t, m.at, m.caret, handle));
        state.commit(edit);
    }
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
                    let (m_hover, mentions_hover) = (Rc::clone(&m), mentions.clone());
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
                            .on_pointer(InteractionEvent::PointerEnter, move |_| {
                                mentions_hover.set_active(&m_hover, i);
                            })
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
