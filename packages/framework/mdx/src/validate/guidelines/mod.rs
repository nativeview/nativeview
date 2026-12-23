//! Public documentation guideline lint rules (see `docs/design/guidelines.md`).
//!
//! Enforces every `[lint]` rule as [`DiagnosticSeverity::Error`] on pages that declare a
//! frontmatter `type:`, and reports violations as [`DiagnosticSeverity::Warning`] on untyped
//! pages so the site-wide rollout can track per-page warning counts.

mod rules;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use crate::ast::{Block, CompiledPage, CompiledSite, DirectiveBlock};
use crate::include::has_file_include;
use crate::parser::parse_code_fence_open;

use super::{Diagnostic, DiagnosticKind, DiagnosticSeverity};
pub use rules::{
    EXTRA_HYPE_ADJECTIVES, FORBIDDEN_INTERNAL_TERMS, FORBIDDEN_INTERNAL_TYPES,
    FORBIDDEN_PROMO_WORDS, contains_internal_type, contains_layer_number, contains_word_phrase,
};
use rules::{
    check_forbidden_terms, check_heading, check_inline_code_density, check_selling_point_count,
};

/// Valid values of the `type:` frontmatter key.
pub const VALID_PAGE_TYPES: [&str; 4] = ["tutorial", "how-to", "reference", "explanation"];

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

/// Validate a single [`CompiledPage`] against every `[lint]` rule in `docs/design/guidelines.md`.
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
        check_selling_point_count(
            title,
            "Frontmatter title",
            &page.source_path,
            1,
            severity,
            &mut out,
        );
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
            format!(
                "Badge `{badge}` uses a count as a selling point (only `beta` and version numbers are allowed)"
            ),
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

pub(super) fn push(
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
        let is_rust =
            lang_token.eq_ignore_ascii_case("rust") || lang_token.eq_ignore_ascii_case("rs");
        if is_rust && !has_file_include(info) {
            push(
                out,
                severity,
                DiagnosticKind::GuidelineInlineRustSnippet,
                file,
                open_line,
                "Rust code block must come from a compiled file via `file=…` (and optional `region=…`)"
                    .to_owned(),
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
