//! Declarative slot grammar ([`MaskPattern`], [`MaskToken`], [`MaskSlotKind`]), presets,
//! formatting/extraction, validation state, and exact UTF-8 display↔raw caret mapping for
//! [`super::InputMaskState`].

use std::sync::{Arc, OnceLock};

/// Character predicate and optional normalization transform for one editable mask slot.
#[derive(Clone, Copy)]
pub enum MaskSlotKind {
    /// Matches ASCII digits `'0'..='9'`.
    Digit,
    /// Matches Unicode alphabetic characters (`char::is_alphabetic`).
    Alpha,
    /// Matches Unicode alphanumeric characters (`char::is_alphanumeric`).
    Alphanumeric,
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
            Self::Custom(_) => f.write_str("Custom(..)"),
        }
    }
}

impl PartialEq for MaskSlotKind {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Digit, Self::Digit)
            | (Self::Alpha, Self::Alpha)
            | (Self::Alphanumeric, Self::Alphanumeric) => true,
            (Self::Custom(a), Self::Custom(b)) => core::ptr::fn_addr_eq(*a, *b),
            _ => false,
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
            Self::Custom(f) => f(ch),
        }
    }
}

/// One token in a compiled [`MaskPattern`]: either an editable slot or a fixed literal delimiter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaskToken {
    /// Editable character slot matching [`MaskSlotKind`].
    Slot(MaskSlotKind),
    /// Fixed literal delimiter inserted automatically during formatting.
    Literal(char),
}

/// Completion / validation state of a masked input value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaskValidationState {
    /// Zero editable slots are filled.
    Empty,
    /// Some (but not all) editable slots are filled.
    Incomplete {
        /// Number of filled slots.
        filled: usize,
        /// Total number of slots required by the mask.
        total: usize,
    },
    /// Every editable slot in the mask is filled with a valid character.
    Complete,
}

impl MaskValidationState {
    /// Returns `true` when every slot in the mask is filled.
    #[inline]
    #[must_use]
    pub const fn is_complete(self) -> bool {
        matches!(self, Self::Complete)
    }

    /// Returns `true` when no slots are filled.
    #[inline]
    #[must_use]
    pub const fn is_empty(self) -> bool {
        matches!(self, Self::Empty)
    }
}

// A transform need not accept its own output. Its image is a property of the
// function alone, independent of slots, user input, or which clone was used.
// Index short UTF-8 inputs first. Only a miss needs to examine the rest
// of Unicode. Each index is bounded by one bit per code point.
struct Alphabet {
    kind: MaskSlotKind,
    short: OnceLock<Box<[u64]>>,
    long: OnceLock<Box<[u64]>>,
}

impl Alphabet {
    fn contains(&self, ch: char) -> bool {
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

/// Declarative input mask compiled from a grammar string (`'9'` digit, `'a'` alpha, `'*'`
/// alphanumeric, `'\\'` escape for literal characters) or explicit [`MaskToken`] list.
#[derive(Clone)]
pub struct MaskPattern {
    tokens: Vec<MaskToken>,
    guide_char: Option<char>,
    alphabets: Vec<Arc<Alphabet>>,
}

impl core::fmt::Debug for MaskPattern {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("MaskPattern")
            .field("tokens", &self.tokens)
            .field("guide_char", &self.guide_char)
            .finish()
    }
}

impl PartialEq for MaskPattern {
    fn eq(&self, other: &Self) -> bool {
        self.tokens == other.tokens && self.guide_char == other.guide_char
    }
}

impl Eq for MaskPattern {}

impl MaskPattern {
    /// Parses a mask grammar string:
    /// - `'9'` → [`MaskSlotKind::Digit`]
    /// - `'a'` → [`MaskSlotKind::Alpha`]
    /// - `'*'` → [`MaskSlotKind::Alphanumeric`]
    /// - `'\\'` followed by any char `c` → [`MaskToken::Literal(c)`]
    /// - Any other character → [`MaskToken::Literal`]
    #[must_use]
    pub fn parse(spec: &str) -> Self {
        let mut tokens = Vec::with_capacity(spec.len());
        let mut chars = spec.chars();
        while let Some(ch) = chars.next() {
            match ch {
                '\\' => {
                    if let Some(escaped) = chars.next() {
                        tokens.push(MaskToken::Literal(escaped));
                    }
                }
                '9' => tokens.push(MaskToken::Slot(MaskSlotKind::Digit)),
                'a' => tokens.push(MaskToken::Slot(MaskSlotKind::Alpha)),
                '*' => tokens.push(MaskToken::Slot(MaskSlotKind::Alphanumeric)),
                lit => tokens.push(MaskToken::Literal(lit)),
            }
        }
        Self::custom(tokens)
    }

    /// Constructs a mask directly from compiled [`MaskToken`]s (enabling [`MaskSlotKind::Custom`]).
    #[must_use]
    pub fn custom(tokens: Vec<MaskToken>) -> Self {
        let mut alphabets: Vec<Arc<Alphabet>> = Vec::new();
        for &token in &tokens {
            if let MaskToken::Slot(kind @ MaskSlotKind::Custom(_)) = token
                && !alphabets.iter().any(|a| a.kind == kind)
            {
                alphabets.push(Arc::new(Alphabet {
                    kind,
                    short: OnceLock::new(),
                    long: OnceLock::new(),
                }));
            }
        }
        Self {
            alphabets,
            tokens,
            guide_char: None,
        }
    }

    /// Configures an optional placeholder guide character (e.g. `Some('_')`) rendered for
    /// unfilled slots when formatting non-empty values.
    #[must_use]
    pub const fn with_guide(mut self, guide: Option<char>) -> Self {
        self.guide_char = guide;
        self
    }

    /// Preset US phone number mask: `"(999) 999-9999"`.
    #[must_use]
    pub fn us_phone() -> Self {
        Self::parse("(999) 999-9999")
    }

    /// Preset US date mask: `"99/99/9999"`.
    #[must_use]
    pub fn date_mdy() -> Self {
        Self::parse("99/99/9999")
    }

    /// Preset ISO-8601 date mask: `"9999-99-99"`.
    #[must_use]
    pub fn date_iso() -> Self {
        Self::parse("9999-99-99")
    }

    /// Preset 16-digit payment card mask: `"9999 9999 9999 9999"`.
    #[must_use]
    pub fn credit_card() -> Self {
        Self::parse("9999 9999 9999 9999")
    }

    /// Preset 24-hour time mask: `"99:99"`.
    #[must_use]
    pub fn time_24h() -> Self {
        Self::parse("99:99")
    }

    /// Underlying compiled token slice.
    #[inline]
    #[must_use]
    pub fn tokens(&self) -> &[MaskToken] {
        &self.tokens
    }

    /// Optional placeholder guide character.
    #[inline]
    #[must_use]
    pub const fn guide_char(&self) -> Option<char> {
        self.guide_char
    }

    /// Total number of editable slots in this mask.
    #[inline]
    #[must_use]
    pub fn slot_count(&self) -> usize {
        self.slots().count()
    }

    /// Returns `true` when this mask has at least one slot and every slot is [`MaskSlotKind::Digit`].
    #[inline]
    #[must_use]
    pub fn is_digits_only(&self) -> bool {
        let mut slots = self.slots().peekable();
        slots.peek().is_some() && slots.all(|kind| kind == MaskSlotKind::Digit)
    }

    /// Builds a clean placeholder hint string (e.g. `"(___) ___-____"` using `guide_char` or `'_'`).
    #[must_use]
    pub fn placeholder_hint(&self) -> String {
        let g = self.guide_char.unwrap_or('_');
        let mut out = String::with_capacity(self.tokens.len());
        for &tok in &self.tokens {
            match tok {
                MaskToken::Slot(_) => out.push(g),
                MaskToken::Literal(c) => out.push(c),
            }
        }
        out
    }

    pub(super) fn slots(&self) -> impl Iterator<Item = MaskSlotKind> {
        self.tokens.iter().filter_map(|token| match *token {
            MaskToken::Slot(kind) => Some(kind),
            MaskToken::Literal(_) => None,
        })
    }

    /// Returns the `slot_idx`-th editable slot, if any.
    #[inline]
    #[must_use]
    pub fn slot_kind(&self, slot_idx: usize) -> Option<MaskSlotKind> {
        self.slots().nth(slot_idx)
    }

    /// Extracts valid raw slot characters from arbitrary input text, skipping matching mask
    /// literals at their expected positions and rejecting invalid characters.
    #[must_use]
    pub fn extract_raw(&self, input: &str) -> String {
        if !self.alphabets.is_empty() {
            // A literal may also be a valid normalized slot. Prefer raw when
            // every character fits, and the display when separators add length.
            let formatted_first = input.chars().nth(self.slot_count()).is_some();
            if let Some(raw) = self
                .read_normalized(input, formatted_first)
                .or_else(|| self.read_normalized(input, !formatted_first))
            {
                return raw;
            }
        }
        self.extract_raw_from_slot(input, 0)
    }

    // A parent can return either the display or the raw slots. Verify that layout
    // up to capacity and preserve only proven outputs. Ordinary input still uses
    // the literal disambiguation below (a leading 1 can itself be slot data).
    fn read_normalized(&self, input: &str, formatted: bool) -> Option<String> {
        let tokens = self
            .tokens
            .iter()
            .filter(|token| formatted || matches!(token, MaskToken::Slot(_)));
        let mut raw = String::new();
        let mut transformed = false;
        let mut guided = false;
        for (&token, ch) in tokens.zip(input.chars()) {
            match token {
                MaskToken::Literal(c) if c == ch => {}
                MaskToken::Literal(_) => return None,
                MaskToken::Slot(_) if formatted && self.guide_char == Some(ch) => guided = true,
                MaskToken::Slot(_) if guided => return None,
                MaskToken::Slot(kind) => {
                    let accepted = kind.accept(ch);
                    if accepted != Some(ch) && self.is_output(kind, ch) {
                        transformed = true;
                    } else {
                        accepted?;
                    }
                    raw.push(ch);
                }
            }
        }
        transformed.then(|| self.sanitize_raw(&raw))
    }

    /// Extracts valid raw characters starting from slot `start_slot`.
    ///
    /// Literals in the input that repeat those of the mask are left out, also when their separators
    /// are missing (`"+1 (415) 555-0199"` and `"+14155550199"` for `\+1 (999) 999-9999`). A character
    /// that a slot takes stays, even when a literal next to it is the same: a typed `'1'` in that
    /// mask, `'0'` in `"0x****"`, or `'2'` in `"2099-99-99"`.
    #[must_use]
    pub fn extract_raw_from_slot(&self, input: &str, start_slot: usize) -> String {
        let mut raw = String::new();
        let mut token_idx = if start_slot == 0 {
            0
        } else {
            self.token_index_of_slot(start_slot - 1)
                .map_or(self.tokens.len(), |i| i + 1)
        };
        let chars: Vec<char> = input
            .chars()
            .filter(|&ch| self.guide_char != Some(ch))
            .collect();
        let mut pos = 0usize;

        while pos < chars.len() {
            let tokens = &self.tokens[token_idx..];
            let Some((run_len, kind)) =
                tokens
                    .iter()
                    .enumerate()
                    .find_map(|(i, token)| match *token {
                        MaskToken::Slot(kind) => Some((i, kind)),
                        MaskToken::Literal(_) => None,
                    })
            else {
                break;
            };
            if let Some(len) = repeated_literals(&tokens[..run_len], kind, &chars[pos..], tokens) {
                pos += len;
                token_idx += run_len;
                continue;
            }
            if let Some(accepted) = kind.accept(chars[pos]) {
                raw.push(accepted);
                token_idx += run_len + 1;
            }
            pos += 1;
        }
        raw
    }

    /// Formats a raw (unmasked) string according to this mask pattern, discarding invalid chars
    /// and stopping once all slots are filled.
    #[must_use]
    pub fn format_raw(&self, raw_input: &str) -> String {
        self.format_normalized(&self.sanitize_raw(raw_input))
    }

    /// The output of a custom slot need not be a valid *input* to that same slot.
    pub(super) fn format_normalized(&self, clean: &str) -> String {
        if clean.is_empty() {
            return String::new();
        }
        let mut out = String::with_capacity(self.tokens.len());
        let mut raw_chars = clean.chars().peekable();
        for &tok in &self.tokens {
            match tok {
                MaskToken::Literal(lit) => {
                    if raw_chars.peek().is_some() || self.guide_char.is_some() {
                        out.push(lit);
                    } else {
                        break;
                    }
                }
                MaskToken::Slot(_) => {
                    if let Some(ch) = raw_chars.next() {
                        out.push(ch);
                    } else if let Some(g) = self.guide_char {
                        out.push(g);
                    } else {
                        break;
                    }
                }
            }
        }
        out
    }

    fn is_output(&self, kind: MaskSlotKind, ch: char) -> bool {
        self.alphabets
            .iter()
            .any(|a| a.kind == kind && a.contains(ch))
    }

    pub(super) fn accept_raw(&self, kind: MaskSlotKind, ch: char) -> Option<char> {
        kind.accept(ch)
            .or_else(|| self.is_output(kind, ch).then_some(ch))
    }

    fn accepted<'a>(&'a self, raw: &'a str) -> impl Iterator<Item = char> + 'a {
        let mut input = raw.chars();
        self.slots()
            .map_while(move |kind| input.find_map(|ch| self.accept_raw(kind, ch)))
    }

    /// Preserves a value made entirely of slot outputs. Otherwise interpret it as
    /// input, so an input-only first character disambiguates a shift like abc → bcd.
    #[must_use]
    pub fn sanitize_raw(&self, raw: &str) -> String {
        if !self.alphabets.is_empty()
            && self
                .slots()
                .zip(raw.chars())
                .all(|(kind, ch)| kind.accept(ch) == Some(ch) || self.is_output(kind, ch))
        {
            return raw.chars().take(self.slot_count()).collect();
        }
        self.accepted(raw).collect()
    }

    /// Evaluates completion for raw input or normalized slot outputs.
    #[must_use]
    pub fn validate(&self, raw: &str) -> MaskValidationState {
        self.completion(self.accepted(raw).count())
    }

    pub(super) fn validate_normalized(&self, raw: &str) -> MaskValidationState {
        self.completion(raw.chars().count())
    }

    fn completion(&self, filled: usize) -> MaskValidationState {
        let total = self.slot_count();
        if filled == 0 {
            MaskValidationState::Empty
        } else if filled >= total {
            MaskValidationState::Complete
        } else {
            MaskValidationState::Incomplete { filled, total }
        }
    }

    /// Returns the token index of the `slot_idx`-th editable slot.
    #[must_use]
    pub fn token_index_of_slot(&self, slot_idx: usize) -> Option<usize> {
        let mut seen = 0usize;
        for (idx, tok) in self.tokens.iter().enumerate() {
            if matches!(tok, MaskToken::Slot(_)) {
                if seen == slot_idx {
                    return Some(idx);
                }
                seen += 1;
            }
        }
        None
    }

    /// Maps a display character offset within a formatted string to the number of raw slots
    /// strictly before `display_char_pos`.
    #[must_use]
    pub fn raw_index_from_display_char(&self, raw_len: usize, display_char_pos: usize) -> usize {
        if raw_len == 0 {
            return 0;
        }
        let mut seen_slots = 0usize;
        let limit = display_char_pos.min(self.tokens.len());
        for &tok in self.tokens.iter().take(limit) {
            if matches!(tok, MaskToken::Slot(_)) {
                if seen_slots >= raw_len {
                    break;
                }
                seen_slots += 1;
            }
        }
        seen_slots
    }

    /// Maps a raw slot cursor position (`0..=raw_len`) to a display character offset inside the
    /// formatted string.
    ///
    /// When `advance_past_literals` is `true` (after typing/pasting), advances past any trailing
    /// literal delimiters up to the next editable slot (when within formatted bounds) so the caret
    /// is immediately ready for the next keystroke. Literals before the first slot are always
    /// passed: nothing can be typed in front of them.
    #[must_use]
    pub fn display_char_from_raw_index(
        &self,
        formatted_chars_len: usize,
        raw_len: usize,
        raw_pos: usize,
        advance_past_literals: bool,
    ) -> usize {
        if formatted_chars_len == 0 || raw_len == 0 {
            return 0;
        }
        let clamped_raw = raw_pos.min(raw_len);
        let mut seen_slots = 0usize;
        let mut pos = 0usize;
        for &tok in &self.tokens {
            if pos >= formatted_chars_len {
                break;
            }
            match tok {
                MaskToken::Literal(_) => {
                    if seen_slots < clamped_raw || advance_past_literals || clamped_raw == 0 {
                        pos += 1;
                    } else {
                        break;
                    }
                }
                MaskToken::Slot(_) => {
                    if seen_slots < clamped_raw {
                        seen_slots += 1;
                        pos += 1;
                    } else {
                        break;
                    }
                }
            }
        }
        pos.min(formatted_chars_len)
    }
}

/// Number of characters at the start of `input` that repeat `run`, the literals before a slot of
/// `kind`, or `None` when the input continues with slot characters.
///
/// Separators (literals the slot does not take) may be missing. Every literal the slot would take
/// must be there, and either a separator or more input has to tell it from a typed character.
fn repeated_literals(
    run: &[MaskToken],
    kind: MaskSlotKind,
    input: &[char],
    remaining: &[MaskToken],
) -> Option<usize> {
    let mut len = 0usize;
    let mut has_separator = false;
    let mut is_complete = !run.is_empty();
    for token in run {
        let MaskToken::Literal(literal) = *token else {
            return None;
        };
        let is_separator = kind.accept(literal).is_none();
        if input.get(len) == Some(&literal) {
            len += 1;
            has_separator |= is_separator;
        } else if is_separator {
            is_complete = false;
        } else {
            return None;
        }
    }
    if len == 0 || has_separator {
        return has_separator.then_some(len);
    }
    // A numeric prefix can itself be valid raw data. Only consume it with evidence:
    // an explicit separator, or more valid digits than the remaining slots can hold.
    let capacity = remaining
        .iter()
        .filter(|t| matches!(t, MaskToken::Slot(_)))
        .count();
    let overflow = input.iter().filter(|&&c| kind.accept(c).is_some()).count() > capacity;
    let formatted = is_complete && remaining.iter().zip(input).skip(len).any(|(token, &ch)| {
        matches!(token, MaskToken::Literal(c) if *c == ch && kind.accept(ch).is_none())
    });
    (overflow || formatted).then_some(len)
}

/// Converts a character offset into a UTF-8 byte offset inside `s` (clamped safely to `s.len()`).
#[inline]
#[must_use]
pub fn char_to_byte(s: &str, char_pos: usize) -> usize {
    s.char_indices()
        .nth(char_pos)
        .map_or(s.len(), |(byte_idx, _)| byte_idx)
}

/// Converts a UTF-8 byte offset into a character offset inside `s` (clamped safely to char boundaries).
#[inline]
#[must_use]
pub fn byte_to_char(s: &str, byte_pos: usize) -> usize {
    let clamped = byte_pos.min(s.len());
    s.char_indices()
        .take_while(|&(byte_idx, _)| byte_idx < clamped)
        .count()
}
