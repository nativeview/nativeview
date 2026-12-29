//! Suggestions: proposed units that everybody sees and that wait for a decision
//! (`Editor::suggest`, `Editor::accept`, `Editor::decline`, `Editor::withdraw`).

mod read;
mod write;

use nativeview_crdt::PeerId;
use nativeview_crdt::text::{IdSpan, PassageState};
use nativeview_sync::{StateKey, Step, SyncClient, SyncDoc};

use crate::editor::Editor;
use crate::error::EditorError;
use crate::log::{Id, SegmentId};
use crate::replace::Passage;
use crate::rich::RichText;
use crate::transaction::Transaction;

pub(crate) use read::{read_suggestions, refresh_suggestion_states_for_text};

use write::{accept_part, check_edit, find_parts, part_about, proposal_texts, write_part};

/// One change to suggest.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    /// Replace a passage.
    Rewrite {
        /// The passage as the author of the suggestion saw it.
        passage: Passage,
        /// What to write instead.
        text: RichText,
    },
    /// Insert blocks.
    Insert {
        /// The block in front of them, or `None` for the start of the document.
        after: Option<SegmentId>,
        /// Kind and text of each.
        blocks: Vec<(String, RichText)>,
    },
    /// Remove a block with its text.
    Remove {
        /// The block.
        block: SegmentId,
    },
    /// Give a block another kind.
    SetKind {
        /// The block.
        block: SegmentId,
        /// The kind.
        kind: String,
    },
}

/// Several changes somebody suggested together. Each part is its own proposed unit and is decided
/// by its [`SuggestedPart::id`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// Names the suggestion (the unit id of its first part).
    pub id: Id,
    /// Its parts, in the order they were given.
    pub parts: Vec<SuggestedPart>,
}

impl Suggestion {
    /// Who suggested it.
    pub fn author(&self) -> PeerId {
        PeerId(self.id.peer)
    }
}

/// One change of a [`Suggestion`], backed by one proposed unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestedPart {
    /// Unit id that names this part (pass to [`Editor::accept`], [`Editor::decline`],
    /// [`Editor::withdraw`]).
    pub id: Id,
    /// What it would do.
    pub edit: SuggestedEdit,
    /// What was decided.
    pub status: SuggestionStatus,
    /// Whether the passage, block kind, or anchor block is still as the author saw it.
    pub state: PassageState,
    pub(crate) entries: Vec<Id>,
}

/// What a [`SuggestedPart`] would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SuggestedEdit {
    /// Replace a passage.
    Rewrite {
        /// The block the passage is in now.
        block: Option<SegmentId>,
        /// Key of the new text.
        text: StateKey,
    },
    /// Insert blocks.
    Insert {
        /// Kind and text key of each.
        blocks: Vec<(String, StateKey)>,
    },
    /// Remove a block.
    Remove {
        /// The block.
        block: SegmentId,
    },
    /// Give a block another kind.
    SetKind {
        /// The block.
        block: SegmentId,
        /// The kind.
        kind: String,
    },
}

/// What was decided about a [`SuggestedPart`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuggestionStatus {
    /// Nothing yet.
    Open,
    /// It is in effect.
    Accepted,
    /// Somebody declined it.
    Declined,
    /// People decided differently at the same time (e.g. accept vs decline or withdraw).
    Contested,
    /// Its author withdrew it (and deleted its proposed text).
    Withdrawn,
}

/// How to accept a rewrite suggestion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Keep {
    /// The new text replaces the passage.
    #[default]
    New,
    /// The new text stands in front of the old passage, with smart spacing.
    Before,
    /// The new text stands behind the old passage, with smart spacing.
    After,
}

impl SuggestedEdit {
    /// The new text, one line per block. Empty when it brings none.
    pub fn text(&self, doc: &SyncDoc) -> String {
        let read = |key: &StateKey| doc.read_text(*key).map_or("", |t| t.as_str());
        match self {
            Self::Rewrite { text, .. } => read(text).to_owned(),
            Self::Insert { blocks } => {
                let texts: Vec<&str> = blocks.iter().map(|(_, key)| read(key)).collect();
                texts.join("\n")
            }
            Self::Remove { .. } | Self::SetKind { .. } => String::new(),
        }
    }
}

impl Editor {
    /// Suggests changes as proposed units (one proposed unit per part). Everybody sees them
    /// ([`crate::Structure::suggestions`]), and the document stays as it is until accepted.
    ///
    /// Returns the suggestion id (the first part's [`SuggestedPart::id`]). Rejects empty or no-op
    /// parts before writing anything (P10).
    pub fn suggest(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        edits: &[Edit],
    ) -> Result<Id, EditorError> {
        if edits.is_empty() {
            return Err(EditorError::NothingToInsert);
        }
        self.forget_refused(client);
        let mut structure = self.take_structure(client.doc());
        for edit in edits {
            if let Err(err) = check_edit(self.schema(), &structure, edit) {
                self.restore_cache(client.doc(), structure);
                return Err(err);
            }
        }
        let key = self.key();
        let mut combined_step = Step::default();
        let mut first_part: Option<Id> = None;

        for edit in edits {
            let group = first_part;
            let res: Result<(Id, Step), EditorError> = client.proposed_unit(now_ms, |client| {
                let mut tx = Transaction::new(client, key, now_ms, structure.clone());
                let entry_id = write_part(&mut tx, edit, group)?;
                Ok((entry_id, tx.step))
            });
            match res {
                Ok((entry_id, step)) => {
                    let part_id = client
                        .doc()
                        .unit_of(entry_id.into())
                        .map_or(entry_id, |u| u.ids.id.into());
                    first_part.get_or_insert(part_id);
                    combined_step.append(step);
                }
                Err(err) => {
                    if !combined_step.is_empty() {
                        self.record_history_step(combined_step, false);
                    }
                    structure.update(client.doc(), key);
                    self.restore_cache(client.doc(), structure);
                    return Err(err);
                }
            }
        }
        let Some(id) = first_part else {
            self.restore_cache(client.doc(), structure);
            return Err(EditorError::NothingToInsert);
        };
        self.record_history_step(combined_step, false);
        structure.update(client.doc(), key);
        self.restore_cache(client.doc(), structure);
        Ok(id)
    }

    /// Accepts the suggested parts named by `parts` (their [`SuggestedPart::id`]s) in one unit.
    pub fn accept(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        parts: &[Id],
        keep: Keep,
    ) -> Result<(), EditorError> {
        self.run(client, now_ms, false, |_, tx| {
            let selected = find_parts(tx, parts)?;
            for part in selected {
                accept_part(tx, &part, keep)?;
            }
            Ok(())
        })
    }

    /// Declines the suggested parts named by `parts`. They stay readable; a concurrent acceptance
    /// leaves the passage contested with both names (P7).
    pub fn decline(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        parts: &[Id],
    ) -> Result<(), EditorError> {
        self.run(client, now_ms, false, |_, tx| {
            let selected = find_parts(tx, parts)?;
            for part in selected {
                if matches!(
                    part.status,
                    SuggestionStatus::Declined | SuggestionStatus::Withdrawn
                ) {
                    continue;
                }
                let about = part_about(tx, &part);
                tx.say(false, about)?;
            }
            Ok(())
        })
    }

    /// Withdraws the suggested parts named by `parts`: in one unit, says `Off` (answering only own
    /// statements) and deletes the proposed text so late joiners never receive withdrawn words
    /// (P16). If somebody concurrently accepted a part, it becomes contested and stays readable
    /// until chosen.
    pub fn withdraw(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        parts: &[Id],
    ) -> Result<(), EditorError> {
        self.run(client, now_ms, false, |_, tx| {
            let selected = find_parts(tx, parts)?;
            for part in selected {
                if part.status == SuggestionStatus::Withdrawn {
                    continue;
                }
                for text_key in proposal_texts(&part) {
                    if let Some(seq) = tx.client.doc().read_text(text_key) {
                        let chars: Vec<IdSpan> = seq.visible_spans().collect();
                        if !chars.is_empty() {
                            tx.delete(text_key.raw(), &chars)?;
                        }
                    }
                }
                let about = part_about(tx, &part);
                tx.say_own(false, about)?;
            }
            Ok(())
        })
    }
}
