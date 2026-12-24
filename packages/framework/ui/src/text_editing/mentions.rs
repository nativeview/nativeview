//! `@mention` query detection ([`active_mention_query`]) and completion
//! ([`apply_mention_completion`]), plus the keyboard-navigable suggestion list ([`Mentions`]) of
//! an editor.

use std::rc::Rc;

use nativeview_abi::{EventFlags, InteractionEvent, NV_POINTER_TYPE_TOUCH, xxh64};
use nativeview_reactive::{LocalSignal, Memo, create_effect, untrack};
use nativeview_style::StyleSpec;
use nativeview_tables::tables::{AriaRole, AriaTriState, Interaction};
use nativeview_text_input::TextSelection;
use nativeview_view::{AnyView, AriaProps, Match, Node, Text, View, table_fn};

use super::snapshot::{TextSnapshot, to_u32};
use super::state::{TextEditorState, is_unmodified};

/// Suggestion provider invoked with the active `@mention` query (without leading `@`).
pub type MentionProvider = Rc<dyn Fn(&str) -> Vec<String>>;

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
) -> TextSnapshot {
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
    TextSnapshot::new(out, TextSelection::collapsed(caret))
}

/// Identity of an `@query`: its `@` byte index and the `xxh64` of the query text.
type QueryKey = (usize, u64);

/// The `@query` at a collapsed caret with its suggestions (`at..caret` is the query range): the
/// identity of an open listbox, which remounts only when this changes (never on the active option).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Suggestions {
    key: QueryKey,
    at: usize,
    caret: usize,
    items: Vec<String>,
}

/// Runs `provider` for the `@query` at `sel` in `text`.
fn suggestions(provider: &MentionProvider, text: &str, sel: TextSelection) -> Option<Suggestions> {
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

/// An open suggestion list and its active (highlighted) option.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MentionMatch {
    list: Suggestions,
    active: usize,
}

/// The open list for `found` under `nav` (`None` without suggestions or when dismissed).
fn open_list(found: &Suggestions, nav: MentionNav) -> Option<MentionMatch> {
    let same = nav.key == Some(found.key);
    if found.items.is_empty() || (same && nav.dismissed) {
        return None;
    }
    Some(MentionMatch {
        list: found.clone(),
        active: if same {
            nav.index % found.items.len()
        } else {
            0
        },
    })
}

/// Names of the parts [`Mentions::listbox`] renders.
#[derive(Debug, Clone)]
pub struct MentionListNames {
    /// Prefix of the list's and the options' debug and test ids.
    pub id_prefix: Rc<str>,
    /// `data-slot` of the list.
    pub list_slot: &'static str,
    /// `data-slot` of an option.
    pub option_slot: &'static str,
}

/// The `@mention` suggestions at an editor's caret and which of them is active.
#[derive(Clone)]
pub struct Mentions {
    provider: MentionProvider,
    nav: LocalSignal<MentionNav>,
    /// The open suggestion list at the editor caret.
    open: Memo<Option<MentionMatch>>,
    /// `open` without its active option: the listbox's mount key.
    list: Memo<Option<Suggestions>>,
    /// Index of the active option while the list is open.
    active: Memo<Option<usize>>,
}

impl Mentions {
    /// Creates the suggestions of `state` in the current scope.
    pub fn new(provider: MentionProvider, state: TextEditorState) -> Self {
        let nav = LocalSignal::new(MentionNav::default());
        let p = Rc::clone(&provider);
        // One provider call per text / caret change; navigation keys only re-derive `open`.
        let found = Memo::new(move || {
            let sel = state.selection();
            state.with_text(|t| suggestions(&p, t, sel))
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
        let list = Memo::new(move || open.with(|o| o.as_ref().map(|m| m.list.clone())));
        let active = Memo::new(move || open.with(|o| o.as_ref().map(|m| m.active)));
        Self {
            provider,
            nav,
            open,
            list,
            active,
        }
    }

    /// Reactive: whether the suggestion list is open at the editor's caret.
    pub fn is_open(&self) -> bool {
        self.active.with(Option::is_some)
    }

    /// The completion for an `Enter` / `Tab` the host inserted at caret `s` of `prev` without a
    /// key event (soft keyboards), when the list is open there.
    pub fn complete_inserted(&self, prev: &str, s: usize, e: usize) -> Option<TextSnapshot> {
        let sel = TextSelection::new(to_u32(s), to_u32(e));
        let found = suggestions(&self.provider, prev, sel)?;
        let m = open_list(&found, self.nav.peek())?;
        Some(apply_mention_completion(
            prev,
            m.list.at,
            m.list.caret,
            &m.list.items[m.active],
        ))
    }

    /// Handles an unmodified `ArrowDown` / `ArrowUp` (wrapping), `Escape`, and `Enter` / `Tab`
    /// (completes the active item) while the list is open; returns `true` when consumed.
    pub fn handle_key(&self, state: TextEditorState, key: &str, flags: EventFlags) -> bool {
        if !is_unmodified(flags) {
            return false;
        }
        let Some(m) = self.open.peek() else {
            return false;
        };
        let len = m.list.items.len();
        let mut nav = MentionNav {
            key: Some(m.list.key),
            index: m.active,
            dismissed: false,
        };
        match key {
            "ArrowDown" => nav.index = (m.active + 1) % len,
            "ArrowUp" => nav.index = (m.active + len - 1) % len,
            "Escape" => nav.dismissed = true,
            "Enter" | "Tab" => {
                Self::pick(state, &m.list, &m.list.items[m.active]);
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

    /// Makes `index` of the open list the active option: the pointer and the arrow keys move one
    /// highlight (and `aria-activedescendant`), never two.
    fn set_active(&self, index: usize) {
        let key = untrack(|| {
            self.open
                .with(|o| o.as_ref().filter(|m| m.active != index).map(|m| m.list.key))
        });
        if let Some(key) = key {
            self.nav.set(MentionNav {
                key: Some(key),
                index,
                dismissed: false,
            });
        }
    }

    fn pick(state: TextEditorState, m: &Suggestions, handle: &str) {
        let edit = state.peek_text(|t| apply_mention_completion(t, m.at, m.caret, handle));
        state.commit(edit);
    }

    /// Renders the suggestion listbox (`role="listbox"` of `role="option"` rows). It remounts only
    /// when the query or its items change: moving the active option (arrow keys, mouse hover) only
    /// updates each row's `aria-selected` and class, so a press in progress is never torn down.
    pub fn listbox<C, O>(
        &self,
        state: TextEditorState,
        names: MentionListNames,
        class: C,
        option_class: O,
    ) -> impl View + use<C, O>
    where
        C: Fn() -> StyleSpec + Clone + 'static,
        O: Fn(bool) -> StyleSpec + Clone + 'static,
    {
        let mentions = self.clone();
        let list = mentions.list;
        Match::new(
            move || list.get(),
            move |open: &Option<Suggestions>| {
                let Some(m) = open.clone() else {
                    return AnyView::empty();
                };
                let m = Rc::new(m);
                let rows: Vec<AnyView> = m
                    .items
                    .iter()
                    .enumerate()
                    .map(|(i, handle)| {
                        let active = mentions.active;
                        let is_active = move || active.get() == Some(i);
                        let (m_row, handle_row) = (Rc::clone(&m), handle.clone());
                        let mentions_hover = mentions.clone();
                        let option_class = option_class.clone();
                        AnyView::new(
                            Node::new()
                                .debug_id(option_id(&names.id_prefix, i))
                                .test_id(format!("{}-mention-{handle}", names.id_prefix))
                                .data_slot(names.option_slot)
                                .aria(AriaProps::new().role(AriaRole::Option).selected(move || {
                                    Some(if is_active() {
                                        AriaTriState::True
                                    } else {
                                        AriaTriState::False
                                    })
                                }))
                                .with(table_fn(|tx, n| {
                                    tx.edit::<Interaction>(n).keep_focus_on_press(true);
                                }))
                                .class(move || option_class(is_active()))
                                .on_pointer(InteractionEvent::PointerEnter, move |cx| {
                                    // A touch has no hover: its enter precedes the tap itself.
                                    if cx.event().pointer_type() != NV_POINTER_TYPE_TOUCH {
                                        mentions_hover.set_active(i);
                                    }
                                })
                                .on_press(move |_| Mentions::pick(state, &m_row, &handle_row))
                                .child(Text(format!("@{handle}"))),
                        )
                    })
                    .collect();
                let cls = class.clone();
                AnyView::new(
                    Node::new()
                        .debug_id(list_id(&names.id_prefix))
                        .test_id(list_id(&names.id_prefix))
                        .data_slot(names.list_slot)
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

    /// `aria-activedescendant` of the editor while the list is open.
    pub fn active_descendant(&self, id_prefix: &str) -> Option<String> {
        self.active.get().map(|i| option_id(id_prefix, i))
    }

    /// `aria-controls` of the editor while the list is open.
    pub fn controls(&self, id_prefix: &str) -> Option<String> {
        self.is_open().then(|| list_id(id_prefix))
    }
}

/// Stable DOM id of the suggestion list.
fn list_id(prefix: &str) -> String {
    format!("{prefix}-mentions")
}

/// Stable DOM id of suggestion `index`.
fn option_id(prefix: &str, index: usize) -> String {
    format!("{prefix}-mention-opt-{index}")
}
