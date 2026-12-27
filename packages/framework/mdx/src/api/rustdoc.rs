//! Doc comments of API items compiled to page blocks and `# Examples` extraction.

use std::borrow::Cow;

use crate::api::{ApiIndex, ApiMemberExample};
use crate::ast::CompiledPage;

fn heading_level_and_title(line: &str) -> Option<(usize, &str)> {
    let trimmed = line.trim_start();
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = trimmed.get(hashes..)?;
    if !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let title = rest.trim().trim_end_matches('#').trim();
    Some((hashes, title))
}

fn is_examples_heading(title: &str) -> bool {
    title.eq_ignore_ascii_case("examples") || title.eq_ignore_ascii_case("example")
}

#[derive(Debug, Clone, Copy)]
struct FenceOpen<'a> {
    ch: char,
    len: usize,
    info: &'a str,
}

fn parse_fence_open(trimmed: &str) -> Option<FenceOpen<'_>> {
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let len = trimmed.bytes().take_while(|&b| b == first as u8).count();
    if len < 3 {
        return None;
    }
    let info = trimmed.get(len..).unwrap_or("");
    // CommonMark: backtick fence info strings cannot contain backticks.
    if first == '`' && info.contains('`') {
        return None;
    }
    Some(FenceOpen { ch: first, len, info })
}

fn is_fence_close(trimmed: &str, ch: char, min_len: usize) -> bool {
    let run = trimmed.bytes().take_while(|&b| b == ch as u8).count();
    run >= min_len && trimmed.get(run..).is_some_and(|rest| rest.trim().is_empty())
}

fn clean_fence_lang(raw: &str) -> Option<String> {
    let primary = raw
        .trim()
        .split([',', ' ', '\t'])
        .next()
        .unwrap_or("")
        .trim();
    if primary.is_empty() {
        return None;
    }
    // Rustdoc fence attributes without an explicit language imply Rust.
    if matches!(
        primary,
        "no_run"
            | "ignore"
            | "should_panic"
            | "compile_fail"
            | "edition2021"
            | "edition2024"
            | "rust"
            | "rs"
    ) {
        return Some("rust".to_owned());
    }
    Some(primary.to_owned())
}

fn is_rust_fence(lang: Option<&str>) -> bool {
    matches!(lang, None | Some("rust" | "rs"))
}

fn strip_rustdoc_hidden_lines(code: &str, is_rust: bool) -> String {
    if !is_rust {
        return code.trim_end_matches('\n').to_owned();
    }
    let mut out = Vec::new();
    for line in code.lines() {
        let trimmed = line.trim_start();
        let is_hidden = trimmed == "#"
            || (trimmed.starts_with("# ") && !trimmed.starts_with("#[") && !trimmed.starts_with("#!["));
        if is_hidden {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("##") {
            let lead = line.len() - trimmed.len();
            let mut unescaped = String::with_capacity(line.len().saturating_sub(1));
            unescaped.push_str(&line[..lead]);
            unescaped.push('#');
            unescaped.push_str(rest);
            out.push(unescaped);
        } else {
            out.push(line.to_owned());
        }
    }
    while out.first().is_some_and(|l| l.trim().is_empty()) {
        out.remove(0);
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    out.join("\n")
}

fn parse_inline_value_example(line: &str) -> Option<ApiMemberExample> {
    let trimmed = line.trim();
    let body = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .unwrap_or(trimmed)
        .trim();
    if !body.starts_with('`') {
        return None;
    }
    let rest = body.get(1..)?;
    let end = rest.find('`')?;
    let code = rest[..end].trim();
    if code.is_empty() {
        return None;
    }
    let after = rest[end + 1..].trim();
    let label = if after.is_empty() {
        None
    } else {
        let stripped = after
            .strip_prefix("—")
            .or_else(|| after.strip_prefix("–"))
            .or_else(|| after.strip_prefix('-'))
            .or_else(|| after.strip_prefix(':'))
            .map(str::trim)
            .filter(|s| !s.is_empty())?;
        Some(stripped.to_owned())
    };
    Some(ApiMemberExample {
        label,
        code: code.to_owned(),
        language: None,
    })
}

struct ActiveExampleFence {
    ch: char,
    len: usize,
    lang: Option<String>,
    label: Option<(usize, String)>,
    start_line: usize,
    buf: String,
}

struct SectionState {
    heading_line: usize,
    level: usize,
    extracted_any: bool,
    has_unextracted_prose: bool,
}

struct ParsedExamples {
    examples: Vec<ApiMemberExample>,
    consumed: Vec<bool>,
}

/// Single fence-aware parser shared by [`extract_member_examples`] and
/// [`strip_member_examples_section`]. Records exact consumed line ranges so unextracted prose and
/// malformed/unclosed fences are preserved rather than silently dropped.
fn parse_examples_sections(docs: &str) -> ParsedExamples {
    let lines: Vec<&str> = docs.lines().collect();
    let mut consumed = vec![false; lines.len()];
    let mut examples = Vec::new();
    let mut outer_fence: Option<(char, usize)> = None;
    let mut section: Option<SectionState> = None;
    let mut active_fence: Option<ActiveExampleFence> = None;
    let mut pending_label: Option<(usize, String)> = None;

    let finalize_section = |sec: SectionState, consumed: &mut [bool]| {
        if sec.extracted_any && !sec.has_unextracted_prose {
            consumed[sec.heading_line] = true;
        }
    };

    for (idx, &line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();

        if let Some(fence) = active_fence.as_mut() {
            if is_fence_close(trimmed, fence.ch, fence.len) {
                if let Some(closed) = active_fence.take() {
                    let is_rust = is_rust_fence(closed.lang.as_deref());
                    let code = strip_rustdoc_hidden_lines(&closed.buf, is_rust);
                    if !code.is_empty() {
                        if let Some((lbl_idx, _)) = &closed.label {
                            consumed[*lbl_idx] = true;
                        }
                        for slot in &mut consumed[closed.start_line..=idx] {
                            *slot = true;
                        }
                        examples.push(ApiMemberExample {
                            label: closed.label.map(|(_, s)| s),
                            code,
                            language: closed.lang.or_else(|| Some("rust".to_owned())),
                        });
                        if let Some(sec) = section.as_mut() {
                            sec.extracted_any = true;
                        }
                    } else if let Some(sec) = section.as_mut() {
                        sec.has_unextracted_prose = true;
                    }
                }
            } else {
                if !fence.buf.is_empty() {
                    fence.buf.push('\n');
                }
                fence.buf.push_str(line);
            }
            continue;
        }

        if section.is_none() {
            if let Some((ch, len)) = outer_fence {
                if is_fence_close(trimmed, ch, len) {
                    outer_fence = None;
                }
                continue;
            }
            if let Some(open) = parse_fence_open(trimmed) {
                outer_fence = Some((open.ch, open.len));
                continue;
            }
            if let Some((level, title)) = heading_level_and_title(line)
                && is_examples_heading(title)
            {
                section = Some(SectionState {
                    heading_line: idx,
                    level,
                    extracted_any: false,
                    has_unextracted_prose: false,
                });
                pending_label = None;
            }
            continue;
        }

        let base_level = section.as_ref().map_or(1, |s| s.level);
        if let Some((level, title)) = heading_level_and_title(line) {
            if level <= base_level {
                if let Some(prev) = section.take() {
                    let mut prev = prev;
                    if pending_label.take().is_some() {
                        prev.has_unextracted_prose = true;
                    }
                    finalize_section(prev, &mut consumed);
                }
                if is_examples_heading(title) {
                    section = Some(SectionState {
                        heading_line: idx,
                        level,
                        extracted_any: false,
                        has_unextracted_prose: false,
                    });
                }
                continue;
            }
            if pending_label.is_some()
                && let Some(sec) = section.as_mut()
            {
                sec.has_unextracted_prose = true;
            }
            if !title.is_empty() {
                pending_label = Some((idx, title.to_owned()));
            }
            continue;
        }

        if let Some(open) = parse_fence_open(trimmed) {
            let lang = clean_fence_lang(open.info);
            active_fence = Some(ActiveExampleFence {
                ch: open.ch,
                len: open.len,
                lang,
                label: pending_label.take(),
                start_line: idx,
                buf: String::new(),
            });
            continue;
        }

        if trimmed.is_empty() {
            continue;
        }
        if let Some(mut val_ex) = parse_inline_value_example(line) {
            if let Some((lbl_idx, lbl_text)) = pending_label.take() {
                if val_ex.label.is_none() {
                    val_ex.label = Some(lbl_text);
                    consumed[lbl_idx] = true;
                } else if let Some(sec) = section.as_mut() {
                    // Preserve the caption line when the inline example already carries its own label.
                    sec.has_unextracted_prose = true;
                }
            }
            consumed[idx] = true;
            examples.push(val_ex);
            if let Some(sec) = section.as_mut() {
                sec.extracted_any = true;
            }
        } else if !trimmed.starts_with("- ") && !trimmed.starts_with("* ") {
            let clean = trimmed.trim_matches('*').trim_end_matches(':').trim();
            if !clean.is_empty() && clean.len() <= 96 && pending_label.is_none() {
                pending_label = Some((idx, clean.to_owned()));
            } else if let Some(sec) = section.as_mut() {
                sec.has_unextracted_prose = true;
            }
        } else if let Some(sec) = section.as_mut() {
            sec.has_unextracted_prose = true;
        }
    }

    // Unclosed fence or trailing unmatched label leaves the section prose intact.
    if let Some(mut prev) = section.take() {
        if active_fence.is_some() || pending_label.is_some() {
            prev.has_unextracted_prose = true;
        }
        finalize_section(prev, &mut consumed);
    }

    ParsedExamples { examples, consumed }
}

/// Extracts structured examples from any `# Examples` / `# Example` section in a rustdoc string.
#[must_use]
pub fn extract_member_examples(docs: &str) -> Vec<ApiMemberExample> {
    parse_examples_sections(docs).examples
}

/// Returns `docs` with extracted `# Examples` / `# Example` snippets removed while preserving
/// unextracted prose or malformed/unclosed fences.
#[must_use]
pub fn strip_member_examples_section(docs: &str) -> String {
    let parsed = parse_examples_sections(docs);
    let mut out = Vec::new();
    for (idx, line) in docs.lines().enumerate() {
        if !parsed.consumed[idx] {
            out.push(line);
        }
    }
    out.join("\n").trim().to_owned()
}

/// Canonical member prose projection shared by stored shard compilation (`for_each_api_text`)
/// and live/hydrated UI rendering (`ApiMemberRow`) so native and browser builds look up identical
/// compiled doc keys.
#[must_use]
pub fn member_prose_for_display(member_docs: &str, has_examples: bool) -> Cow<'_, str> {
    if !has_examples {
        Cow::Borrowed(member_docs)
    } else {
        Cow::Owned(strip_member_examples_section(member_docs))
    }
}

/// Convert rustdoc shortcut intra-doc links (``[`Item::method`]``) into plain inline code spans
/// (`` `Item::method` ``) so `nativeview-mdx` renders them without literal `[` / `]` brackets and
/// our inline auto-linker links them directly to embedded `/docs/api/...` pages.
#[cfg(feature = "compile")]
fn normalize_rustdoc_markdown(docs: &str) -> String {
    let mut out = String::with_capacity(docs.len());
    let mut open_fence: Option<(char, usize)> = None;
    for (idx, line) in docs.lines().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let trimmed = line.trim_start();
        if let Some((ch, len)) = open_fence {
            if is_fence_close(trimmed, ch, len) {
                open_fence = None;
            }
            out.push_str(line);
            continue;
        }
        if let Some(open) = parse_fence_open(trimmed) {
            open_fence = Some((open.ch, open.len));
            out.push_str(line);
            continue;
        }
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'['
                && i + 1 < bytes.len()
                && bytes[i + 1] == b'`'
                && let Some(close_rel) = line[i + 2..].find("`]")
            {
                let after = i + 2 + close_rel + 2;
                let followed_by_target =
                    after < bytes.len() && (bytes[after] == b'(' || bytes[after] == b'[');
                if !followed_by_target {
                    let inner = &line[i + 2..i + 2 + close_rel];
                    out.push('`');
                    out.push_str(inner);
                    out.push('`');
                    i = after;
                    continue;
                }
            }
            let ch = line[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

impl ApiIndex {
    /// Compiles the doc comment `docs` shown at `route`.
    ///
    /// Without the `compile` feature (browser builds) this returns the form stored in the crate's
    /// API shard, or the raw text as one paragraph when the shard has none.
    #[must_use]
    pub fn compile_docs(&self, route: &str, docs: &str) -> CompiledPage {
        #[cfg(feature = "compile")]
        {
            crate::compile_document(route, "", &normalize_rustdoc_markdown(docs))
        }
        #[cfg(not(feature = "compile"))]
        {
            use crate::ast::{Block, Inline};
            let (toc, blocks) = self.stored_docs(route, docs).unwrap_or_else(|| {
                let content = vec![Inline::Text(docs.to_owned())];
                (Vec::new(), vec![Block::Paragraph { content, line: 1 }])
            });
            CompiledPage {
                toc,
                blocks,
                ..CompiledPage::stub(crate::ast::normalize_route(route))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_unextracted_inline_sentences_and_mixed_captions() {
        let docs = "Intro.\n\n# Examples\n\nCommon presets\n- `\"1920x1080\"` — Full HD\n- `foo` is useful when tuning capture.\n\n```rust\n# fn hidden() {}\nlet x = 1;\n```\n";
        let exs = extract_member_examples(docs);
        assert_eq!(exs.len(), 2);
        assert_eq!(exs[0].code, "\"1920x1080\"");
        assert_eq!(exs[0].label.as_deref(), Some("Full HD"));
        assert_eq!(exs[1].code, "let x = 1;");

        let stripped = strip_member_examples_section(docs);
        assert!(stripped.contains("Common presets"), "caption before labeled inline example preserved: {stripped}");
        assert!(stripped.contains("`foo` is useful when tuning capture."), "inline prose without separator preserved: {stripped}");
        assert!(!stripped.contains("let x = 1;"), "extracted code fence removed: {stripped}");
    }
}
