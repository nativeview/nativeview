//! Zero-allocation borrowed views and iterators over validated [`super::ConversationContext`]
//! wire words.

use nativeview_store::{FlatResource, padded_word_len, read_str_words_unchecked};

use super::{
    ConversationContext, ConversationFlags, ConversationKind, TEXT_INPUT_CONVERSATION_HEADER_WORDS,
};

/// Borrowed participant yielded by [`ConversationParticipantsIter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConversationParticipantRef<'a> {
    /// Participant identifier.
    pub id: &'a str,
    /// Human-readable display name.
    pub display_name: &'a str,
}

/// Borrowed conversation entry yielded by [`ConversationEntriesIter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConversationEntryRef<'a> {
    /// Unique identifier for this entry.
    pub entry_id: &'a str,
    /// Sender identifier.
    pub sender_id: &'a str,
    /// Plain-text entry body.
    pub text: &'a str,
    /// Timestamp in milliseconds since the Unix epoch (`0` = unspecified).
    pub sent_at_unix_ms: i64,
    /// Optional inline reply thread identifier (`None` when wire string is empty).
    pub reply_thread_id: Option<&'a str>,
    words: &'a [u32],
    recipients_pos: usize,
    recipient_count: usize,
}

impl<'a> ConversationEntryRef<'a> {
    /// Number of primary recipient identifiers on this entry.
    #[inline(always)]
    pub const fn primary_recipient_count(self) -> usize {
        self.recipient_count
    }

    /// Zero-allocation iterator over this entry's primary recipient identifiers.
    #[inline(always)]
    pub const fn primary_recipient_ids(self) -> ConversationStrIter<'a> {
        ConversationStrIter {
            words: self.words,
            pos: self.recipients_pos,
            remaining: self.recipient_count,
        }
    }
}

/// Zero-allocation [`ExactSizeIterator`] over length-prefixed UTF-8 strings in a validated
/// [`ConversationContextView`].
#[derive(Debug, Clone, Copy)]
pub struct ConversationStrIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl<'a> Iterator for ConversationStrIter<'a> {
    type Item = &'a str;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        // SAFETY: constructed only from validated `ConversationContextView` words.
        let s = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
        self.remaining -= 1;
        Some(s)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for ConversationStrIter<'_> {
    #[inline]
    fn len(&self) -> usize {
        self.remaining
    }
}

/// Zero-allocation [`ExactSizeIterator`] over participants in a validated
/// [`ConversationContextView`].
#[derive(Debug, Clone, Copy)]
pub struct ConversationParticipantsIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl<'a> Iterator for ConversationParticipantsIter<'a> {
    type Item = ConversationParticipantRef<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        // SAFETY: constructed only from validated `ConversationContextView` words.
        let id = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
        // SAFETY: same validated invariant.
        let display_name = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
        self.remaining -= 1;
        Some(ConversationParticipantRef { id, display_name })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for ConversationParticipantsIter<'_> {
    #[inline]
    fn len(&self) -> usize {
        self.remaining
    }
}

/// Zero-allocation [`ExactSizeIterator`] over conversation entries in a validated
/// [`ConversationContextView`].
#[derive(Debug, Clone, Copy)]
pub struct ConversationEntriesIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl<'a> Iterator for ConversationEntriesIter<'a> {
    type Item = ConversationEntryRef<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let sent_lo = *self.words.get(self.pos)? as u64;
        let sent_hi = *self.words.get(self.pos + 1)? as u64;
        let sent_at_unix_ms = (sent_lo | (sent_hi << 32)) as i64;
        let recipient_count = *self.words.get(self.pos + 2)? as usize;
        self.pos += 3;
        // SAFETY: constructed only from validated `ConversationContextView` words.
        let entry_id = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
        // SAFETY: constructed only from validated `ConversationContextView` words.
        let sender_id = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
        // SAFETY: constructed only from validated `ConversationContextView` words.
        let text = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
        // SAFETY: constructed only from validated `ConversationContextView` words.
        let reply_raw = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
        let reply_thread_id = if reply_raw.is_empty() { None } else { Some(reply_raw) };
        let recipients_pos = self.pos;
        for _ in 0..recipient_count {
            skip_str_words(self.words, &mut self.pos)?;
        }
        self.remaining -= 1;
        Some(ConversationEntryRef {
            entry_id,
            sender_id,
            text,
            sent_at_unix_ms,
            reply_thread_id,
            words: self.words,
            recipients_pos,
            recipient_count,
        })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for ConversationEntriesIter<'_> {
    #[inline]
    fn len(&self) -> usize {
        self.remaining
    }
}

#[inline]
fn skip_str_words(words: &[u32], pos: &mut usize) -> Option<()> {
    let byte_len = *words.get(*pos)? as usize;
    let next = pos.checked_add(1)?.checked_add(padded_word_len(byte_len))?;
    if next > words.len() {
        return None;
    }
    *pos = next;
    Some(())
}

/// Zero-allocation borrowed view over an ingress-validated [`ConversationContext`] flat word slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConversationContextView<'a>(&'a [u32]);

impl<'a> ConversationContextView<'a> {
    #[inline(always)]
    pub(super) const fn from_validated(words: &'a [u32]) -> Self {
        Self(words)
    }

    /// Validates and wraps a raw `u32` word slice as a [`ConversationContextView`] with zero
    /// allocations.
    #[inline]
    pub fn decode(words: &'a [u32]) -> Option<Self> {
        ConversationContext::validate(words).then_some(Self(words))
    }

    /// Underlying flat `u32` word slice.
    #[inline(always)]
    pub const fn words(self) -> &'a [u32] {
        self.0
    }

    /// Deterministic 64-bit `xxh64` content hash of the payload words (`&words[2..]`).
    #[inline(always)]
    pub const fn content_hash(self) -> u64 {
        if self.0.len() < TEXT_INPUT_CONVERSATION_HEADER_WORDS {
            0
        } else {
            (self.0[0] as u64) | ((self.0[1] as u64) << 32)
        }
    }

    /// Conversation transport kind (`Message` or `Mail`).
    #[inline(always)]
    pub const fn kind(self) -> ConversationKind {
        if self.0.len() < TEXT_INPUT_CONVERSATION_HEADER_WORDS {
            ConversationKind::Message
        } else {
            ConversationKind::from_u32(self.0[2])
        }
    }

    /// Conversation metadata bitflags.
    #[inline(always)]
    pub const fn flags(self) -> ConversationFlags {
        if self.0.len() < TEXT_INPUT_CONVERSATION_HEADER_WORDS {
            ConversationFlags::EMPTY
        } else {
            ConversationFlags::from_bits_truncate(self.0[3])
        }
    }

    /// Returns `true` when [`ConversationFlags::IS_JUNK`] is set.
    #[inline(always)]
    pub const fn is_junk(self) -> bool {
        self.flags().is_junk()
    }

    /// Returns `true` when [`ConversationFlags::RESPONSE_HAS_CUSTOM_SIGNATURE`] is set.
    #[inline(always)]
    pub const fn response_has_custom_signature(self) -> bool {
        self.flags().response_has_custom_signature()
    }

    /// Number of `self_identifiers`.
    #[inline(always)]
    pub const fn self_id_count(self) -> usize {
        if self.0.len() < TEXT_INPUT_CONVERSATION_HEADER_WORDS { 0 } else { self.0[4] as usize }
    }

    /// Number of `primary_recipient_identifiers`.
    #[inline(always)]
    pub const fn primary_recipient_count(self) -> usize {
        if self.0.len() < TEXT_INPUT_CONVERSATION_HEADER_WORDS { 0 } else { self.0[5] as usize }
    }

    /// Number of `secondary_recipient_identifiers`.
    #[inline(always)]
    pub const fn secondary_recipient_count(self) -> usize {
        if self.0.len() < TEXT_INPUT_CONVERSATION_HEADER_WORDS { 0 } else { self.0[6] as usize }
    }

    /// Number of `participants`.
    #[inline(always)]
    pub const fn participant_count(self) -> usize {
        if self.0.len() < TEXT_INPUT_CONVERSATION_HEADER_WORDS { 0 } else { self.0[7] as usize }
    }

    /// Number of `entries`.
    #[inline(always)]
    pub const fn entry_count(self) -> usize {
        if self.0.len() < TEXT_INPUT_CONVERSATION_HEADER_WORDS { 0 } else { self.0[8] as usize }
    }

    /// Stable thread identifier.
    #[inline]
    pub fn thread_id(self) -> &'a str {
        let mut pos = TEXT_INPUT_CONVERSATION_HEADER_WORDS;
        // SAFETY: `self.0` is validated by `ConversationContext::validate`.
        unsafe { read_str_words_unchecked(self.0, &mut pos) }.unwrap_or("")
    }

    /// Mail response subject line (empty for messaging threads).
    #[inline]
    pub fn response_subject(self) -> &'a str {
        let mut pos = TEXT_INPUT_CONVERSATION_HEADER_WORDS;
        if skip_str_words(self.0, &mut pos).is_none() {
            return "";
        }
        // SAFETY: `self.0` is validated by `ConversationContext::validate`.
        unsafe { read_str_words_unchecked(self.0, &mut pos) }.unwrap_or("")
    }

    fn section_start(self, skip_strs: usize) -> usize {
        let mut pos = TEXT_INPUT_CONVERSATION_HEADER_WORDS;
        for _ in 0..skip_strs {
            if skip_str_words(self.0, &mut pos).is_none() {
                return self.0.len();
            }
        }
        pos
    }

    /// Zero-allocation iterator over `self_identifiers`.
    #[inline]
    pub fn self_identifiers(self) -> ConversationStrIter<'a> {
        ConversationStrIter {
            words: self.0,
            pos: self.section_start(2),
            remaining: self.self_id_count(),
        }
    }

    /// Zero-allocation iterator over `primary_recipient_identifiers`.
    #[inline]
    pub fn primary_recipient_identifiers(self) -> ConversationStrIter<'a> {
        ConversationStrIter {
            words: self.0,
            pos: self.section_start(2 + self.self_id_count()),
            remaining: self.primary_recipient_count(),
        }
    }

    /// Zero-allocation iterator over `secondary_recipient_identifiers`.
    #[inline]
    pub fn secondary_recipient_identifiers(self) -> ConversationStrIter<'a> {
        ConversationStrIter {
            words: self.0,
            pos: self.section_start(2 + self.self_id_count() + self.primary_recipient_count()),
            remaining: self.secondary_recipient_count(),
        }
    }

    /// Zero-allocation iterator over `participants`.
    #[inline]
    pub fn participants(self) -> ConversationParticipantsIter<'a> {
        ConversationParticipantsIter {
            words: self.0,
            pos: self.section_start(
                2 + self.self_id_count()
                    + self.primary_recipient_count()
                    + self.secondary_recipient_count(),
            ),
            remaining: self.participant_count(),
        }
    }

    /// Zero-allocation iterator over `entries`.
    #[inline]
    pub fn entries(self) -> ConversationEntriesIter<'a> {
        ConversationEntriesIter {
            words: self.0,
            pos: self.section_start(
                2 + self.self_id_count()
                    + self.primary_recipient_count()
                    + self.secondary_recipient_count()
                    + self.participant_count() * 2,
            ),
            remaining: self.entry_count(),
        }
    }
}
