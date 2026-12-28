//! Composable paste-with-intent controller turning pasted `http(s)` URLs into rich preview cards
//! with lossless one-step Undo back to the exact original pasted text.

use nativeview_abi::EventFlags;
use nativeview_reactive::{LocalSignal, StoredValue};

use super::smart_text::is_composing_flags;

/// Zero-allocation parsed view of a pasted `http://` or `https://` URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UrlIntentSlice<'a> {
    /// Trimmed URL string slice.
    pub raw: &'a str,
    /// Host (and optional `:port`) portion (e.g. `"docs.nativeview.org"`).
    pub host: &'a str,
    /// Path + query + fragment portion (e.g. `"/guides/craft"`, or `""` for root).
    pub path: &'a str,
    /// `true` for `https://`, `false` for `http://`.
    pub is_https: bool,
}

#[inline]
const fn is_valid_host_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b':' | b'[' | b']')
}

/// Validates and slices a pasted string as an `http://` or `https://` URL with **zero heap
/// allocations** and UTF-8 boundary safety across arbitrary multi-byte inputs (e.g. CJK).
pub fn detect_pasted_url(pasted: &str) -> Option<UrlIntentSlice<'_>> {
    let trimmed = pasted.trim();
    let bytes = trimmed.as_bytes();
    if bytes.is_empty()
        || bytes
            .iter()
            .any(|&b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return None;
    }

    // Check ASCII scheme prefixes strictly on raw byte slices before slicing `&str` so multi-byte
    // UTF-8 inputs like `"你好世界"` (12 bytes) can never panic on non-char-boundary offsets!
    let (is_https, rest) = if bytes.len() >= 8 && bytes[..8].eq_ignore_ascii_case(b"https://") {
        (true, &trimmed[8..])
    } else if bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"http://") {
        (false, &trimmed[7..])
    } else {
        return None;
    };

    if rest.is_empty() {
        return None;
    }

    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    if !authority.bytes().all(is_valid_host_byte) {
        return None;
    }
    let host_only = authority.split(':').next().unwrap_or(authority);
    let plausible_host = host_only.eq_ignore_ascii_case("localhost")
        || authority.starts_with('[')
        || (host_only.contains('.')
            && !host_only.starts_with('.')
            && !host_only.ends_with('.')
            && !host_only.contains(".."));
    if !plausible_host {
        return None;
    }

    Some(UrlIntentSlice {
        raw: trimmed,
        host: authority,
        path: &rest[authority_end..],
        is_https,
    })
}

/// Representation state of an intercepted paste entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteIntentKind {
    /// Kept or reverted as plain raw text.
    PlainText,
    /// Upgraded into a rich URL preview card (reversible via Undo).
    RichUrlCard,
}

/// One paste item tracked by [`PasteIntentController`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasteEntry {
    /// Monotonic unique identifier.
    pub id: u64,
    /// Exact untrimmed original pasted string preserved for lossless one-step Undo.
    pub raw_text: String,
    /// Active presentation (`RichUrlCard` or reverted `PlainText`).
    pub kind: PasteIntentKind,
    /// Extracted host when parsed as URL.
    pub host: Option<String>,
    /// Extracted path/query when parsed as URL.
    pub path: Option<String>,
    /// Whether the pasted URL used HTTPS.
    pub is_https: bool,
}

/// Outcome returned when intercepting a paste or undoing a conversion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasteInterceptOutcome {
    /// Paste was not a standalone URL; let the host insert it as ordinary text.
    PassThrough,
    /// Pasted URL was promoted to a rich preview card (`entry_id` can be undone to raw text).
    ConvertedToCard {
        /// Identifier of the newly created [`PasteEntry`].
        entry_id: u64,
    },
    /// A previously converted URL card was reverted back to its exact original raw text.
    RevertedToRaw {
        /// Identifier of the reverted [`PasteEntry`].
        entry_id: u64,
        /// Exact original untrimmed pasted string to restore into the editor/canvas.
        raw_text: String,
    },
}

/// Headless paste-interceptor controller turning pasted URLs into rich preview cards with
/// lossless one-step Undo back to the exact untrimmed raw text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PasteIntentController {
    next_id: u64,
    entries: Vec<PasteEntry>,
    last_converted_id: Option<u64>,
}

impl PasteIntentController {
    /// Creates an empty [`PasteIntentController`].
    #[inline]
    pub const fn new() -> Self {
        Self {
            next_id: 1,
            entries: Vec::new(),
            last_converted_id: None,
        }
    }

    /// Borrows all tracked paste entries in insertion order.
    #[inline]
    pub fn entries(&self) -> &[PasteEntry] {
        &self.entries
    }

    /// Looks up an entry by `id`.
    #[inline]
    pub fn get(&self, id: u64) -> Option<&PasteEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Returns `true` when the most recent URL-to-card conversion can be undone in one step.
    #[inline]
    pub fn can_undo_last(&self) -> bool {
        self.last_converted_id.is_some_and(|id| {
            self.entries
                .iter()
                .any(|e| e.id == id && e.kind == PasteIntentKind::RichUrlCard)
        })
    }

    /// Intercepts a clipboard paste payload. Standalone `http(s)` URLs are promoted to a
    /// [`PasteIntentKind::RichUrlCard`] while preserving the exact untrimmed `pasted` string for
    /// lossless Undo.
    pub fn intercept_paste(&mut self, pasted: &str) -> PasteInterceptOutcome {
        let Some(url) = detect_pasted_url(pasted) else {
            self.last_converted_id = None;
            return PasteInterceptOutcome::PassThrough;
        };
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.entries.push(PasteEntry {
            id,
            raw_text: pasted.to_owned(),
            kind: PasteIntentKind::RichUrlCard,
            host: Some(url.host.to_owned()),
            path: Some(url.path.to_owned()),
            is_https: url.is_https,
        });
        self.last_converted_id = Some(id);
        PasteInterceptOutcome::ConvertedToCard { entry_id: id }
    }

    /// Reverts a specific rich URL card back to its exact original untrimmed text.
    pub fn revert_to_raw(&mut self, entry_id: u64) -> Option<PasteInterceptOutcome> {
        let entry = self.entries.iter_mut().find(|e| e.id == entry_id)?;
        if entry.kind != PasteIntentKind::RichUrlCard {
            return None;
        }
        entry.kind = PasteIntentKind::PlainText;
        if self.last_converted_id == Some(entry_id) {
            self.last_converted_id = None;
        }
        Some(PasteInterceptOutcome::RevertedToRaw {
            entry_id,
            raw_text: entry.raw_text.clone(),
        })
    }

    /// One-step Undo for the most recently converted URL preview card.
    pub fn undo_last(&mut self) -> Option<PasteInterceptOutcome> {
        let id = self.last_converted_id?;
        self.revert_to_raw(id)
    }

    /// Handles `Cmd/Ctrl+Z` immediately after a URL paste conversion (ignoring IME composition).
    pub fn handle_undo_key(
        &mut self,
        key: &str,
        flags: EventFlags,
        is_apple: bool,
    ) -> Option<PasteInterceptOutcome> {
        if is_composing_flags(flags)
            || flags.contains(EventFlags::MOD_SHIFT)
            || flags.contains(EventFlags::MOD_ALT)
        {
            return None;
        }
        let has_mod = if is_apple {
            flags.contains(EventFlags::MOD_META)
        } else {
            flags.contains(EventFlags::MOD_CTRL)
        };
        if has_mod && key.eq_ignore_ascii_case("z") {
            self.undo_last()
        } else {
            None
        }
    }

    /// Clears all entries and resets the undo anchor.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.last_converted_id = None;
    }
}

/// Copyable reactive handle wrapping [`PasteIntentController`].
#[derive(Clone, Copy)]
pub struct PasteWithIntentHandle {
    ctrl: StoredValue<PasteIntentController>,
    rev: LocalSignal<u64>,
}

/// Creates a scope-owned [`PasteWithIntentHandle`].
pub fn use_paste_with_intent() -> PasteWithIntentHandle {
    PasteWithIntentHandle {
        ctrl: StoredValue::new(PasteIntentController::new()),
        rev: LocalSignal::new(0),
    }
}

impl PasteWithIntentHandle {
    fn bump(self) {
        self.rev.set(self.rev.peek().wrapping_add(1));
    }

    /// Subscribes to changes and borrows the controller.
    pub fn with<R>(self, f: impl FnOnce(&PasteIntentController) -> R) -> R {
        let _ = self.rev.get();
        self.ctrl.with(f)
    }

    /// Intercepts a paste payload and notifies reactive subscribers whenever an entry is created OR
    /// Undo availability changes (such as a subsequent plain-text paste clearing `can_undo_last`).
    pub fn intercept_paste(self, pasted: &str) -> PasteInterceptOutcome {
        let (out, changed) = self.ctrl.with_mut(|c| {
            let had_undo = c.can_undo_last();
            let out = c.intercept_paste(pasted);
            let changed = matches!(out, PasteInterceptOutcome::ConvertedToCard { .. })
                || (had_undo != c.can_undo_last());
            (out, changed)
        });
        if changed {
            self.bump();
        }
        out
    }

    /// Reverts a card back to raw URL text.
    pub fn revert_to_raw(self, entry_id: u64) -> Option<PasteInterceptOutcome> {
        let out = self.ctrl.with_mut(|c| c.revert_to_raw(entry_id));
        if out.is_some() {
            self.bump();
        }
        out
    }

    /// Undoes the last URL-to-card conversion.
    pub fn undo_last(self) -> Option<PasteInterceptOutcome> {
        let out = self.ctrl.with_mut(PasteIntentController::undo_last);
        if out.is_some() {
            self.bump();
        }
        out
    }

    /// Tracks whether one-step Undo is available.
    pub fn can_undo_last(self) -> bool {
        self.with(PasteIntentController::can_undo_last)
    }
}
