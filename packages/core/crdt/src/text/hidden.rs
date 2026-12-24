//! Text of characters that are not visible right now.

use std::collections::BTreeMap;

use super::IdSpan;
use super::order::{IdKey, key};
use crate::hlc::OpId;

/// Pieces are joined up to this size: a held-down Backspace would otherwise leave one allocation
/// per character, and joining without a limit would copy the whole passage per keystroke.
const JOIN_BYTES: usize = 256;

#[derive(Debug, Clone)]
struct Piece {
    len: u32,
    text: String,
}

/// Text by character id, independent of how the document is cut into runs.
#[derive(Debug, Clone, Default)]
pub(super) struct HiddenText {
    pieces: BTreeMap<IdKey, Piece>,
}

/// Byte offset of character `n`.
fn byte_of(text: &str, n: u32) -> usize {
    if text.is_ascii() {
        return (n as usize).min(text.len());
    }
    text.char_indices()
        .nth(n as usize)
        .map_or(text.len(), |(at, _)| at)
}

impl HiddenText {
    /// Stores `text` for `span`, which holds no text yet.
    pub(super) fn put(&mut self, span: IdSpan, text: &str) {
        let end = span.id.seq + u64::from(span.len);
        if let Some((&(peer, seq), before)) = self.pieces.range_mut(..key(span.id)).next_back()
            && peer == span.id.peer.0
            && seq + u64::from(before.len) == span.id.seq
            && before.text.len() + text.len() <= JOIN_BYTES
            && let Some(len) = before.len.checked_add(span.len)
        {
            before.len = len;
            before.text.push_str(text);
            return;
        }
        let mut piece = Piece {
            len: span.len,
            text: text.to_owned(),
        };
        let next = (span.id.peer.0, end);
        if let Some(after) = self.pieces.get(&next)
            && after.text.len() + text.len() <= JOIN_BYTES
            && let Some(len) = after.len.checked_add(span.len)
        {
            piece.len = len;
            piece.text.push_str(&after.text);
            self.pieces.remove(&next);
        }
        self.pieces.insert(key(span.id), piece);
    }

    /// The parts of `span` whose text is known.
    pub(super) fn parts(&self, span: IdSpan) -> impl Iterator<Item = (IdSpan, &str)> {
        let (start, end) = (span.id.seq, span.id.seq + u64::from(span.len));
        let peer = span.id.peer;
        let first = self
            .pieces
            .range(..=key(span.id))
            .next_back()
            .filter(|((p, seq), piece)| *p == peer.0 && seq + u64::from(piece.len) > start)
            .map_or(start, |(&(_, seq), _)| seq);
        let pieces = self.pieces.range((peer.0, first)..(peer.0, end));
        pieces.map(move |(&(_, seq), piece)| {
            let lo = start.saturating_sub(seq) as u32;
            let hi = (end - seq).min(u64::from(piece.len)) as u32;
            let text = &piece.text[byte_of(&piece.text, lo)..byte_of(&piece.text, hi)];
            let id = OpId::new(peer, seq + u64::from(lo));
            (IdSpan::new(id, hi - lo), text)
        })
    }

    /// Appends the text of `span` to `out`, as far as it is known. Returns the number of characters.
    pub(super) fn read(&self, span: IdSpan, out: &mut String) -> u32 {
        let mut found = 0;
        for (part, text) in self.parts(span) {
            out.push_str(text);
            found += part.len;
        }
        found
    }

    /// Drops the text of `span`.
    pub(super) fn remove(&mut self, span: IdSpan) {
        self.cut(span.id.peer.0, span.id.seq);
        let end = span.id.seq + u64::from(span.len);
        self.cut(span.id.peer.0, end);
        let range = key(span.id)..(span.id.peer.0, end);
        while let Some((&at, _)) = self.pieces.range(range.clone()).next() {
            self.pieces.remove(&at);
        }
    }

    /// Splits the piece that spans `at`, so that one begins there.
    fn cut(&mut self, peer: u64, at: u64) {
        let Some((&(p, seq), piece)) = self.pieces.range_mut(..(peer, at)).next_back() else {
            return;
        };
        if p != peer || seq + u64::from(piece.len) <= at {
            return;
        }
        let keep = (at - seq) as u32;
        let text = piece.text.split_off(byte_of(&piece.text, keep));
        let len = piece.len - keep;
        piece.len = keep;
        self.pieces.insert((peer, at), Piece { len, text });
    }

    pub(super) fn check(&self) {
        for piece in self.pieces.values() {
            assert_eq!(piece.text.chars().count(), piece.len as usize);
        }
    }
}
