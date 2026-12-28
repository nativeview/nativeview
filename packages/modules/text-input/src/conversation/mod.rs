//! Zero-allocation conversation context (`nv.res.conversation_context`) for intelligent keyboards,
//! on-device Smart Replies, and OS autofill/writing tools (iOS 18.4+ `UIConversationContext`,
//! Android API 29+ `TextClassifier.suggestConversationActions`, and cross-platform hosts).
//!
//! ## Wire Layout (Little-Endian `u32` Words)
//!
//! Flat word buffer designed for allocation-free binary decoding across Rust, C++, Swift,
//! Java, Kotlin, Dart, and JavaScript. Strings use `nativeview_store`'s canonical length-prefixed
//! UTF-8 word encoding (`[byte_len: u32, padded UTF-8 LE u32 words with zero trailing pad bytes]`):
//!
//! - **Header (9 `u32` words = 36 bytes)**:
//!   - `word[0]`: `hash_lo: u32` (low 32 bits of `xxh64_words(&words[2..], KIND.0)`)
//!   - `word[1]`: `hash_hi: u32` (high 32 bits of `xxh64_words(&words[2..], KIND.0)`)
//!   - `word[2]`: `kind: u32` (`0` = `Message`, `1` = `Mail`)
//!   - `word[3]`: `flags: u32` (`IS_JUNK = 1 << 0`, `RESPONSE_HAS_CUSTOM_SIGNATURE = 1 << 1`)
//!   - `word[4]`: `self_id_count: u32`
//!   - `word[5]`: `primary_recipient_count: u32`
//!   - `word[6]`: `secondary_recipient_count: u32`
//!   - `word[7]`: `participant_count: u32`
//!   - `word[8]`: `entry_count: u32`
//! - **Body (starting at word `9`)**:
//!   1. `thread_id: str_words`
//!   2. `response_subject: str_words`
//!   3. `self_identifiers`: `self_id_count` × `str_words`
//!   4. `primary_recipient_identifiers`: `primary_recipient_count` × `str_words`
//!   5. `secondary_recipient_identifiers`: `secondary_recipient_count` × `str_words`
//!   6. `participants`: `participant_count` × (`id: str_words`, `display_name: str_words`)
//!   7. `entries`: `entry_count` × (`sent_at_lo`, `sent_at_hi`, `entry_recipient_count`,
//!      `entry_id`, `sender_id`, `text`, `reply_thread_id`, `primary_recipient_ids`).

mod view;

use core::ops::{BitAnd, BitOr, BitOrAssign};

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_abi::Key64;
use nativeview_hash::{xxh64, xxh64_words};
use nativeview_store::{FlatResource, ValidatedWords, validate_str_words, write_str_words};

pub use view::{
    ConversationContextView, ConversationEntriesIter, ConversationEntryRef,
    ConversationParticipantRef, ConversationParticipantsIter, ConversationStrIter,
};

nativeview_abi::nv_policy! {
    /// Wire limits, kind discriminants, and bitflags for `nv.res.conversation_context`.
    pub policy TEXT_INPUT_CONVERSATION_POLICY = "text-input-conversation" in PolicyHome::Module("text-input"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/text-input/cxx/include/nv/text_input/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/text-input/apple/Sources/NativeViewTextInputApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/text-input/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/text-input/dart/lib/",
        },
    ];
    /// Number of `u32` words in the `nv.res.conversation_context` header.
    pub const TEXT_INPUT_CONVERSATION_HEADER_WORDS: usize = 9;
    /// First `u32` word index covered by the header `xxh64_words` content hash (`&words[2..]`).
    pub const TEXT_INPUT_CONVERSATION_HASH_START_WORD: usize = 2;
    /// Wire discriminant for a messaging thread (`UIMessageConversationContext`).
    pub const TEXT_INPUT_CONVERSATION_KIND_MESSAGE: u32 = 0;
    /// Wire discriminant for a mail thread (`UIMailConversationContext`).
    pub const TEXT_INPUT_CONVERSATION_KIND_MAIL: u32 = 1;
    /// Flag bit 0: messaging thread is marked as junk/spam.
    pub const TEXT_INPUT_CONVERSATION_FLAG_IS_JUNK: u32 = 1 << 0;
    /// Flag bit 1: mail response uses a custom signature.
    pub const TEXT_INPUT_CONVERSATION_FLAG_RESPONSE_HAS_CUSTOM_SIGNATURE: u32 = 1 << 1;
    /// Maximum identifiers per list (`self_identifiers`, primary/secondary/entry recipients).
    pub const MAX_TEXT_INPUT_CONVERSATION_IDS: usize = 64;
    /// Maximum participant entries (`id` + `display_name`) in one conversation context.
    pub const MAX_TEXT_INPUT_CONVERSATION_PARTICIPANTS: usize = 128;
    /// Maximum message/mail history entries in one conversation context.
    pub const MAX_TEXT_INPUT_CONVERSATION_ENTRIES: usize = 256;
    /// Maximum UTF-8 byte length for any identifier, thread id, or display name.
    pub const MAX_TEXT_INPUT_CONVERSATION_ID_BYTES: usize = 256;
    /// Maximum UTF-8 byte length for any entry text or mail subject.
    pub const MAX_TEXT_INPUT_CONVERSATION_TEXT_BYTES: usize = 8_192;
    /// Maximum total `u32` words permitted in a single `nv.res.conversation_context` payload.
    pub const MAX_TEXT_INPUT_CONVERSATION_WORDS: usize = 65_536;
}

const KNOWN_FLAGS_MASK: u32 =
    TEXT_INPUT_CONVERSATION_FLAG_IS_JUNK | TEXT_INPUT_CONVERSATION_FLAG_RESPONSE_HAS_CUSTOM_SIGNATURE;

/// Conversation transport kind (`Message` vs `Mail`).
///
/// The discriminants are the cross-language policy constants
/// `TEXT_INPUT_CONVERSATION_KIND_{MESSAGE,MAIL}` (locked below); unknown wire values decode as
/// [`Self::Message`] through `from_u32`.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[repr_enum(fallback = Message)]
pub enum ConversationKind {
    /// Instant-messaging / SMS / chat thread (`UIMessageConversationContext`).
    #[default]
    Message = 0,
    /// Email thread (`UIMailConversationContext`).
    Mail = 1,
}

const _: () = {
    assert!(ConversationKind::Message.as_u32() == TEXT_INPUT_CONVERSATION_KIND_MESSAGE);
    assert!(ConversationKind::Mail.as_u32() == TEXT_INPUT_CONVERSATION_KIND_MAIL);
};

/// Bitflags describing conversation metadata.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ConversationFlags(u32);

impl ConversationFlags {
    /// No flags set.
    pub const EMPTY: Self = Self(0);
    /// Messaging thread is marked as junk/spam (`UIMessageConversationContext.isJunk`).
    pub const IS_JUNK: Self = Self(TEXT_INPUT_CONVERSATION_FLAG_IS_JUNK);
    /// Mail response has a custom signature (`UIMailConversationContext.responseHasCustomSignature`).
    pub const RESPONSE_HAS_CUSTOM_SIGNATURE: Self =
        Self(TEXT_INPUT_CONVERSATION_FLAG_RESPONSE_HAS_CUSTOM_SIGNATURE);

    /// Constructs flags from raw bits, truncating unknown high bits.
    #[inline]
    pub const fn from_bits_truncate(bits: u32) -> Self {
        Self(bits & KNOWN_FLAGS_MASK)
    }

    /// Constructs flags from raw bits, returning `None` if any unknown bit is set.
    #[inline]
    pub const fn from_bits(bits: u32) -> Option<Self> {
        if (bits & !KNOWN_FLAGS_MASK) == 0 { Some(Self(bits)) } else { None }
    }

    /// Raw `u32` bitmask.
    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Returns `true` when no flags are set.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` when every flag in `other` is set in `self`.
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns `true` when [`Self::IS_JUNK`] is set.
    #[inline]
    pub const fn is_junk(self) -> bool {
        self.contains(Self::IS_JUNK)
    }

    /// Returns `true` when [`Self::RESPONSE_HAS_CUSTOM_SIGNATURE`] is set.
    #[inline]
    pub const fn response_has_custom_signature(self) -> bool {
        self.contains(Self::RESPONSE_HAS_CUSTOM_SIGNATURE)
    }
}

impl BitOr for ConversationFlags {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: Self) -> Self::Output {
        Self((self.0 | rhs.0) & KNOWN_FLAGS_MASK)
    }
}

impl BitOrAssign for ConversationFlags {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 = (self.0 | rhs.0) & KNOWN_FLAGS_MASK;
    }
}

impl BitAnd for ConversationFlags {
    type Output = Self;
    #[inline]
    fn bitand(self, rhs: Self) -> Self::Output {
        Self(self.0 & rhs.0)
    }
}

/// Owned participant identifier paired with a human-readable display name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConversationParticipant {
    /// Stable participant identifier (handle, email address, user ID, etc.).
    pub id: String,
    /// Human-readable display name (parsed into `NSPersonNameComponents` on Apple platforms).
    pub display_name: String,
}

impl ConversationParticipant {
    /// Creates a new [`ConversationParticipant`].
    #[inline]
    pub fn new(id: impl Into<String>, display_name: impl Into<String>) -> Self {
        Self { id: id.into(), display_name: display_name.into() }
    }
}

/// Zero-cost `#[repr(transparent)]` signed Unix epoch timestamp in milliseconds (`0` = unspecified).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UnixTimestampMs(pub i64);

impl UnixTimestampMs {
    /// Unspecified / Unix epoch (`0`).
    pub const ZERO: Self = Self(0);

    /// Returns the raw signed `i64` millisecond timestamp.
    #[inline(always)]
    pub const fn raw(self) -> i64 {
        self.0
    }
}

impl From<i64> for UnixTimestampMs {
    #[inline(always)]
    fn from(v: i64) -> Self {
        Self(v)
    }
}

impl core::fmt::Display for UnixTimestampMs {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Owned single message or mail entry in a [`ConversationContext`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConversationEntry {
    /// Unique identifier for this message/mail entry.
    pub entry_id: String,
    /// Identifier of the sender (matches a participant or self identifier).
    pub sender_id: String,
    /// Plain-text body of the entry.
    pub text: String,
    /// Timestamp in milliseconds since the Unix epoch (`0` = unspecified).
    pub sent_at_unix_ms: UnixTimestampMs,
    /// Optional parent thread identifier when replying inline to a sub-thread.
    pub reply_thread_id: Option<String>,
    /// Primary recipient identifiers for this entry.
    pub primary_recipient_ids: Vec<String>,
}

impl ConversationEntry {
    /// Creates a new [`ConversationEntry`] with default timestamp (`0`), no reply thread, and no
    /// per-entry recipients.
    #[inline]
    pub fn new(
        entry_id: impl Into<String>,
        sender_id: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        Self {
            entry_id: entry_id.into(),
            sender_id: sender_id.into(),
            text: text.into(),
            sent_at_unix_ms: UnixTimestampMs::ZERO,
            reply_thread_id: None,
            primary_recipient_ids: Vec::new(),
        }
    }

    /// Sets the entry timestamp in milliseconds since the Unix epoch.
    #[inline]
    pub fn sent_at_unix_ms(mut self, unix_ms: impl Into<UnixTimestampMs>) -> Self {
        self.sent_at_unix_ms = unix_ms.into();
        self
    }

    /// Sets an inline reply thread identifier (`""` clears it to `None`).
    #[inline]
    pub fn reply_to(mut self, reply_thread_id: impl Into<String>) -> Self {
        let s = reply_thread_id.into();
        self.reply_thread_id = if s.is_empty() { None } else { Some(s) };
        self
    }

    /// Appends a primary recipient identifier for this entry.
    #[inline]
    pub fn primary_recipient(mut self, id: impl Into<String>) -> Self {
        self.primary_recipient_ids.push(id.into());
        self
    }

    /// Extends this entry's primary recipient identifiers from an iterator.
    #[inline]
    pub fn primary_recipients<I, S>(mut self, ids: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.primary_recipient_ids.extend(ids.into_iter().map(Into::into));
        self
    }
}

/// Owned conversation context payload encoded as a canonical [`FlatResource`]
/// (`"nv.res.conversation_context"`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConversationContext {
    /// Transport kind (`Message` or `Mail`).
    pub kind: ConversationKind,
    /// Conversation metadata bitflags.
    pub flags: ConversationFlags,
    /// Stable thread identifier.
    pub thread_id: String,
    /// Subject line for mail responses (empty for messaging threads).
    pub response_subject: String,
    /// Identifiers representing the local user ("me").
    pub self_identifiers: Vec<String>,
    /// Primary recipients of the response being composed.
    pub primary_recipient_identifiers: Vec<String>,
    /// Secondary recipients (CC/BCC) for mail responses.
    pub secondary_recipient_identifiers: Vec<String>,
    /// Mapping from participant identifiers to human-readable display names.
    pub participants: Vec<ConversationParticipant>,
    /// Chronological conversation history entries.
    pub entries: Vec<ConversationEntry>,
}

impl ConversationContext {
    /// Starts building a messaging conversation context (`UIMessageConversationContext`).
    #[inline]
    pub fn message(thread_id: impl Into<String>) -> Self {
        Self { kind: ConversationKind::Message, thread_id: thread_id.into(), ..Self::default() }
    }

    /// Starts building a mail conversation context (`UIMailConversationContext`).
    #[inline]
    pub fn mail(thread_id: impl Into<String>) -> Self {
        Self { kind: ConversationKind::Mail, thread_id: thread_id.into(), ..Self::default() }
    }

    /// Sets or clears [`ConversationFlags::IS_JUNK`].
    #[inline]
    pub fn is_junk(mut self, junk: bool) -> Self {
        if junk {
            self.flags |= ConversationFlags::IS_JUNK;
        } else {
            self.flags = ConversationFlags(self.flags.bits() & !ConversationFlags::IS_JUNK.bits());
        }
        self
    }

    /// Sets the mail response subject line.
    #[inline]
    pub fn response_subject(mut self, subject: impl Into<String>) -> Self {
        self.response_subject = subject.into();
        self
    }

    /// Sets or clears [`ConversationFlags::RESPONSE_HAS_CUSTOM_SIGNATURE`].
    #[inline]
    pub fn response_has_custom_signature(mut self, has_custom_signature: bool) -> Self {
        if has_custom_signature {
            self.flags |= ConversationFlags::RESPONSE_HAS_CUSTOM_SIGNATURE;
        } else {
            self.flags = ConversationFlags(
                self.flags.bits() & !ConversationFlags::RESPONSE_HAS_CUSTOM_SIGNATURE.bits(),
            );
        }
        self
    }

    /// Registers the local user: adds `id` to `self_identifiers` and `(id, display_name)` to
    /// `participants`.
    #[inline]
    pub fn me(mut self, id: impl Into<String>, display_name: impl Into<String>) -> Self {
        let id = id.into();
        self.self_identifiers.push(id.clone());
        self.participants.push(ConversationParticipant::new(id, display_name));
        self
    }

    /// Adds a participant `(id, display_name)`.
    #[inline]
    pub fn participant(mut self, id: impl Into<String>, display_name: impl Into<String>) -> Self {
        self.participants.push(ConversationParticipant::new(id, display_name));
        self
    }

    /// Appends a primary recipient identifier.
    #[inline]
    pub fn primary_recipient(mut self, id: impl Into<String>) -> Self {
        self.primary_recipient_identifiers.push(id.into());
        self
    }

    /// Appends a secondary recipient identifier (mail CC/BCC).
    #[inline]
    pub fn secondary_recipient(mut self, id: impl Into<String>) -> Self {
        self.secondary_recipient_identifiers.push(id.into());
        self
    }

    /// Appends a message entry with a deterministically generated `entry_id`.
    pub fn say(mut self, sender_id: impl Into<String>, text: impl Into<String>) -> Self {
        let sender_id = sender_id.into();
        let text = text.into();
        let idx = self.entries.len();
        let seed = xxh64(self.thread_id.as_bytes(), idx as u64);
        let h1 = xxh64(sender_id.as_bytes(), seed);
        let h2 = xxh64(text.as_bytes(), h1);
        let entry_id = format!("nv-{idx}-{:08x}", h2 as u32);
        self.entries.push(ConversationEntry::new(entry_id, sender_id, text));
        self
    }

    /// Appends an explicit [`ConversationEntry`].
    #[inline]
    pub fn entry(mut self, entry: ConversationEntry) -> Self {
        self.entries.push(entry);
        self
    }
}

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
