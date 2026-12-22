//! Public documentation guideline lint rules (see `docs/design/docs-guidelines.md`).
//!
//! Enforces every `[lint]` rule as [`DiagnosticSeverity::Error`] on pages that declare a
//! frontmatter `type:`, and reports violations as [`DiagnosticSeverity::Warning`] on untyped
//! pages so the site-wide rollout can track per-page warning counts.

use std::collections::BTreeMap;

use crate::ast::{Block, CompiledPage, CompiledSite, DirectiveBlock, Inline};
use crate::include::has_file_include;
use crate::parser::parse_code_fence_open;

use super::{Diagnostic, DiagnosticKind, DiagnosticSeverity};

/// Valid values of the `type:` frontmatter key.
pub const VALID_PAGE_TYPES: [&str; 4] = ["tutorial", "how-to", "reference", "explanation"];

/// Internal engine terms forbidden on public documentation pages (word-boundary matched).
const FORBIDDEN_INTERNAL_TERMS: [&str; 6] = [
    "zero-copy",
    "zero copy",
    "ffi",
    "abi",
    "runtime tier",
    "word table",
];

/// Internal engine type names forbidden on public pages (matched even with an `Nv` prefix).
const FORBIDDEN_INTERNAL_TYPES: [&str; 4] = [
    "sceneview",
    "nodestore",
    "commandbuffer",
    "eventring",
];

/// Promotional adjectives forbidden on public documentation pages.
const FORBIDDEN_PROMO_WORDS: [&str; 10] = [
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

/// Validate every page in `site` against the documentation guidelines.
///
/// `raw_sources` maps each page's `source_path` to its raw Markdown before `file=` include
/// expansion so inline Rust snippets can be distinguished from compiled `file=` includes.
#[must_use]
pub fn validate_site_guidelines(
    site: &CompiledSite,
    raw_sources: &BTreeMap<String, String>,
) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    for page in &site.pages {
        let raw = raw_sources.get(&page.source_path).map(String::as_str);
        diagnostics.extend(validate_page_guidelines(page, raw));
    }
    diagnostics.sort_by(|a, b| {
        a.file
            .cmp(&b.file)
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.column.cmp(&b.column))
    });
    diagnostics
}

/// Validate a single [`CompiledPage`] against every `[lint]` rule in `docs/design/docs-guidelines.md`.
///
/// Pages with frontmatter `type:` receive [`DiagnosticSeverity::Error`] for all violations;
/// pages without `type:` receive [`DiagnosticSeverity::Warning`].
#[must_use]
pub fn validate_page_guidelines(page: &CompiledPage, raw_source: Option<&str>) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let page_type = page.frontmatter.page_type();
    let severity = if page_type.is_some() {
        DiagnosticSeverity::Error
    } else {
        DiagnosticSeverity::Warning
    };

    // 1. Frontmatter `type:`
    match page_type {
        None => push(
            &mut out,
            severity,
            DiagnosticKind::GuidelinePageType,
            &page.source_path,
            1,
            format!(
                "Missing frontmatter `type:` (expected one of: {})",
                VALID_PAGE_TYPES.join(", ")
            ),
        ),
        Some(ty) if !VALID_PAGE_TYPES.contains(&ty) => push(
            &mut out,
            severity,
            DiagnosticKind::GuidelinePageType,
            &page.source_path,
            1,
            format!(
                "Invalid frontmatter `type: {ty}` (expected one of: {})",
                VALID_PAGE_TYPES.join(", ")
            ),
        ),
        Some(_) => {}
    }

    // Frontmatter title, description, badge checks.
    if let Some(title) = &page.frontmatter.title {
        check_forbidden_terms(title, &page.source_path, 1, severity, &mut out);
        check_selling_point_count(title, "Frontmatter title", &page.source_path, 1, severity, &mut out);
    }
    if let Some(desc) = &page.frontmatter.description {
        check_forbidden_terms(desc, &page.source_path, 1, severity, &mut out);
    }
    if let Some(badge) = &page.frontmatter.badge
        && !is_allowed_badge(badge)
        && badge.chars().any(|c| c.is_ascii_digit())
    {
        push(
            &mut out,
            severity,
            DiagnosticKind::GuidelineSellingPointCount,
            &page.source_path,
            1,
            format!("Badge `{badge}` uses a count as a selling point (only `beta` and version numbers are allowed)"),
        );
    }

    // Walk AST blocks for headings, inline code density, internal terms, promo words, counts.
    walk_blocks(&page.blocks, &page.source_path, severity, &mut out);

    // 7. Rust code blocks must use `file=...` includes (checked against pre-expansion raw source).
    if let Some(raw) = raw_source {
        check_inline_rust_fences(raw, &page.source_path, severity, &mut out);
    }

    out
}

/// Returns `true` when `badge` is `beta` (case-insensitive) or a version number (`v0.1`, `0.2.0`).
#[must_use]
pub fn is_allowed_badge(badge: &str) -> bool {
    let b = badge.trim();
    if b.eq_ignore_ascii_case("beta") {
        return true;
    }
    let rest = b.strip_prefix('v').or_else(|| b.strip_prefix('V')).unwrap_or(b);
    let mut parts = rest.split('.');
    let Some(major) = parts.next() else {
        return false;
    };
    let Some(minor) = parts.next() else {
        return false;
    };
    if major.is_empty() || !major.bytes().all(|c| c.is_ascii_digit()) {
        return false;
    }
    // Allow optional prerelease suffix on the last segment (e.g. `0.1.0-alpha.1`).
    let rest_parts: Vec<&str> = std::iter::once(minor).chain(parts).collect();
    for (idx, part) in rest_parts.iter().enumerate() {
        let numeric = if idx + 1 == rest_parts.len() {
            part.split_once('-').map_or(*part, |(n, _)| n)
        } else {
            *part
        };
        if numeric.is_empty() || !numeric.bytes().all(|c| c.is_ascii_digit()) {
            return false;
        }
    }
    true
}

fn push(
    out: &mut Vec<Diagnostic>,
    severity: DiagnosticSeverity,
    kind: DiagnosticKind,
    file: &str,
    line: usize,
    message: String,
) {
    out.push(Diagnostic {
        severity,
        kind,
        file: file.to_owned(),
        line,
        column: 1,
        message,
    });
}

fn walk_blocks(
    blocks: &[Block],
    file: &str,
    severity: DiagnosticSeverity,
    out: &mut Vec<Diagnostic>,
) {
    for block in blocks {
        match block {
            Block::Heading {
                content,
                text,
                line,
                ..
            } => {
                check_heading(content, text, file, *line, severity, out);
                check_forbidden_terms(text, file, *line, severity, out);
                check_selling_point_count(text, "Heading", file, *line, severity, out);
            }
            Block::Paragraph { content, line } => {
                check_inline_code_density(content, file, *line, severity, out);
                let plain = crate::inline::inline_plain_text(content);
                check_forbidden_terms(&plain, file, *line, severity, out);
            }
            Block::List { items, .. } => {
                for item in items {
                    walk_blocks(&item.blocks, file, severity, out);
                }
            }
            Block::Table {
                headers,
                rows,
                line,
                ..
            } => {
                for cell in headers {
                    let plain = crate::inline::inline_plain_text(cell);
                    check_forbidden_terms(&plain, file, *line, severity, out);
                }
                for row in rows {
                    for cell in row {
                        let plain = crate::inline::inline_plain_text(cell);
                        check_forbidden_terms(&plain, file, *line, severity, out);
                    }
                }
            }
            Block::Blockquote { blocks, .. } => walk_blocks(blocks, file, severity, out),
            Block::Directive(dir) => match dir {
                DirectiveBlock::Callout {
                    title,
                    blocks,
                    line,
                    ..
                } => {
                    if let Some(t) = title {
                        check_forbidden_terms(t, file, *line, severity, out);
                    }
                    walk_blocks(blocks, file, severity, out);
                }
                DirectiveBlock::Demo { blocks, .. } | DirectiveBlock::Custom { blocks, .. } => {
                    walk_blocks(blocks, file, severity, out);
                }
                DirectiveBlock::Tabs { items, .. } => {
                    for it in items {
                        walk_blocks(&it.blocks, file, severity, out);
                    }
                }
                DirectiveBlock::Steps { items, .. } => {
                    for it in items {
                        check_forbidden_terms(&it.title, file, it.line, severity, out);
                        walk_blocks(&it.blocks, file, severity, out);
                    }
                }
                DirectiveBlock::Cards { items, .. } => {
                    for it in items {
                        check_forbidden_terms(&it.title, file, it.line, severity, out);
                        if let Some(desc) = &it.description {
                            check_forbidden_terms(desc, file, it.line, severity, out);
                        }
                        walk_blocks(&it.blocks, file, severity, out);
                    }
                }
            },
            Block::Component(comp) => {
                walk_blocks(&comp.children, file, severity, out);
            }
            Block::CodeBlock(_) | Block::Math { .. } | Block::ThematicBreak { .. } => {}
        }
    }
}

fn contains_inline_code(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| match inline {
        Inline::Code(_) => true,
        Inline::Strong(c)
        | Inline::Emphasis(c)
        | Inline::Strikethrough(c)
        | Inline::Link { text: c, .. } => contains_inline_code(c),
        _ => false,
    })
}

fn check_heading(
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
                format!("Heading should use sentence case (unexpected capitalization `{clean}` in `{text}`)"),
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

fn check_inline_code_density(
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
                        let next_is_ws_or_end = i + 1 == bytes.len()
                            || bytes[i + 1].is_ascii_whitespace();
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
    let prefix = &text[..dot_idx];
    let lower = prefix.to_ascii_lowercase();
    ["e.g", "i.e", "etc", "vs", "fig", "no"]
        .iter()
        .any(|abbr| {
            lower.ends_with(abbr)
                && lower
                    .as_bytes()
                    .get(lower.len().saturating_sub(abbr.len() + 1))
                    .is_none_or(|b| !b.is_ascii_alphanumeric())
        })
}

fn check_forbidden_terms(
    text: &str,
    file: &str,
    line: usize,
    severity: DiagnosticSeverity,
    out: &mut Vec<Diagnostic>,
) {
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

    for word in FORBIDDEN_PROMO_WORDS {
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

fn contains_word_phrase(lower: &str, needle: &str) -> bool {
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

fn contains_internal_type(lower: &str, needle: &str) -> bool {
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

fn contains_layer_number(lower: &str) -> bool {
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

fn check_selling_point_count(
    text: &str,
    context: &str,
    file: &str,
    line: usize,
    severity: DiagnosticSeverity,
    out: &mut Vec<Diagnostic>,
) {
    let tokens: Vec<String> = text
        .split(|c: char| c.is_whitespace() || c == '-')
        .map(|t| {
            t.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '+' && c != ',')
                .to_ascii_lowercase()
        })
        .filter(|t| !t.is_empty())
        .collect();

    for i in 0..tokens.len() {
        if !is_count_token(&tokens[i]) {
            continue;
        }
        // Look ahead up to 3 words (`All 11 Native OS Controls`, `30+ components`, `100,000-Row`).
        let window_end = (i + 4).min(tokens.len());
        if let Some(noun) = tokens[i + 1..window_end]
            .iter()
            .find(|t| SELLING_POINT_NOUNS.contains(&t.as_str()))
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
    let core = core.strip_suffix('k').unwrap_or(core);
    let digits_only: String = core.chars().filter(|&c| c != ',').collect();
    !digits_only.is_empty() && digits_only.bytes().all(|b| b.is_ascii_digit())
}

fn check_inline_rust_fences(
    raw_source: &str,
    file: &str,
    severity: DiagnosticSeverity,
    out: &mut Vec<Diagnostic>,
) {
    let lines: Vec<&str> = raw_source.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let Some((_, fence_byte, fence_len, info)) = parse_code_fence_open(lines[i]) else {
            i += 1;
            continue;
        };
        let open_line = i + 1;
        let lang_token = info
            .trim()
            .split_whitespace()
            .next()
            .unwrap_or("")
            .split(',')
            .next()
            .unwrap_or("");
        let is_rust = lang_token.eq_ignore_ascii_case("rust") || lang_token.eq_ignore_ascii_case("rs");
        if is_rust && !has_file_include(info) {
            push(
                out,
                severity,
                DiagnosticKind::GuidelineInlineRustSnippet,
                file,
                open_line,
                "Rust code block must come from a compiled file via `file=…` (and optional `region=…`)".to_owned(),
            );
        }
        // Advance past closing fence.
        i += 1;
        while i < lines.len() {
            let trimmed = lines[i].trim_start_matches([' ', '\t']);
            let lead_cols = lines[i].len() - trimmed.len();
            if lead_cols < 4 {
                let run = trimmed.bytes().take_while(|&b| b == fence_byte).count();
                if run >= fence_len && trimmed[run..].trim().is_empty() {
                    i += 1;
                    break;
                }
            }
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile_document;

    fn lint(raw: &str) -> Vec<Diagnostic> {
        let page = compile_document("/guides/sample", "guides/sample.mdx", raw);
        validate_page_guidelines(&page, Some(raw))
    }

    #[test]
    fn enforces_error_when_type_present_and_warning_when_absent() {
        let untyped = "---\ntitle: \"Sample\"\n---\n\n# Sample\n\nA powerful API.\n";
        let diags = lint(untyped);
        assert!(diags.iter().all(|d| d.severity == DiagnosticSeverity::Warning));
        assert!(diags.iter().any(|d| d.kind == DiagnosticKind::GuidelinePageType));
        assert!(diags.iter().any(|d| d.kind == DiagnosticKind::GuidelinePromotionalWord));

        let typed = "---\ntitle: \"Sample\"\ntype: how-to\n---\n\n# Sample\n\nA powerful API.\n";
        let diags = lint(typed);
        assert!(diags.iter().all(|d| d.severity == DiagnosticSeverity::Error));
        assert!(!diags.iter().any(|d| d.kind == DiagnosticKind::GuidelinePageType));
        assert!(diags.iter().any(|d| d.kind == DiagnosticKind::GuidelinePromotionalWord));
    }

    #[test]
    fn rejects_invalid_page_type() {
        let raw = "---\ntitle: \"Sample\"\ntype: guide\n---\n\n# Sample\n\nHello.\n";
        let diags = lint(raw);
        assert!(diags.iter().any(|d| {
            d.kind == DiagnosticKind::GuidelinePageType && d.severity == DiagnosticSeverity::Error
        }));
    }

    #[test]
    fn checks_heading_rules() {
        let raw = "\
---
title: \"Clean page\"
type: how-to
---

# Clean page

## Add a button

## Show a Toast Message

## This heading has far too many words in it

## Use `Button` here

## Buttons (primary and secondary)

## FocusTrap and RovingFocus
";
        let diags = lint(raw);
        let heading_msgs: Vec<&str> = diags
            .iter()
            .filter(|d| d.kind == DiagnosticKind::GuidelineHeading)
            .map(|d| d.message.as_str())
            .collect();
        assert!(heading_msgs.iter().any(|m| m.contains("sentence case")), "{heading_msgs:?}");
        assert!(heading_msgs.iter().any(|m| m.contains("max 6")), "{heading_msgs:?}");
        assert!(heading_msgs.iter().any(|m| m.contains("inline code")), "{heading_msgs:?}");
        assert!(heading_msgs.iter().any(|m| m.contains("parentheses")), "{heading_msgs:?}");
        assert!(heading_msgs.iter().any(|m| m.contains("type names")), "{heading_msgs:?}");
        assert!(
            !heading_msgs.iter().any(|m| m.contains("Add a button")),
            "valid heading must not be flagged: {heading_msgs:?}"
        );
    }

    #[test]
    fn checks_inline_code_density_per_sentence() {
        let ok = "---\ntitle: \"Forms\"\ntype: how-to\n---\n\n# Forms\n\nAdd `ToastProvider` once and call `use_toast()`. Then call `save()`.\n";
        assert!(lint(ok).is_empty(), "unexpected diagnostics: {:?}", lint(ok));

        let too_many = "---\ntitle: \"Forms\"\ntype: how-to\n---\n\n# Forms\n\nUse `Button`, `Input`, and `Switch` together.\n";
        let diags = lint(too_many);
        assert!(diags.iter().any(|d| d.kind == DiagnosticKind::GuidelineInlineCodeDensity));
    }

    #[test]
    fn checks_internal_terms_and_promotional_words() {
        let raw = "\
---
title: \"Forms\"
type: how-to
---

# Forms

This seamless zero-copy pipeline uses FFI, ABI, NvSceneView, NodeStore, CommandBuffer, EventRing, runtime tier, layer 1, and a word table.
It is flagship, blazing, powerful, robust, world-class, native-speed, and zero-overhead.
";
        let diags = lint(raw);
        let internal_count = diags
            .iter()
            .filter(|d| d.kind == DiagnosticKind::GuidelineInternalTerm)
            .count();
        let promo_count = diags
            .iter()
            .filter(|d| d.kind == DiagnosticKind::GuidelinePromotionalWord)
            .count();
        assert!(internal_count >= 10, "expected >=10 internal term hits, got {internal_count}: {diags:?}");
        assert!(promo_count >= 8, "expected >=8 promo word hits, got {promo_count}: {diags:?}");

        // Word-boundary check: normal words containing `abi` or `ffi` must not trigger.
        let clean = "---\ntitle: \"Forms\"\ntype: how-to\n---\n\n# Forms\n\nYour app has the ability to handle office traffic.\n";
        assert!(lint(clean).is_empty(), "false positive: {:?}", lint(clean));
    }

    #[test]
    fn checks_selling_point_counts_in_titles_headings_and_badges() {
        let raw = "\
---
title: \"30+ components\"
badge: \"15\"
type: reference
---

# 100,000 rows in a list

## All 11 Native OS Controls
";
        let diags = lint(raw);
        let counts: Vec<&Diagnostic> = diags
            .iter()
            .filter(|d| d.kind == DiagnosticKind::GuidelineSellingPointCount)
            .collect();
        assert_eq!(counts.len(), 4, "expected title, badge, h1, h2 count hits: {counts:?}");

        assert!(is_allowed_badge("beta"));
        assert!(is_allowed_badge("Beta"));
        assert!(is_allowed_badge("v0.1"));
        assert!(is_allowed_badge("0.1.0"));
        assert!(!is_allowed_badge("15"));
        assert!(!is_allowed_badge("30+"));
    }

    #[test]
    fn checks_inline_rust_snippets_require_file_include() {
        let raw = "\
---
title: \"Buttons\"
type: how-to
---

# Buttons

```sh
cargo add nativeview-ui
```

```rust file=../../../examples/nativeview-docs-site/snippets/ui_components.rs region=buttons
```

```rust
fn inline_drift() {}
```
";
        let diags = lint(raw);
        let rust_diags: Vec<&Diagnostic> = diags
            .iter()
            .filter(|d| d.kind == DiagnosticKind::GuidelineInlineRustSnippet)
            .collect();
        assert_eq!(rust_diags.len(), 1, "expected exactly 1 inline rust error: {rust_diags:?}");
        assert_eq!(rust_diags[0].line, 15);
    }
}
