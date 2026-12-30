//! Smart text-input transforms (`->` → `→`, smart quotes, em-dashes, ellipsis), intelligent
//! single-space cut/paste normalization, name-derived placeholder generation, contextual composer
//! Enter handling (send vs newline inside fenced code blocks / `Shift+Enter`), and the shared
//! CJK IME composition guard (`is_composing_*`).

use nativeview_abi::EventFlags;
use nativeview_store::ValidatedEvent;

// ---------------------------------------------------------------------------
// Shared CJK IME composition guard
// ---------------------------------------------------------------------------

/// Returns `true` when `flags` indicate an active IME composition session (`EventFlags::COMPOSING`).
#[inline]
pub const fn is_composing_flags(flags: EventFlags) -> bool {
    flags.contains(EventFlags::COMPOSING)
}

/// Returns `true` when a key event is part of an IME composition (`EventFlags::COMPOSING` or
/// `"Process"` / `"Dead"` IME sentinel keys). Strictly zero-allocation.
#[inline]
pub fn is_composing_key(key: &str, flags: EventFlags) -> bool {
    is_composing_flags(flags) || matches!(key, "Process" | "Dead")
}

/// Returns `true` when `ev` occurs during an active IME composition. Strictly zero-allocation.
#[inline]
pub fn is_composing_event(ev: &ValidatedEvent<'_>) -> bool {
    ev.is_composing() || matches!(ev.key(), "Process" | "Dead")
}

/// Shared guard for any `Enter` handler: returns `true` only for a non-repeating `Enter` key
/// outside an active IME composition. Strictly zero-allocation.
#[inline]
pub fn should_handle_enter(ev: &ValidatedEvent<'_>) -> bool {
    ev.key() == "Enter" && !ev.repeat() && !is_composing_event(ev)
}

// ---------------------------------------------------------------------------
// Contextual Composer Enter
// ---------------------------------------------------------------------------

/// Sending convention configured for a multi-line message composer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ComposerEnterMode {
    /// Chat default: bare `Enter` sends, `Shift+Enter` inserts a newline, and inside a fenced code
    /// block (` ``` ` / `~~~`) bare `Enter` inserts a newline while `Cmd/Ctrl+Enter` sends.
    #[default]
    EnterToSend,
    /// Document/email style: bare `Enter` inserts a newline; `Cmd/Ctrl+Enter` sends.
    ModEnterToSend,
}

/// Action resolved by [`resolve_composer_enter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposerEnterAction {
    /// Key was not `Enter`, was a key-repeat, or occurred during IME composition (`is_composing`).
    Ignore,
    /// Submit / send the message.
    Send,
    /// Insert a literal newline at the caret.
    InsertNewline,
}

/// Returns `true` when `caret_byte` sits inside an unclosed Markdown fenced code block (` ``` ` or
/// `~~~`) in `text`. Strictly zero-allocation and UTF-8 boundary safe.
pub fn is_inside_fenced_code_block(text: &str, caret_byte: usize) -> bool {
    let limit = text.floor_char_boundary(caret_byte.min(text.len()));
    let prefix = &text[..limit];
    let mut open_fence: Option<(u8, usize)> = None;

    for line in prefix.split('\n') {
        let trimmed = line.trim_start_matches([' ', '\t']);
        let bytes = trimmed.as_bytes();
        if bytes.len() >= 3 && (bytes[0] == b'`' || bytes[0] == b'~') {
            let marker = bytes[0];
            let count = bytes.iter().take_while(|&&b| b == marker).count();
            if count >= 3 {
                match open_fence {
                    None => open_fence = Some((marker, count)),
                    Some((open_m, open_n))
                        if open_m == marker
                            && count >= open_n
                            && trimmed[count..].trim().is_empty() =>
                    {
                        open_fence = None;
                    }
                    _ => {}
                }
            }
        }
    }
    open_fence.is_some()
}

/// Returns `true` when `caret_byte` sits inside an unclosed inline backtick code span on the
/// current line, matching CommonMark backtick delimiter run lengths (e.g. `` ``a `b` c`` ``).
/// Strictly zero-allocation.
pub fn is_inside_inline_code(text: &str, caret_byte: usize) -> bool {
    let limit = text.floor_char_boundary(caret_byte.min(text.len()));
    let line_start = text[..limit].rfind('\n').map_or(0, |i| i + 1);
    let bytes = &text.as_bytes()[line_start..limit];
    let mut open_run: Option<usize> = None;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let start = i;
            while i < bytes.len() && bytes[i] == b'`' {
                i += 1;
            }
            let run = i - start;
            match open_run {
                None => open_run = Some(run),
                Some(open) if open == run => open_run = None,
                Some(_) => {}
            }
        } else {
            i += 1;
        }
    }
    open_run.is_some()
}

/// Resolves whether `Enter` should send, insert a newline, or be ignored (during CJK IME
/// composition or key-repeat `EventFlags::MOD_REPEAT` for send). Strictly zero-allocation.
pub fn resolve_composer_enter(
    key: &str,
    flags: EventFlags,
    text: &str,
    caret_byte: usize,
    mode: ComposerEnterMode,
    is_apple: bool,
) -> ComposerEnterAction {
    if key != "Enter" || is_composing_key(key, flags) {
        return ComposerEnterAction::Ignore;
    }
    let is_repeat = flags.contains(EventFlags::MOD_REPEAT);
    let has_submit_mod = if is_apple {
        flags.contains(EventFlags::MOD_META)
    } else {
        flags.contains(EventFlags::MOD_CTRL)
    };
    let has_shift = flags.contains(EventFlags::MOD_SHIFT);
    let has_alt = flags.contains(EventFlags::MOD_ALT);

    if has_submit_mod && !has_alt {
        return if is_repeat {
            ComposerEnterAction::Ignore
        } else {
            ComposerEnterAction::Send
        };
    }
    if has_shift || has_alt {
        return ComposerEnterAction::InsertNewline;
    }

    match mode {
        ComposerEnterMode::ModEnterToSend => ComposerEnterAction::InsertNewline,
        ComposerEnterMode::EnterToSend => {
            if is_inside_fenced_code_block(text, caret_byte) {
                ComposerEnterAction::InsertNewline
            } else if is_repeat {
                ComposerEnterAction::Ignore
            } else {
                ComposerEnterAction::Send
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Smart Text Transforms (`->` → `→`, smart quotes, em-dash, ellipsis)
// ---------------------------------------------------------------------------

/// Toggle set for [`detect_smart_transform`] and [`apply_smart_transforms`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SmartTransformConfig {
    /// Convert `->` → `→`, `<-` → `←`, `=>` → `⇒`.
    pub arrows: bool,
    /// Convert straight `"` and `'` into typographic opening/closing curly quotes.
    pub smart_quotes: bool,
    /// Convert `--` → `—` (em-dash).
    pub dashes: bool,
    /// Convert `...` → `…`.
    pub ellipsis: bool,
}

impl Default for SmartTransformConfig {
    #[inline]
    fn default() -> Self {
        Self {
            arrows: true,
            smart_quotes: true,
            dashes: true,
            ellipsis: true,
        }
    }
}

/// Zero-allocation replacement descriptor returned by [`detect_smart_transform`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SmartReplaceResult {
    /// Start byte index in the input string to replace.
    pub replace_start: usize,
    /// End byte index (equals the caret) to replace.
    pub replace_end: usize,
    /// Replacement UTF-8 string slice.
    pub replacement: &'static str,
}

#[inline]
fn is_opening_quote_context(before: &str) -> bool {
    match before.chars().next_back() {
        None => true,
        Some(c) => c.is_whitespace() || matches!(c, '(' | '[' | '{' | '—' | '–' | '/'),
    }
}

#[inline]
fn match_tail_transform(before: &str, config: SmartTransformConfig) -> Option<SmartReplaceResult> {
    let end = before.len();
    if config.ellipsis && before.ends_with("...") {
        return Some(SmartReplaceResult {
            replace_start: end - 3,
            replace_end: end,
            replacement: "…",
        });
    }
    if config.arrows {
        if before.ends_with("->") {
            return Some(SmartReplaceResult {
                replace_start: end - 2,
                replace_end: end,
                replacement: "→",
            });
        }
        if before.ends_with("<-") {
            return Some(SmartReplaceResult {
                replace_start: end - 2,
                replace_end: end,
                replacement: "←",
            });
        }
        if before.ends_with("=>") {
            return Some(SmartReplaceResult {
                replace_start: end - 2,
                replace_end: end,
                replacement: "⇒",
            });
        }
    }
    if config.dashes && before.ends_with("--") && !before.ends_with("---") {
        return Some(SmartReplaceResult {
            replace_start: end - 2,
            replace_end: end,
            replacement: "—",
        });
    }
    if config.smart_quotes {
        if before.ends_with('"') {
            let prev = &before[..end - 1];
            return Some(SmartReplaceResult {
                replace_start: end - 1,
                replace_end: end,
                replacement: if is_opening_quote_context(prev) {
                    "“"
                } else {
                    "”"
                },
            });
        }
        if before.ends_with('\'') {
            let prev = &before[..end - 1];
            return Some(SmartReplaceResult {
                replace_start: end - 1,
                replace_end: end,
                replacement: if is_opening_quote_context(prev) {
                    "‘"
                } else {
                    "’"
                },
            });
        }
    }
    None
}

/// Inspects the text immediately preceding `caret_byte` for a live smart-typography replacement
/// with **zero heap allocations**.
///
/// Automatically suppresses transforms inside fenced code blocks and inline backtick spans
/// (including multi-backtick spans like `` ``a `->` b`` ``).
pub fn detect_smart_transform(
    text: &str,
    caret_byte: usize,
    config: SmartTransformConfig,
) -> Option<SmartReplaceResult> {
    let end = text.floor_char_boundary(caret_byte.min(text.len()));
    if end == 0 || is_inside_fenced_code_block(text, end) || is_inside_inline_code(text, end) {
        return None;
    }
    match_tail_transform(&text[..end], config)
}

/// Applies all enabled [`SmartTransformConfig`] rules across `input` in linear O(N) time using a
/// streaming fenced-block and CommonMark backtick-run tracker so code spans are never corrupted.
#[must_use]
pub fn apply_smart_transforms(input: &str, config: SmartTransformConfig) -> String {
    let mut out = String::with_capacity(input.len());
    let mut open_fence: Option<(u8, usize)> = None;

    for (line_idx, line) in input.split('\n').enumerate() {
        if line_idx > 0 {
            out.push('\n');
        }
        let trimmed = line.trim_start_matches([' ', '\t']);
        let bytes = trimmed.as_bytes();
        let mut is_fence_line = false;
        if bytes.len() >= 3 && (bytes[0] == b'`' || bytes[0] == b'~') {
            let marker = bytes[0];
            let count = bytes.iter().take_while(|&&b| b == marker).count();
            if count >= 3 {
                match open_fence {
                    None => {
                        open_fence = Some((marker, count));
                        is_fence_line = true;
                    }
                    Some((open_m, open_n))
                        if open_m == marker
                            && count >= open_n
                            && trimmed[count..].trim().is_empty() =>
                    {
                        open_fence = None;
                        is_fence_line = true;
                    }
                    _ => {}
                }
            }
        }

        if is_fence_line || open_fence.is_some() {
            out.push_str(line);
            continue;
        }

        // Track matching backtick run lengths identically to `is_inside_inline_code`.
        let mut open_ticks: Option<usize> = None;
        let mut iter = line.char_indices().peekable();
        while let Some((idx, ch)) = iter.next() {
            if ch == '`' {
                let mut run = 1usize;
                while iter.peek().is_some_and(|&(_, next_ch)| next_ch == '`') {
                    let _ = iter.next();
                    run += 1;
                }
                out.push_str(&line[idx..idx + run]);
                match open_ticks {
                    None => open_ticks = Some(run),
                    Some(open) if open == run => open_ticks = None,
                    Some(_) => {}
                }
                continue;
            }
            out.push(ch);
            if open_ticks.is_none()
                && let Some(rep) = match_tail_transform(&out, config)
            {
                out.replace_range(rep.replace_start..rep.replace_end, rep.replacement);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Intelligent Single-Space Cut & Paste Normalization
// ---------------------------------------------------------------------------

#[inline]
fn is_space_script_word_char(c: char) -> bool {
    let u = c as u32;
    let is_cjk = matches!(
        u,
        0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF
    );
    !is_cjk && c.is_alphanumeric()
}

#[inline]
const fn is_closing_punctuation(c: char) -> bool {
    matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}')
}

/// Removes `start..end` from `text` and normalizes redundant double spaces or orphan space before
/// closing punctuation, returning `(new_text, new_caret_byte)`. Empty cuts (`start == end`) are a
/// strict no-op.
#[must_use]
pub fn normalize_cut(text: &str, start: usize, end: usize) -> (String, usize) {
    let s = text.floor_char_boundary(start.min(text.len()));
    let e = text.floor_char_boundary(end.min(text.len()));
    let (s, e) = if s <= e { (s, e) } else { (e, s) };

    if s == e {
        return (text.to_owned(), s);
    }

    let mut before = &text[..s];
    let mut after = &text[e..];

    if before.ends_with(' ') && after.starts_with(' ') {
        after = &after[1..];
    } else if before.ends_with(' ') && after.chars().next().is_some_and(is_closing_punctuation) {
        before = &before[..before.len() - 1];
    } else if before.is_empty() && after.starts_with(' ') {
        after = &after[1..];
    }

    let mut out = String::with_capacity(before.len() + after.len());
    out.push_str(before);
    let caret = out.len();
    out.push_str(after);
    (out, caret)
}

/// Inserts `pasted` at `start..end` in `text`, maintaining a single space around pasted words in
/// space-delimited scripts while never inserting spaces inside URLs, paths, or CJK text.
#[must_use]
pub fn normalize_paste(text: &str, start: usize, end: usize, pasted: &str) -> (String, usize) {
    let s = text.floor_char_boundary(start.min(text.len()));
    let e = text.floor_char_boundary(end.min(text.len()));
    let (s, e) = if s <= e { (s, e) } else { (e, s) };

    let before = &text[..s];
    let after = &text[e..];

    let is_url_or_path = pasted.starts_with("http://")
        || pasted.starts_with("https://")
        || pasted.starts_with('/')
        || before.ends_with(['/', '@', '#']);

    let mut paste_slice = pasted;
    if before.ends_with(' ') && paste_slice.starts_with(' ') {
        paste_slice = &paste_slice[1..];
    }
    if after.starts_with(' ') && paste_slice.ends_with(' ') {
        paste_slice = &paste_slice[..paste_slice.len() - 1];
    }

    let need_leading_space = !is_url_or_path
        && before
            .chars()
            .next_back()
            .is_some_and(is_space_script_word_char)
        && paste_slice
            .chars()
            .next()
            .is_some_and(is_space_script_word_char);
    let need_trailing_space = !is_url_or_path
        && paste_slice
            .chars()
            .next_back()
            .is_some_and(is_space_script_word_char)
        && after.chars().next().is_some_and(is_space_script_word_char);

    let mut out = String::with_capacity(
        before.len()
            + paste_slice.len()
            + after.len()
            + usize::from(need_leading_space)
            + usize::from(need_trailing_space),
    );
    out.push_str(before);
    if need_leading_space {
        out.push(' ');
    }
    out.push_str(paste_slice);
    let caret = out.len();
    if need_trailing_space {
        out.push(' ');
    }
    out.push_str(after);
    (out, caret)
}

// ---------------------------------------------------------------------------
// Name-Derived Placeholder Generator
// ---------------------------------------------------------------------------

/// Target field format for [`derive_name_placeholder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceholderFieldKind {
    /// Email address derived from the person's name (e.g. `"ada.lovelace@acme.com"`).
    Email,
    /// Dot-separated lowercase handle (`"ada.lovelace"`).
    Username,
    /// Hyphen-separated URL/workspace slug (`"ada-lovelace"`).
    WorkspaceSlug,
    /// Subdomain derived from the slug (`"ada-lovelace.acme.com"`).
    Domain,
    /// Friendly greeting (`"Hi Ada,"`).
    Greeting,
}

fn push_ascii_slug_char(out: &mut String, ch: char) {
    match ch {
        'A'..='Z' => out.push(ch.to_ascii_lowercase()),
        'a'..='z' | '0'..='9' => out.push(ch),
        'ä' | 'Ä' => out.push_str("ae"),
        'ö' | 'Ö' => out.push_str("oe"),
        'ü' | 'Ü' => out.push_str("ue"),
        'ß' => out.push_str("ss"),
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' => out.push('e'),
        'á' | 'à' | 'â' | 'Á' | 'À' => out.push('a'),
        'í' | 'ì' | 'î' | 'Í' => out.push('i'),
        'ó' | 'ò' | 'ô' | 'Ó' => out.push('o'),
        'ú' | 'ù' | 'û' | 'Ú' => out.push('u'),
        'ñ' | 'Ñ' => out.push('n'),
        'ç' | 'Ç' => out.push('c'),
        _ => {}
    }
}

fn slugify_name(name: &str, sep: char) -> String {
    let mut out = String::new();
    for word in name.split_whitespace() {
        let start_len = out.len();
        if !out.is_empty() {
            out.push(sep);
        }
        let before_chars = out.len();
        for ch in word.chars() {
            push_ascii_slug_char(&mut out, ch);
        }
        if out.len() == before_chars {
            out.truncate(start_len);
        }
    }
    out
}

/// Derives a realistic contextual placeholder from a name the user has already entered, falling
/// back cleanly to `fallback` when `name` yields no usable tokens.
#[must_use]
pub fn derive_name_placeholder(
    name: &str,
    kind: PlaceholderFieldKind,
    domain: &str,
    fallback: &str,
) -> String {
    let clean_domain = domain.trim();
    match kind {
        PlaceholderFieldKind::Greeting => {
            let Some(first) = name.split_whitespace().next() else {
                return fallback.to_owned();
            };
            if first.is_empty() {
                return fallback.to_owned();
            }
            format!("Hi {first},")
        }
        PlaceholderFieldKind::Email => {
            let local = slugify_name(name, '.');
            if local.is_empty() {
                return fallback.to_owned();
            }
            let host = if clean_domain.is_empty() {
                "example.com"
            } else {
                clean_domain
            };
            format!("{local}@{host}")
        }
        PlaceholderFieldKind::Username => {
            let handle = slugify_name(name, '.');
            if handle.is_empty() {
                fallback.to_owned()
            } else {
                handle
            }
        }
        PlaceholderFieldKind::WorkspaceSlug => {
            let slug = slugify_name(name, '-');
            if slug.is_empty() {
                fallback.to_owned()
            } else {
                slug
            }
        }
        PlaceholderFieldKind::Domain => {
            let slug = slugify_name(name, '-');
            if slug.is_empty() {
                return fallback.to_owned();
            }
            let host = if clean_domain.is_empty() {
                "example.com"
            } else {
                clean_domain
            };
            format!("{slug}.{host}")
        }
    }
}
