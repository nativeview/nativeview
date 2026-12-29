//! Open passages, versions, and character-span utilities.

use nativeview_crdt::PeerId;
use nativeview_crdt::text::{IdSpan, TextMark, TextMarkSpan};
use nativeview_sync::{StateKey, SyncDoc};

use crate::log::Id;

pub(crate) fn push_unique_peer(out: &mut Vec<PeerId>, peer: PeerId) {
    if !out.contains(&peer) {
        out.push(peer);
        out.sort_unstable();
    }
}

pub(super) fn push_span(out: &mut Vec<IdSpan>, span: IdSpan) {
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

/// The same characters in as few spans as possible.
pub(crate) fn joined(spans: impl IntoIterator<Item = IdSpan>) -> Vec<IdSpan> {
    let mut out: Vec<IdSpan> = Vec::new();
    for span in spans {
        push_span(&mut out, span);
    }
    out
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

/// Whether `a` and `b` share at least one character id.
pub(crate) fn spans_intersect(a: &[IdSpan], b: &[IdSpan]) -> bool {
    let end = |s: &IdSpan| s.id.seq + u64::from(s.len);
    for sa in a {
        for sb in b {
            if sa.id.peer == sb.id.peer && sa.id.seq < end(sb) && sb.id.seq < end(sa) {
                return true;
            }
        }
    }
    false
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
    /// The rewrite or keep-both entry it comes from, or `None` for the old passage (or empty block).
    pub id: Option<Id>,
    pub(crate) authors: Vec<PeerId>,
    pub(crate) chosen_by: Vec<PeerId>,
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
    /// Crossing marks inherited from enclosing texts.
    pub(crate) inherited: Vec<TextMark>,
}

impl Version {
    /// Peers who authored characters in this version (or proposed it if empty).
    #[inline]
    pub fn authors(&self) -> &[PeerId] {
        &self.authors
    }

    /// Peers whose standing decision chose this version.
    #[inline]
    pub fn chosen_by(&self) -> &[PeerId] {
        &self.chosen_by
    }

    /// Its characters by the key of their text, in order.
    pub fn chars(&self) -> impl Iterator<Item = (StateKey, &[IdSpan])> {
        let parts = self.parts.iter();
        parts.map(|part| (StateKey(part.text), part.chars.as_slice()))
    }

    /// Its text, and whether that is all of it. Somebody who joined after a part was replaced does
    /// not know the words of that part until requested via [`nativeview_sync::SyncClient::request_text`].
    /// A version that has an open passage of its own is not complete either.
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

    /// Effective formatting across this version's text (including marks on deleted characters and
    /// crossing marks inherited from enclosing texts), in byte offsets of [`Self::text`].
    pub fn marks(&self, doc: &SyncDoc) -> Vec<TextMarkSpan> {
        let mut out: Vec<TextMarkSpan> = Vec::new();
        let mut offset = 0usize;
        for part in &self.parts {
            if part.breaks {
                offset += 1;
            }
            let Some(seq) = doc.read_text(StateKey(part.text)) else {
                continue;
            };
            let text_len = seq.text_of(&part.chars).len();
            let extra: Vec<&TextMark> = part.inherited.iter().collect();
            for mut span in seq.mark_spans_of_chars(&part.chars, &extra) {
                span.start += offset;
                span.end += offset;
                if let Some(last) = out.last_mut()
                    && last.kind == span.kind
                    && last.value == span.value
                    && last.end == span.start
                {
                    last.end = span.end;
                } else {
                    out.push(span);
                }
            }
            offset += text_len;
        }
        out
    }
}
