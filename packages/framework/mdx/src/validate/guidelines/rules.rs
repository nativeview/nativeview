//! Text and heading guideline scanners shared by [`super::validate_page_guidelines`].

use crate::ast::Inline;

use super::super::{Diagnostic, DiagnosticKind, DiagnosticSeverity};
use super::push;

/// Internal engine terms forbidden on public documentation pages (word-boundary matched).
pub const FORBIDDEN_INTERNAL_TERMS: &[&str] = &[
    "zero-copy",
    "zero copy",
    "ffi",
    "abi",
    "runtime tier",
    "word table",
];

/// Internal engine type names forbidden on public pages (matched even with an `Nv` prefix).
pub const FORBIDDEN_INTERNAL_TYPES: &[&str] = &[
    "sceneview",
    "nodestore",
    "commandbuffer",
    "eventring",
];

/// Promotional adjectives forbidden on public documentation pages.
pub const FORBIDDEN_PROMO_WORDS: &[&str] = &[
    "flagship",
    "seamless",
    "seamlessly",
    "blazing",
    "blazingly",
    "powerful",
    "robust",
    "world-class",
    "native-speed",
    "zero-overhead",
];

/// Additional promotional adjectives banned by repo-wide docs-honesty and docs-site guards.
pub const EXTRA_HYPE_ADJECTIVES: &[&str] = &[
    "high-performance",
    "ultra-fast",
    "revolutionary",
    "unmatched",
    "best-in-class",
    "cutting-edge",
    "jaw-dropping",
    "effortless",
];

/// Nouns that indicate a count-as-selling-point phrase when preceded by a number in titles/headings.
const SELLING_POINT_NOUNS: [&str; 28] = [
    "component",
    "components",
    "row",
    "rows",
    "widget",
    "widgets",
    "primitive",
    "primitives",
    "control",
    "controls",
    "module",
    "modules",
    "host",
    "hosts",
    "platform",
    "platforms",
    "target",
    "targets",
    "crate",
    "crates",
    "language",
    "languages",
    "backend",
    "backends",
    "engine",
    "engines",
    "playground",
    "playgrounds",
];

/// Proper nouns, OS names, languages, and product names allowed in capitalized form inside
/// sentence-case headings.
const SENTENCE_CASE_EXCEPTIONS: [&str; 38] = [
    "iOS",
    "macOS",
    "iPadOS",
    "tvOS",
    "watchOS",
    "visionOS",
    "Rust",
    "Swift",
    "SwiftUI",
    "Kotlin",
    "Dart",
    "Flutter",
    "TypeScript",
    "JavaScript",
    "C++",
    "Android",
    "Windows",
    "Linux",
    "Apple",
    "Google",
    "GitHub",
    "Cargo",
    "WebView",
    "WebAssembly",
    "Markdown",
    "MDX",
    "Chrome",
    "Safari",
    "Firefox",
    "Skia",
    "Yoga",
    "Taffy",
    "Jetpack",
    "Compose",
    "AppKit",
    "UIKit",
    "WinUI",
    "NativeView",
];

fn contains_inline_code(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| match inline {
        Inline::Code(_) => true,
        Inline::Strong(c)
        | Inline::Emphasis(c)
        | Inline::Strikethrough(c)
        | Inline::Underline(c)
        | Inline::Highlight(c)
        | Inline::Kbd(c)
        | Inline::Subscript(c)
        | Inline::Superscript(c)
        | Inline::Link { text: c, .. } => contains_inline_code(c),
        _ => false,
    })
}

pub(super) fn check_heading(
    content: &[Inline],
    text: &str,
    file: &str,
    line: usize,
    severity: DiagnosticSeverity,
    out: &mut Vec<Diagnostic>,
) {
    if contains_inline_code(content) {
        push(
            out,
            severity,
            DiagnosticKind::GuidelineHeading,
            file,
            line,
            format!("Heading must not contain inline code spans: `{text}`"),
        );
    }
    if text.contains('(') || text.contains(')') {
        push(
            out,
            severity,
            DiagnosticKind::GuidelineHeading,
            file,
            line,
            format!("Heading must not contain parentheses: `{text}`"),
        );
    }

    let raw_words: Vec<&str> = text.split_whitespace().collect();
    // Skip a leading step ordinal like `1.` in tutorial headings.
    let words: &[&str] = match raw_words.first() {
        Some(first)
            if first
                .strip_suffix('.')
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) =>
        {
            &raw_words[1..]
        }
        _ => &raw_words,
    };

    if words.len() > 6 {
        push(
            out,
            severity,
            DiagnosticKind::GuidelineHeading,
            file,
            line,
            format!("Heading has {} words (max 6): `{text}`", words.len()),
        );
    }

    // Detect lists of type names (2+ PascalCase identifiers such as `FocusTrap / RovingFocus` or
    // `Button, Switch, and Dialog`).
    let pascal_count = words
        .iter()
        .filter(|w| is_camel_pascal_ident(w))
        .count();
    let has_list_sep = text.contains(',') || text.contains(" & ") || text.contains(" / ");
    let cap_ident_count = words
        .iter()
        .filter(|w| {
            let clean = trim_word_punct(w);
            clean.len() >= 2
                && clean.starts_with(|c: char| c.is_ascii_uppercase())
                && clean.chars().any(|c| c.is_ascii_lowercase())
                && !is_allowed_proper_word(clean)
        })
        .count();
    if pascal_count >= 2 || (has_list_sep && cap_ident_count >= 2 && pascal_count >= 1) {
        push(
            out,
            severity,
            DiagnosticKind::GuidelineHeading,
            file,
            line,
            format!("Heading lists type names instead of plain prose: `{text}`"),
        );
    }

    // Sentence case check on words after the first.
    let mut after_sentence_end = false;
    for (idx, raw) in words.iter().enumerate() {
        let clean = trim_word_punct(raw);
        if idx > 0 && !after_sentence_end && is_title_case_violation(clean) {
            push(
                out,
                severity,
                DiagnosticKind::GuidelineHeading,
                file,
                line,
                format!(
                    "Heading should use sentence case (unexpected capitalization `{clean}` in `{text}`)"
                ),
            );
            break;
        }
        after_sentence_end = raw.ends_with(['.', '?', '!']);
    }
}

fn trim_word_punct(word: &str) -> &str {
    word.trim_matches(|c: char| {
        matches!(
            c,
            ',' | '.' | ':' | ';' | '!' | '?' | '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '&' | '/'
        )
    })
}

fn is_camel_pascal_ident(word: &str) -> bool {
    let clean = trim_word_punct(word);
    if clean.len() < 3 || is_allowed_proper_word(clean) {
        return false;
    }
    let mut chars = clean.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_uppercase() {
        return false;
    }
    let mut saw_lower = false;
    let mut saw_inner_upper = false;
    for ch in chars {
        if ch.is_ascii_lowercase() {
            saw_lower = true;
        } else if ch.is_ascii_uppercase() && saw_lower {
            saw_inner_upper = true;
        } else if !ch.is_ascii_alphanumeric() {
            return false;
        }
    }
    saw_lower && saw_inner_upper
}

fn is_allowed_proper_word(word: &str) -> bool {
    if word.is_empty() {
        return true;
    }
    // All-caps acronyms (`UI`, `OS`, `API`, `SDK`, `CLI`, `NV`, `HTTP`, `2D`, `3D`).
    if word
        .chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-' || c == '+')
        && word.chars().any(|c| c.is_ascii_uppercase())
    {
        return true;
    }
    // Possessive of a proper noun or acronym (`Apple's`, `NV's`).
    let base = word
        .strip_suffix("'s")
        .or_else(|| word.strip_suffix("\u{2019}s"))
        .unwrap_or(word);
    if base != word && is_allowed_proper_word(base) {
        return true;
    }
    SENTENCE_CASE_EXCEPTIONS.contains(&base)
}

fn is_title_case_violation(word: &str) -> bool {
    if word.is_empty() || is_allowed_proper_word(word) {
        return false;
    }
    // Check hyphenated words segment by segment (`Native-Speed` -> flag; `UTF-8` -> allowed).
    if let Some((left, right)) = word.split_once('-') {
        return is_title_case_violation(left) || is_title_case_violation(right);
    }
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_uppercase() && chars.any(|c| c.is_ascii_lowercase())
}

pub(super) fn check_inline_code_density(
    inlines: &[Inline],
    file: &str,
    line: usize,
    severity: DiagnosticSeverity,
    out: &mut Vec<Diagnostic>,
) {
    let mut code_count = 0usize;
    let mut flagged = false;
    count_code_per_sentence(inlines, &mut code_count, &mut |count| {
        if count > 2 && !flagged {
            flagged = true;
            push(
                out,
                severity,
                DiagnosticKind::GuidelineInlineCodeDensity,
                file,
                line,
                format!("Sentence contains {count} inline code spans (max 2 per sentence)"),
            );
        }
    });
    if code_count > 2 && !flagged {
        push(
            out,
            severity,
            DiagnosticKind::GuidelineInlineCodeDensity,
            file,
            line,
            format!("Sentence contains {code_count} inline code spans (max 2 per sentence)"),
        );
    }
}

fn count_code_per_sentence(
    inlines: &[Inline],
    current: &mut usize,
    on_sentence_end: &mut impl FnMut(usize),
) {
    for inline in inlines {
        match inline {
            Inline::Code(_) => *current += 1,
            Inline::Text(s) => {
                let bytes = s.as_bytes();
                let mut i = 0;
                while i < bytes.len() {
                    let b = bytes[i];
                    if matches!(b, b'.' | b'!' | b'?') {
                        let next_is_ws_or_end =
                            i + 1 == bytes.len() || bytes[i + 1].is_ascii_whitespace();
                        let prev_is_abbrev = b == b'.' && is_abbrev_before(s, i);
                        if next_is_ws_or_end && !prev_is_abbrev {
                            on_sentence_end(*current);
                            *current = 0;
                        }
                    }
                    i += 1;
                }
            }
            Inline::Strong(c)
            | Inline::Emphasis(c)
            | Inline::Strikethrough(c)
            | Inline::Underline(c)
            | Inline::Highlight(c)
            | Inline::Kbd(c)
            | Inline::Subscript(c)
            | Inline::Superscript(c)
            | Inline::Link { text: c, .. } => {
                count_code_per_sentence(c, current, on_sentence_end);
            }
            Inline::HardBreak => {
                on_sentence_end(*current);
                *current = 0;
            }
            Inline::Image { .. }
            | Inline::Autolink { .. }
            | Inline::Math(_)
            | Inline::InlineComponent(_) => {}
        }
    }
}

fn is_abbrev_before(text: &str, dot_idx: usize) -> bool {
    let prefix = &text.as_bytes()[..dot_idx];
    ["e.g", "i.e", "etc", "vs", "fig", "no"]
        .iter()
        .any(|abbr| {
            let a = abbr.as_bytes();
            prefix.len() >= a.len()
                && prefix[prefix.len() - a.len()..].eq_ignore_ascii_case(a)
                && (prefix.len() == a.len()
                    || !prefix[prefix.len() - a.len() - 1].is_ascii_alphanumeric())
        })
}

pub(super) fn check_forbidden_terms(
    text: &str,
    file: &str,
    line: usize,
    severity: DiagnosticSeverity,
    out: &mut Vec<Diagnostic>,
) {
    #[expect(
        clippy::disallowed_methods,
        reason = "cold docs linter lowercases text block once for multi-pattern phrase scans"
    )]
    let lower = text.to_ascii_lowercase();

    for term in FORBIDDEN_INTERNAL_TERMS {
        if contains_word_phrase(&lower, term) {
            push(
                out,
                severity,
                DiagnosticKind::GuidelineInternalTerm,
                file,
                line,
                format!("Public docs must not use internal term `{term}`"),
            );
        }
    }

    for ty in FORBIDDEN_INTERNAL_TYPES {
        if contains_internal_type(&lower, ty) {
            push(
                out,
                severity,
                DiagnosticKind::GuidelineInternalTerm,
                file,
                line,
                format!("Public docs must not use internal term `{ty}`"),
            );
        }
    }

    if contains_layer_number(&lower) {
        push(
            out,
            severity,
            DiagnosticKind::GuidelineInternalTerm,
            file,
            line,
            "Public docs must not refer to internal `layer N`".to_owned(),
        );
    }

    for &word in FORBIDDEN_PROMO_WORDS
        .iter()
        .chain(EXTRA_HYPE_ADJECTIVES.iter())
    {
        if contains_word_phrase(&lower, word) {
            push(
                out,
                severity,
                DiagnosticKind::GuidelinePromotionalWord,
                file,
                line,
                format!("Avoid promotional word `{word}` in documentation"),
            );
        }
    }
}

/// Returns `true` when `lower` contains `needle` bounded on both sides by non-word ASCII bytes.
pub fn contains_word_phrase(lower: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(rel) = lower[start..].find(needle) {
        let idx = start + rel;
        let end = idx + needle.len();
        let before_ok = idx == 0 || !is_word_byte(lower.as_bytes()[idx - 1]);
        let after_ok = end == lower.len() || !is_word_byte(lower.as_bytes()[end]);
        if before_ok && after_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

/// Returns `true` when `lower` contains an internal engine type name `needle` (with optional `nv`
/// prefix and/or plural `s` suffix) bounded by non-word ASCII bytes.
pub fn contains_internal_type(lower: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(rel) = lower[start..].find(needle) {
        let idx = start + rel;
        let end = idx + needle.len();
        let before_ok = idx == 0
            || !is_word_byte(lower.as_bytes()[idx - 1])
            || (idx >= 2
                && &lower.as_bytes()[idx - 2..idx] == b"nv"
                && (idx == 2 || !is_word_byte(lower.as_bytes()[idx - 3])));
        let after_ok = end == lower.len()
            || !is_word_byte(lower.as_bytes()[end])
            || lower[end..].starts_with('s')
                && (end + 1 == lower.len() || !is_word_byte(lower.as_bytes()[end + 1]));
        if before_ok && after_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

/// Returns `true` when `lower` refers to an internal architecture layer (`layer <digit>`).
pub fn contains_layer_number(lower: &str) -> bool {
    let mut start = 0;
    while let Some(rel) = lower[start..].find("layer ") {
        let idx = start + rel;
        let before_ok = idx == 0 || !is_word_byte(lower.as_bytes()[idx - 1]);
        let after_space = idx + "layer ".len();
        if before_ok
            && lower
                .as_bytes()
                .get(after_space)
                .is_some_and(u8::is_ascii_digit)
        {
            return true;
        }
        start = idx + 1;
    }
    false
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

pub(super) fn check_selling_point_count(
    text: &str,
    context: &str,
    file: &str,
    line: usize,
    severity: DiagnosticSeverity,
    out: &mut Vec<Diagnostic>,
) {
    let tokens: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c == '-')
        .map(|t| t.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '+' && c != ','))
        .filter(|t| !t.is_empty())
        .collect();

    for i in 0..tokens.len() {
        if !is_count_token(tokens[i]) {
            continue;
        }
        // Look ahead up to 3 words (`All 11 Native OS Controls`, `30+ components`, `100,000-Row`).
        let window_end = (i + 4).min(tokens.len());
        if let Some(&noun) = tokens[i + 1..window_end]
            .iter()
            .find(|t| SELLING_POINT_NOUNS.iter().any(|n| t.eq_ignore_ascii_case(n)))
        {
            push(
                out,
                severity,
                DiagnosticKind::GuidelineSellingPointCount,
                file,
                line,
                format!(
                    "{context} uses a count as a selling point (`{} … {noun}` in `{text}`)",
                    tokens[i]
                ),
            );
            return;
        }
    }
}

fn is_count_token(tok: &str) -> bool {
    let core = tok.trim_end_matches('+');
    let core = core.strip_suffix(['k', 'K']).unwrap_or(core);
    let mut saw_digit = false;
    for b in core.bytes() {
        if b == b',' {
            continue;
        }
        if !b.is_ascii_digit() {
            return false;
        }
        saw_digit = true;
    }
    saw_digit
}
