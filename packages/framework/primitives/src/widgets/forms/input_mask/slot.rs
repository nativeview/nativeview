//! Slot predicates and the shared reverse index for custom transforms.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};

/// Character predicate and optional normalization transform for one editable mask slot.
#[derive(Clone, Copy)]
pub enum MaskSlotKind {
    /// Matches ASCII digits `'0'..='9'`.
    Digit,
    /// Matches Unicode alphabetic characters (`char::is_alphabetic`).
    Alpha,
    /// Matches Unicode alphanumeric characters (`char::is_alphanumeric`).
    Alphanumeric,
    /// Matches ASCII letters and stores them in uppercase.
    AsciiUppercase,
    /// Matches ASCII letters and stores them in lowercase.
    AsciiLowercase,
    /// Accepts any Unicode scalar unchanged.
    Identity,
    /// A pure function on Unicode scalars. `Some(out)` accepts and transforms, `None` rejects.
    /// Restoring saved output can query the function on any scalar, including untyped ones.
    Custom(fn(char) -> Option<char>),
}

impl core::fmt::Debug for MaskSlotKind {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Digit => f.write_str("Digit"),
            Self::Alpha => f.write_str("Alpha"),
            Self::Alphanumeric => f.write_str("Alphanumeric"),
            Self::AsciiUppercase => f.write_str("AsciiUppercase"),
            Self::AsciiLowercase => f.write_str("AsciiLowercase"),
            Self::Identity => f.write_str("Identity"),
            Self::Custom(_) => f.write_str("Custom(..)"),
        }
    }
}

impl PartialEq for MaskSlotKind {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Custom(a), Self::Custom(b)) => core::ptr::fn_addr_eq(*a, *b),
            _ => core::mem::discriminant(self) == core::mem::discriminant(other),
        }
    }
}

impl Eq for MaskSlotKind {}

impl MaskSlotKind {
    /// Validates and optionally normalizes a candidate input character for this slot.
    #[inline]
    #[must_use]
    pub fn accept(self, ch: char) -> Option<char> {
        match self {
            Self::Digit => ch.is_ascii_digit().then_some(ch),
            Self::Alpha => ch.is_alphabetic().then_some(ch),
            Self::Alphanumeric => ch.is_alphanumeric().then_some(ch),
            Self::AsciiUppercase => ch.is_ascii_alphabetic().then(|| ch.to_ascii_uppercase()),
            Self::AsciiLowercase => ch.is_ascii_alphabetic().then(|| ch.to_ascii_lowercase()),
            Self::Identity => Some(ch),
            Self::Custom(f) => f(ch),
        }
    }
}

// A transform need not accept its own output. Its image is a property of the
// function alone, independent of slots, user input, or which clone was used.
// Index short UTF-8 inputs first. Only a miss needs to examine the rest
// of Unicode. Each index is bounded by one bit per code point.
pub(super) struct Alphabet {
    pub(super) kind: MaskSlotKind,
    short: OnceLock<Box<[u64]>>,
    long: OnceLock<Box<[u64]>>,
}

impl Alphabet {
    // Keep at most 16 recently used callbacks (4.25 MiB even for two dense
    // Unicode maps per callback). Live patterns keep their own references.
    // Publish the empty locks first so competing fields initialize them once.
    pub(super) fn shared(kind: MaskSlotKind) -> Arc<Self> {
        static CACHE: Mutex<VecDeque<Arc<Alphabet>>> = Mutex::new(VecDeque::new());
        let mut cache = CACHE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(i) = cache.iter().position(|a| a.kind == kind)
            && let Some(entry) = cache.remove(i)
        {
            cache.push_front(Arc::clone(&entry));
            return entry;
        }
        let entry = Arc::new(Self {
            kind,
            short: OnceLock::new(),
            long: OnceLock::new(),
        });
        const CAPACITY: usize = 16;
        cache.truncate(CAPACITY - 1);
        cache.push_front(Arc::clone(&entry));
        entry
    }

    pub(super) fn contains(&self, ch: char) -> bool {
        self.lookup(ch, &self.short, char::MIN..='\u{7ff}')
            || self.lookup(ch, &self.long, '\u{800}'..=char::MAX)
    }

    fn lookup(
        &self,
        ch: char,
        index: &OnceLock<Box<[u64]>>,
        inputs: impl Iterator<Item = char>,
    ) -> bool {
        let bits = index.get_or_init(|| {
            let mut bits = Vec::new();
            for output in inputs.filter_map(|c| self.kind.accept(c)) {
                let index = output as usize / 64;
                if index >= bits.len() {
                    bits.resize(index + 1, 0);
                }
                bits[index] |= 1 << (output as u32 % 64);
            }
            bits.into_boxed_slice()
        });
        bits.get(ch as usize / 64)
            .is_some_and(|word| word & (1 << (ch as u32 % 64)) != 0)
    }
}
