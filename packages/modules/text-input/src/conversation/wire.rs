//! Flat-resource wire encoding and ingress validation for [`ConversationContext`].

use nativeview_abi::Key64;
use nativeview_hash::xxh64_words;
use nativeview_store::{FlatResource, ValidatedWords, validate_str_words, write_str_words};

use super::{
    ConversationContext, ConversationContextView, ConversationFlags, ConversationKind,
    MAX_TEXT_INPUT_CONVERSATION_ENTRIES, MAX_TEXT_INPUT_CONVERSATION_IDS,
    MAX_TEXT_INPUT_CONVERSATION_ID_BYTES, MAX_TEXT_INPUT_CONVERSATION_PARTICIPANTS,
    MAX_TEXT_INPUT_CONVERSATION_TEXT_BYTES, MAX_TEXT_INPUT_CONVERSATION_WORDS,
    TEXT_INPUT_CONVERSATION_HASH_START_WORD, TEXT_INPUT_CONVERSATION_HEADER_WORDS,
};

impl FlatResource for ConversationContext {
    const KIND: Key64 = Key64::of("nv.res.conversation_context");
    type View<'a> = ConversationContextView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.self_identifiers.len() > MAX_TEXT_INPUT_CONVERSATION_IDS
            || self.primary_recipient_identifiers.len() > MAX_TEXT_INPUT_CONVERSATION_IDS
            || self.secondary_recipient_identifiers.len() > MAX_TEXT_INPUT_CONVERSATION_IDS
            || self.participants.len() > MAX_TEXT_INPUT_CONVERSATION_PARTICIPANTS
            || self.entries.len() > MAX_TEXT_INPUT_CONVERSATION_ENTRIES
            || ConversationFlags::from_bits(self.flags.bits()).is_none()
        {
            return false;
        }

        let start = out.len();
        out.extend_from_slice(&[
            0,
            0,
            self.kind.as_u32(),
            self.flags.bits(),
            self.self_identifiers.len() as u32,
            self.primary_recipient_identifiers.len() as u32,
            self.secondary_recipient_identifiers.len() as u32,
            self.participants.len() as u32,
            self.entries.len() as u32,
        ]);

        let fail = |out: &mut Vec<u32>| {
            out.truncate(start);
            false
        };

        if !write_str_words(out, &self.thread_id, MAX_TEXT_INPUT_CONVERSATION_ID_BYTES)
            || !write_str_words(out, &self.response_subject, MAX_TEXT_INPUT_CONVERSATION_TEXT_BYTES)
        {
            return fail(out);
        }

        for list in [
            &self.self_identifiers,
            &self.primary_recipient_identifiers,
            &self.secondary_recipient_identifiers,
        ] {
            for id in list {
                if !write_str_words(out, id, MAX_TEXT_INPUT_CONVERSATION_ID_BYTES) {
                    return fail(out);
                }
            }
        }
        for p in &self.participants {
            if !write_str_words(out, &p.id, MAX_TEXT_INPUT_CONVERSATION_ID_BYTES)
                || !write_str_words(out, &p.display_name, MAX_TEXT_INPUT_CONVERSATION_ID_BYTES)
            {
                return fail(out);
            }
        }
        for entry in &self.entries {
            if entry.primary_recipient_ids.len() > MAX_TEXT_INPUT_CONVERSATION_IDS {
                return fail(out);
            }
            let ts = entry.sent_at_unix_ms.raw() as u64;
            out.push(ts as u32);
            out.push((ts >> 32) as u32);
            out.push(entry.primary_recipient_ids.len() as u32);
            let reply = entry.reply_thread_id.as_deref().unwrap_or("");
            if !write_str_words(out, &entry.entry_id, MAX_TEXT_INPUT_CONVERSATION_ID_BYTES)
                || !write_str_words(out, &entry.sender_id, MAX_TEXT_INPUT_CONVERSATION_ID_BYTES)
                || !write_str_words(out, &entry.text, MAX_TEXT_INPUT_CONVERSATION_TEXT_BYTES)
                || !write_str_words(out, reply, MAX_TEXT_INPUT_CONVERSATION_ID_BYTES)
            {
                return fail(out);
            }
            for rid in &entry.primary_recipient_ids {
                if !write_str_words(out, rid, MAX_TEXT_INPUT_CONVERSATION_ID_BYTES) {
                    return fail(out);
                }
            }
            if out.len() - start > MAX_TEXT_INPUT_CONVERSATION_WORDS {
                return fail(out);
            }
        }
        if out.len() - start > MAX_TEXT_INPUT_CONVERSATION_WORDS {
            return fail(out);
        }

        let hash = xxh64_words(&out[start + TEXT_INPUT_CONVERSATION_HASH_START_WORD..], Self::KIND.0);
        out[start] = hash as u32;
        out[start + 1] = (hash >> 32) as u32;
        true
    }

    fn validate(words: &[u32]) -> bool {
        if words.len() < TEXT_INPUT_CONVERSATION_HEADER_WORDS
            || words.len() > MAX_TEXT_INPUT_CONVERSATION_WORDS
        {
            return false;
        }
        if ConversationKind::try_from_u32(words[2]).is_none()
            || ConversationFlags::from_bits(words[3]).is_none()
        {
            return false;
        }
        let self_count = words[4] as usize;
        let primary_count = words[5] as usize;
        let secondary_count = words[6] as usize;
        let participant_count = words[7] as usize;
        let entry_count = words[8] as usize;
        if self_count > MAX_TEXT_INPUT_CONVERSATION_IDS
            || primary_count > MAX_TEXT_INPUT_CONVERSATION_IDS
            || secondary_count > MAX_TEXT_INPUT_CONVERSATION_IDS
            || participant_count > MAX_TEXT_INPUT_CONVERSATION_PARTICIPANTS
            || entry_count > MAX_TEXT_INPUT_CONVERSATION_ENTRIES
        {
            return false;
        }

        let stored_hash = u64::from(words[0]) | (u64::from(words[1]) << 32);
        if stored_hash != xxh64_words(&words[TEXT_INPUT_CONVERSATION_HASH_START_WORD..], Self::KIND.0)
        {
            return false;
        }

        let mut pos = TEXT_INPUT_CONVERSATION_HEADER_WORDS;
        if !validate_str_words(words, &mut pos, MAX_TEXT_INPUT_CONVERSATION_ID_BYTES)
            || !validate_str_words(words, &mut pos, MAX_TEXT_INPUT_CONVERSATION_TEXT_BYTES)
        {
            return false;
        }
        for _ in 0..(self_count + primary_count + secondary_count) {
            if !validate_str_words(words, &mut pos, MAX_TEXT_INPUT_CONVERSATION_ID_BYTES) {
                return false;
            }
        }
        for _ in 0..(participant_count * 2) {
            if !validate_str_words(words, &mut pos, MAX_TEXT_INPUT_CONVERSATION_ID_BYTES) {
                return false;
            }
        }
        for _ in 0..entry_count {
            let Some(&rc_u32) = words.get(pos + 2) else {
                return false;
            };
            let rc = rc_u32 as usize;
            if rc > MAX_TEXT_INPUT_CONVERSATION_IDS {
                return false;
            }
            pos += 3;
            if !validate_str_words(words, &mut pos, MAX_TEXT_INPUT_CONVERSATION_ID_BYTES)
                || !validate_str_words(words, &mut pos, MAX_TEXT_INPUT_CONVERSATION_ID_BYTES)
                || !validate_str_words(words, &mut pos, MAX_TEXT_INPUT_CONVERSATION_TEXT_BYTES)
                || !validate_str_words(words, &mut pos, MAX_TEXT_INPUT_CONVERSATION_ID_BYTES)
            {
                return false;
            }
            for _ in 0..rc {
                if !validate_str_words(words, &mut pos, MAX_TEXT_INPUT_CONVERSATION_ID_BYTES) {
                    return false;
                }
            }
        }
        pos == words.len()
    }

    #[inline(always)]
    fn view<'a>(words: ValidatedWords<'a, Self>) -> Self::View<'a> {
        ConversationContextView::from_validated(words.as_slice())
    }
}
