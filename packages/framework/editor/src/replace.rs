//! Replaced passages: which rewrites are in effect, and what stands side by side when several people
//! changed the same words.

use std::collections::HashMap;

use nativeview_crdt::PeerId;
use nativeview_crdt::text::IdSpan;
use nativeview_sync::{StateKey, SyncDoc};

use crate::SEPARATOR;
use crate::log::{Change, Id, Logged, Order, Stretch, has_words_of_others, text_of_entry};

/// A passage that somebody replaced by a text of its own.
#[derive(Debug, Clone)]
pub(crate) struct Replacement {
    /// The entry. It names the new text.
    pub(crate) id: Id,
    pub(crate) stretches: Vec<Stretch>,
    /// Entries that put it into effect and have not been withdrawn, with the deletes on the passage
    /// they know of.
    pub(crate) voices: Vec<(Id, Vec<IdSpan>)>,
    /// All of them were withdrawn, but somebody else has typed into the new text. That is a version
    /// to decide about, not something to lose.
    pub(crate) is_left: bool,
    /// It began as a suggestion.
    pub(crate) is_suggested: bool,
    /// Everybody who put it into effect wants to keep the passage as well.
    pub(crate) is_beside: bool,
}

impl Replacement {
    pub(crate) fn in_effect(&self) -> bool {
        !self.voices.is_empty()
    }

    /// Its text has a place in the document.
    pub(crate) fn stands(&self) -> bool {
        self.in_effect() || self.is_left
    }

    pub(crate) fn has_any(&self, chars: &[IdSpan]) -> bool {
        self.stretches
            .iter()
            .any(|s| without(&s.chars(), chars) != s.chars())
    }

    pub(crate) fn same_passage(&self, other: &Self) -> bool {
        self.stretches.len() == other.stretches.len()
            && self
                .stretches
                .iter()
                .zip(&other.stretches)
                .all(|(a, b)| a.text == b.text && a.chars == b.chars)
    }
}

/// All replacements the entries speak of, suggested ones included, in their order.
pub(crate) fn read(
    doc: &SyncDoc,
    key: StateKey,
    entries: &[Logged],
    voices: &HashMap<Id, Vec<(Order, &Change)>>,
) -> Vec<Replacement> {
    let mut out: Vec<Replacement> = Vec::new();
    for ((_, id), entry) in entries {
        let Change::Replace { stretches, .. } = &entry.change else {
            continue;
        };
        if stretches.is_empty() {
            continue;
        }
        let own = voices.get(id).map_or(&[][..], Vec::as_slice);
        let mut is_beside = !own.is_empty();
        let known = own.iter().map(|((_, voice), change)| {
            let (deletes, beside) = match change {
                Change::Accept {
                    deletes, beside, ..
                } => (deletes.as_slice(), *beside),
                Change::Replace { deletes, .. } => (deletes.as_slice(), false),
                _ => (&[][..], false),
            };
            is_beside &= beside;
            (*voice, deletes.iter().map(|&ids| ids.into()).collect())
        });
        let voices: Vec<(Id, Vec<IdSpan>)> = known.collect();
        // A suggestion that is not in effect keeps its own text.
        let text = doc.read_text(StateKey(text_of_entry(key, *id)));
        let has_text = match entry.suggested {
            None => text.is_some_and(|t| t.as_str().chars().any(|c| c != SEPARATOR)),
            Some(_) => has_words_of_others(doc, key, *id),
        };
        out.push(Replacement {
            id: *id,
            stretches: stretches.clone(),
            is_left: voices.is_empty() && has_text,
            is_suggested: entry.suggested.is_some(),
            voices,
            is_beside,
        });
    }
    out
}

/// The same characters in as few spans as possible.
pub(crate) fn joined(spans: impl IntoIterator<Item = IdSpan>) -> Vec<IdSpan> {
    let mut out: Vec<IdSpan> = Vec::new();
    for span in spans {
        if let Some(last) = out.last_mut()
            && last.id.peer == span.id.peer
            && last.id.seq + u64::from(last.len) == span.id.seq
            && let Some(len) = last.len.checked_add(span.len)
        {
            last.len = len;
        } else {
            out.push(span);
        }
    }
    out
}

/// Whether `all` has the characters `part` one after another. Both are [`joined`].
pub(crate) fn holds(all: &[IdSpan], part: &[IdSpan]) -> bool {
    let end = |s: &IdSpan| s.id.seq + u64::from(s.len);
    let last = part.len().wrapping_sub(1);
    let fits = |window: &[IdSpan]| {
        let mut pairs = window.iter().zip(part).enumerate();
        pairs.all(|(ix, (a, p))| {
            a.id.peer == p.id.peer
                && a.id.seq <= p.id.seq
                && end(p) <= end(a)
                && (ix == 0 || a.id.seq == p.id.seq)
                && (ix == last || end(p) == end(a))
        })
    };
    !part.is_empty() && all.windows(part.len()).any(fits)
}

/// `spans` without everything in `other`.
pub(crate) fn without(spans: &[IdSpan], other: &[IdSpan]) -> Vec<IdSpan> {
    let end = |s: &IdSpan| s.id.seq + u64::from(s.len);
    let mut out = spans.to_vec();
    for cut in other {
        let mut left = Vec::with_capacity(out.len());
        for span in out {
            let apart =
                span.id.peer != cut.id.peer || end(&span) <= cut.id.seq || end(cut) <= span.id.seq;
            if apart {
                left.push(span);
                continue;
            }
            if span.id.seq < cut.id.seq {
                left.push(IdSpan::new(span.id, (cut.id.seq - span.id.seq) as u32));
            }
            if end(&span) > end(cut) {
                let mut id = span.id;
                id.seq = end(cut);
                left.push(IdSpan::new(id, (end(&span) - end(cut)) as u32));
            }
        }
        out = left;
    }
    out
}

/// A place where several versions of one passage stand side by side, because somebody changed it
/// while somebody else replaced it. Nobody's version is preferred: a person decides
/// ([`crate::Editor::choose`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenPassage {
    /// Names it. Every version stays the same until somebody decides or adds one.
    pub id: Id,
    /// It stands in front of this segment of its block, or at the end.
    pub at: usize,
    /// At least two versions, or one replacement and the changed passage.
    pub versions: Vec<Version>,
}

/// One version of an [`OpenPassage`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    /// The rewrite it comes from, or `None` for the old passage with what others changed in it.
    pub replacement: Option<Id>,
    pub(crate) parts: Vec<VersionPart>,
    /// There is an open passage inside it.
    pub(crate) is_open: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VersionPart {
    pub(crate) text: u64,
    pub(crate) chars: Vec<IdSpan>,
    /// Somebody split the block in front of it.
    pub(crate) breaks: bool,
}

impl Version {
    /// Who wrote it, if it is one person's.
    pub fn author(&self) -> Option<PeerId> {
        self.replacement.map(|id| PeerId(id.peer))
    }

    /// Its characters by the key of their text, in order.
    pub fn chars(&self) -> impl Iterator<Item = (StateKey, &[IdSpan])> {
        let parts = self.parts.iter();
        parts.map(|part| (StateKey(part.text), part.chars.as_slice()))
    }

    /// Its text, and whether that is all of it. Somebody who joined after a part was replaced does
    /// not know the words of that part; choosing the version brings them back. A version that has an
    /// open passage of its own is not complete either.
    pub fn text(&self, doc: &SyncDoc) -> (String, bool) {
        let (mut out, mut wanted) = (String::new(), 0usize);
        for part in &self.parts {
            if part.breaks {
                out.push('\n');
                wanted += 1;
            }
            if let Some(text) = doc.read_text(StateKey(part.text)) {
                out.push_str(&text.text_of(&part.chars));
            }
            wanted += part.chars.iter().map(|c| c.len as usize).sum::<usize>();
        }
        let complete = !self.is_open && out.chars().count() == wanted;
        (out, complete)
    }
}
