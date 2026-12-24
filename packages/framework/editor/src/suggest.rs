//! Suggestions: changes that everybody sees and that wait for a decision.
//!
//! A suggestion is made of the same entries as a change, marked as not in effect. Accepting one adds
//! an entry that says so. Two people who accept it at the same time get it once, and one of them can
//! undo without touching the other's decision.

use nativeview_crdt::PeerId;
use nativeview_crdt::text::PassageState;
use nativeview_sync::{StateKey, SyncClient, SyncDoc};

use crate::editor::Editor;
use crate::error::EditorError;
use crate::log::{Behind, Change, Id, Place, SegmentId, Suggested, text_of_entry};
use crate::rewrite::{Passage, delete, whole};
use crate::rich::RichText;
use crate::schema::Schema;
use crate::steps::{end_of, find, insert_raw, place_behind};
use crate::transaction::Transaction;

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

/// Several changes somebody suggested together. Each can be decided on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// Names it.
    pub id: Id,
    /// Its changes, in the order they were given.
    pub parts: Vec<SuggestedPart>,
}

impl Suggestion {
    /// Who suggested it.
    pub fn author(&self) -> PeerId {
        PeerId(self.id.peer)
    }
}

/// One change of a [`Suggestion`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestedPart {
    /// What it would do.
    pub edit: SuggestedEdit,
    /// What was decided.
    pub status: SuggestionStatus,
    /// Whether the text it replaces or removes is still the same. If not, accepting it leaves an
    /// [`crate::OpenPassage`] with both versions.
    pub passage: PassageState,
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
}

/// How to accept a rewrite.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Keep {
    /// The new text replaces the passage.
    #[default]
    New,
    /// The passage stays, and the new text follows it.
    Both,
}

impl Editor {
    /// Suggests changes. Everybody sees them ([`crate::Structure::suggestions`]), and the document
    /// stays as it is until somebody accepts them.
    pub fn suggest(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        edits: &[Edit],
    ) -> Result<Id, EditorError> {
        self.run(client, now_ms, false, |schema, tx| {
            // Everything is checked before anything is written.
            for edit in edits {
                check(schema, tx, edit)?;
            }
            let mut first = None;
            for (part, edit) in edits.iter().enumerate() {
                let suggested = |first| Suggested {
                    first,
                    part: part as u32,
                };
                write(tx, edit, &mut first, &suggested)?;
            }
            first.ok_or(EditorError::NothingToInsert)
        })
    }

    /// Accepts parts of a suggestion, `None` for all that are open. One undo takes all back.
    ///
    /// If somebody changed a passage since it was read, both versions stay side by side until a
    /// person chooses ([`Editor::choose`]).
    pub fn accept(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        suggestion: Id,
        parts: Option<&[usize]>,
        keep: Keep,
    ) -> Result<(), EditorError> {
        self.run(client, now_ms, false, |_, tx| {
            for part in chosen(tx, suggestion, parts)? {
                if part.status == SuggestionStatus::Accepted {
                    continue;
                }
                let is_rewrite = matches!(part.edit, SuggestedEdit::Rewrite { .. });
                for entry in part.entries {
                    let beside = is_rewrite && keep == Keep::Both;
                    accept(tx, entry, beside)?;
                }
            }
            Ok(())
        })
    }

    /// Declines parts of a suggestion, `None` for all that are open. They stay readable.
    pub fn decline(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        suggestion: Id,
        parts: Option<&[usize]>,
    ) -> Result<(), EditorError> {
        self.run(client, now_ms, false, |_, tx| {
            for part in chosen(tx, suggestion, parts)? {
                if part.status == SuggestionStatus::Open {
                    for entry in part.entries {
                        tx.push(Change::Decline { entry })?;
                    }
                }
            }
            Ok(())
        })
    }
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

fn chosen(
    tx: &Transaction<'_>,
    suggestion: Id,
    parts: Option<&[usize]>,
) -> Result<Vec<SuggestedPart>, EditorError> {
    let all = tx.structure.suggestions.iter();
    let found = all.clone().find(|s| s.id == suggestion);
    let found = found.ok_or(EditorError::UnknownSuggestion)?;
    let Some(parts) = parts else {
        let open = found.parts.iter();
        let open = open.filter(|p| p.status == SuggestionStatus::Open);
        return Ok(open.cloned().collect());
    };
    let part = |&ix: &usize| found.parts.get(ix).cloned();
    let parts: Option<Vec<_>> = parts.iter().map(part).collect();
    parts.ok_or(EditorError::UnknownSuggestion)
}

fn check(schema: &Schema, tx: &Transaction<'_>, edit: &Edit) -> Result<(), EditorError> {
    let known = |id: SegmentId| {
        let block = &tx.structure.blocks[find(tx, id)?];
        if schema.content(&block.kind).is_none() {
            return Err(EditorError::Locked(block.kind.clone()));
        }
        Ok(block)
    };
    match edit {
        Edit::Rewrite { .. } => Ok(()),
        Edit::Insert { blocks, .. } if blocks.is_empty() => Err(EditorError::NothingToInsert),
        Edit::Insert { after, .. } => after.map_or(Ok(()), |id| find(tx, id).map(drop)),
        Edit::Remove { block } => {
            let block = &tx.structure.blocks[find(tx, *block)?];
            if block.open.is_empty() {
                Ok(())
            } else {
                Err(EditorError::OpenPassage)
            }
        }
        Edit::SetKind { block, .. } => known(*block).map(drop),
    }
}

/// Writes the entries of one part. The first entry of all names the suggestion.
fn write(
    tx: &mut Transaction<'_>,
    edit: &Edit,
    first: &mut Option<Id>,
    suggested: &impl Fn(Option<Id>) -> Suggested,
) -> Result<(), EditorError> {
    let mut add = |tx: &mut Transaction<'_>, change: Change| -> Result<Id, EditorError> {
        let entry = tx.suggest(change, suggested(*first))?;
        first.get_or_insert(entry);
        Ok(entry)
    };
    match edit {
        Edit::Rewrite { passage, text } => {
            let entry = add(tx, replacing(passage))?;
            write_text(tx, StateKey(text_of_entry(tx.key, entry)), text)?;
        }
        Edit::Insert { after, blocks } => {
            let mut place = after.map(|id| place_behind(tx, id)).transpose()?;
            for (kind, text) in blocks {
                let entry = add(
                    tx,
                    Change::New {
                        place,
                        kind: kind.clone(),
                    },
                )?;
                let segment = SegmentId::start(text_of_entry(tx.key, entry));
                write_text(tx, segment.text_key(), text)?;
                let len = text.as_str().len();
                place = Some(Place {
                    slot: entry,
                    behind: end_of(tx.client.doc(), segment, &(0..len)),
                });
            }
        }
        Edit::Remove { block } => {
            let block = tx.structure.blocks[find(tx, *block)?].clone();
            let passage = whole(tx.client.doc(), &block)?;
            let entry = add(tx, replacing(&passage))?;
            // Everything from the start of the block to what follows the passage is gone.
            let last = passage.stretches.len() as u32;
            let behind = passage.stretches.last().map(|stretch| SegmentId {
                separator: Some(entry),
                cut: 2 * last,
                ..SegmentId::start(stretch.text)
            });
            let hide = Change::Hide {
                segment: block.id,
                through: Behind {
                    segment: behind.unwrap_or(block.id),
                    char: None,
                },
            };
            add(tx, hide)?;
        }
        Edit::SetKind { block, kind } => {
            let segment = tx.structure.blocks[find(tx, *block)?].id;
            let kind = kind.clone();
            add(tx, Change::Kind { segment, kind })?;
        }
    }
    Ok(())
}

/// Undoing a suggestion declines it and leaves its text alone: somebody may have accepted it by then.
fn write_text(tx: &mut Transaction<'_>, key: StateKey, text: &RichText) -> Result<(), EditorError> {
    let made = tx.step.len();
    text.write(tx, key, 0)?;
    tx.step.truncate(made);
    Ok(())
}

fn replacing(passage: &Passage) -> Change {
    Change::Replace {
        stretches: passage.stretches.clone(),
        deletes: Vec::new(),
    }
}

/// Puts one suggested entry into effect.
fn accept(tx: &mut Transaction<'_>, entry: Id, beside: bool) -> Result<(), EditorError> {
    let own = tx.structure.replacements.iter().find(|r| r.id == entry);
    let stretches = own.map_or_else(Vec::new, |r| r.stretches.clone());
    let mut deletes = Vec::new();
    if beside {
        let key = StateKey(text_of_entry(tx.key, entry));
        let begins = |text: &str| text.chars().next().is_some_and(char::is_alphanumeric);
        let words = tx.client.doc().read_text(key).map(|t| t.as_str());
        if words.is_some_and(begins) {
            // "14" and "30" are not "1430".
            insert_raw(tx, key, 0, " ")?;
        }
    } else {
        for stretch in &stretches {
            deletes.extend(delete(tx, stretch.text, stretch.chars())?);
        }
    }
    let change = Change::Accept {
        entry,
        deletes,
        beside,
    };
    tx.replace(change, Some(entry))?;
    Ok(())
}
