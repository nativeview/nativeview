//! Shared `<LangTabs>` language-coverage helpers used by `nativeview-docs`,
//! `nativeview-docs-site check`, and `[INV:langtabs-complete]` in `nativeview-arch-invariants`.

use std::collections::BTreeSet;

use crate::api::ApiLanguage;
use crate::ast::{Block, CodeBlock, ComponentNode, DirectiveBlock, Frontmatter, PropValue};

/// MDX tag name of `<LangTabs>`.
pub const LANG_TABS_COMPONENT: &str = "LangTabs";

/// MDX tag name of `<LangOnly>`.
pub const LANG_ONLY_COMPONENT: &str = "LangOnly";

/// Repository-relative path of the shrinking `[INV:langtabs-complete]` allowlist.
pub const LANGTABS_ALLOWLIST_PATH: &str = "docs/langtabs-allowlist.txt";

/// Repository-relative root directory of top-level site documentation pages.
pub const DOCS_CONTENT_DIR: &str = "docs/content";

/// A Rust (`rust`, `rs`) or non-`nativeview.toml` TOML (`toml`) fenced code block found outside
/// `<LangTabs>` and `<LangOnly lang="rust">`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnwrappedRustCodeBlock {
    /// 1-based starting line number in the source document.
    pub line: usize,
    /// Normalized lowercase fence language token (`"rust"`, `"rs"`, or `"toml"`).
    pub lang: String,
}

/// Returns `true` when `frontmatter` marks a page or crate as Rust-only (`badge: "Rust-only"`).
#[must_use]
pub fn frontmatter_is_rust_only(fm: &Frontmatter) -> bool {
    fm.badge
        .as_deref()
        .is_some_and(|badge| badge.trim().eq_ignore_ascii_case("rust-only"))
}

/// Returns `true` when `path` is a Markdown or MDX documentation page (`.mdx` or `.md`).
#[must_use]
pub fn is_doc_page_path(path: &str) -> bool {
    path.ends_with(".mdx") || path.ends_with(".md")
}

/// Returns `true` when a `docs/content/` page lives under `hosts/` (where host-specific
/// comparison pages such as `hosts/swiftui-flutter.mdx` intentionally show a subset of SDK
/// languages in `<LangTabs>`, still requiring at least 2 distinct SDK languages).
#[must_use]
pub fn content_page_allows_partial_langtabs(path: &str) -> bool {
    let normalized = path.trim_start_matches('/');
    let rel = normalized
        .strip_prefix("docs/content/")
        .unwrap_or(normalized);
    rel.starts_with("hosts/")
}

/// Parses the comma-separated `lang` attribute of `<LangOnly lang="rust,cpp">`.
///
/// Returns deduplicated [`ApiLanguage`] values in source order, or an actionable error message
/// when the attribute is empty or names an unknown SDK language token.
pub fn parse_lang_only_languages(raw: &str) -> Result<Vec<ApiLanguage>, String> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let token = part.trim();
        if token.is_empty() {
            continue;
        }
        let Some(lang) = ApiLanguage::parse(token) else {
            return Err(format!(
                "unknown SDK language `{token}` in <{LANG_ONLY_COMPONENT} lang=...> (expected rust, swift, kotlin, dart, cpp, or typescript)"
            ));
        };
        if !out.contains(&lang) {
            out.push(lang);
        }
    }
    if out.is_empty() {
        return Err(format!(
            "<{LANG_ONLY_COMPONENT}> requires a non-empty `lang` attribute"
        ));
    }
    Ok(out)
}

/// One page-level `<LangTabs>` / `<LangOnly>` / unwrapped-Rust validation issue produced by
/// [`validate_page_lang_blocks`] or [`validate_page_lang_blocks_with_coverage`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LangPageIssue {
    /// 1-based starting line number in the source document.
    pub line: usize,
    /// 1-based starting column number in the source document.
    pub column: usize,
    /// Short offending snippet (for example `` ```rust ``, `<LangTabs>`, or missing language names).
    pub snippet: String,
    /// Actionable human-readable diagnostic message.
    pub message: String,
}

/// Language-coverage policy for `<LangTabs>` blocks checked by
/// [`validate_page_lang_blocks_with_coverage`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LangTabsCoverage {
    /// Every `<LangTabs>` must cover all 6 SDK languages ([`ApiLanguage::ALL`]) and never nest
    /// inside `<LangOnly>`.
    AllSix,
    /// Host comparison pages (`docs/content/hosts/`): every `<LangTabs>` must cover at least 2
    /// distinct SDK languages (a 1-language `<LangTabs>` is rejected so it cannot bypass
    /// unwrapped-Rust checks) and never nest inside `<LangOnly>`.
    AtLeastTwo,
    /// Allowlisted spec crate entry pages (`docs/langtabs-allowlist.txt`): unwrapped Rust/TOML,
    /// `<LangOnly>` syntax, and `<LangTabs>` structural checks still run, while missing-language
    /// coverage and nesting checks are deferred to the allowlist ratchet.
    Allowlisted,
}

/// A `<LangTabs>` block that omits one or more of the 6 SDK languages or is nested inside
/// `<LangOnly>` (hiding it from other languages).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncompleteLangTabs {
    /// 1-based starting line number of the `<LangTabs>` component in the source document.
    pub line: usize,
    /// Missing SDK languages in canonical [`ApiLanguage::ALL`] order (empty when all 6 languages
    /// are present and the only defect is nesting inside `<LangOnly>`).
    pub missing: Vec<ApiLanguage>,
    /// `true` when this `<LangTabs>` is nested inside a `<LangOnly>` component.
    pub inside_lang_only: bool,
}

/// Returns `true` when `comp` (`<LangOnly>`) restricts visibility strictly to Rust (`lang="rust"`,
/// case-insensitive, with at least one token and every token parsing to [`ApiLanguage::Rust`]).
fn lang_only_is_strictly_rust(comp: &ComponentNode) -> bool {
    matches!(
        comp.prop("lang"),
        Some(PropValue::String(raw))
            if parse_lang_only_languages(raw).as_deref() == Ok([ApiLanguage::Rust].as_slice())
    )
}

/// Returns `true` for a cross-language `nativeview.toml` app build manifest block
/// (` ```toml title="nativeview.toml" `), which applies across all 6 SDK languages.
/// Untitled `toml` blocks and `Cargo.toml` blocks return `false` and remain flagged.
fn is_cross_language_manifest(lang: &str, cb: &CodeBlock) -> bool {
    lang == "toml"
        && cb
            .title
            .as_deref()
            .is_some_and(|t| t.trim().eq_ignore_ascii_case("nativeview.toml"))
}

/// Recursively walks `blocks` and returns every Rust (`rust`, `rs`) or non-`nativeview.toml` TOML
/// (`toml`) fenced code block that is not enclosed by `<LangTabs>` or a strictly Rust
/// `<LangOnly lang="rust">`.
#[must_use]
pub fn find_unwrapped_rust_code_blocks(blocks: &[Block]) -> Vec<UnwrappedRustCodeBlock> {
    let mut out = Vec::new();
    walk_blocks_for_unwrapped_rust(blocks, &mut out);
    out
}

fn visit_non_component_children(block: &Block, f: &mut impl FnMut(&[Block])) {
    match block {
        Block::Directive(DirectiveBlock::Callout { blocks, .. })
        | Block::Directive(DirectiveBlock::Demo { blocks, .. })
        | Block::Directive(DirectiveBlock::Custom { blocks, .. })
        | Block::Blockquote { blocks, .. } => f(blocks),
        Block::Directive(DirectiveBlock::Tabs { items, .. }) => {
            for item in items {
                f(&item.blocks);
            }
        }
        Block::Directive(DirectiveBlock::Steps { items, .. }) => {
            for item in items {
                f(&item.blocks);
            }
        }
        Block::Directive(DirectiveBlock::Cards { items, .. }) => {
            for item in items {
                f(&item.blocks);
            }
        }
        Block::List { items, .. } => {
            for item in items {
                f(&item.blocks);
            }
        }
        Block::Component(_)
        | Block::Heading { .. }
        | Block::Paragraph { .. }
        | Block::Table { .. }
        | Block::CodeBlock(_)
        | Block::Math { .. }
        | Block::ThematicBreak { .. } => {}
    }
}

fn walk_blocks_for_unwrapped_rust(blocks: &[Block], out: &mut Vec<UnwrappedRustCodeBlock>) {
    for block in blocks {
        match block {
            Block::CodeBlock(cb) => {
                if let Some(lang) = unwrapped_rust_fence_token(cb) {
                    out.push(UnwrappedRustCodeBlock { line: cb.line, lang });
                }
            }
            Block::Component(comp) => {
                if comp.name == LANG_TABS_COMPONENT
                    || (comp.name == LANG_ONLY_COMPONENT && lang_only_is_strictly_rust(comp))
                {
                    continue;
                }
                walk_blocks_for_unwrapped_rust(&comp.children, out);
            }
            other => visit_non_component_children(other, &mut |children| {
                walk_blocks_for_unwrapped_rust(children, out);
            }),
        }
    }
}

/// Result of checking whether a page's AST contains a `<LangTabs>` covering all 6 SDK languages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LangTabsCompleteness {
    /// At least one `<LangTabs>` block covers every [`ApiLanguage::ALL`] language.
    Complete,
    /// At least one `<LangTabs>` block exists, but none covers all 6 languages; carries the
    /// smallest missing-language set in canonical [`ApiLanguage::ALL`] order.
    MissingLanguages(Vec<ApiLanguage>),
    /// The document contains no `<LangTabs>` component at all.
    NoLangTabs,
}

/// Resolves the SDK language of a fenced [`CodeBlock`]: its `sdk=<language>` meta token when
/// present (an unrecognized `sdk=` value returns `None` so typos surface in checks), else its
/// fence tag.
#[must_use]
pub fn code_block_sdk_language(block: &CodeBlock) -> Option<ApiLanguage> {
    match block
        .meta
        .split_whitespace()
        .find_map(|token| token.strip_prefix("sdk="))
    {
        Some(value) => ApiLanguage::parse(value.trim_matches(['"', '\''])),
        None => block.lang.as_deref().and_then(ApiLanguage::parse),
    }
}

/// Parses a newline-delimited allowlist file (`docs/langtabs-allowlist.txt`), ignoring blank lines
/// and `#` comments.
#[must_use]
pub fn parse_langtabs_allowlist(content: &str) -> BTreeSet<String> {
    content
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

/// Validates the formatting of `docs/langtabs-allowlist.txt` (sorted alphabetically with no
/// duplicates), returning `(1-based line, message)` for each violation.
#[must_use]
pub fn validate_langtabs_allowlist_format(raw: &str) -> Vec<(usize, String)> {
    let mut errors = Vec::new();
    let mut prev: Option<&str> = None;
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for (idx, raw_line) in raw.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if !seen.insert(line) {
            errors.push((
                idx + 1,
                format!(
                    "Duplicate allowlist entry `{line}` in `{LANGTABS_ALLOWLIST_PATH}` ([INV:langtabs-complete])"
                ),
            ));
        }
        if let Some(p) = prev
            && line < p
        {
            errors.push((
                idx + 1,
                format!(
                    "Allowlist entry `{line}` is out of alphabetical order (after `{p}`) in `{LANGTABS_ALLOWLIST_PATH}` ([INV:langtabs-complete])"
                ),
            ));
        }
        prev = Some(line);
    }
    errors
}

fn langtabs_missing_languages(comp: &ComponentNode) -> Vec<ApiLanguage> {
    let mut present = BTreeSet::new();
    for child in &comp.children {
        if let Block::CodeBlock(cb) = child
            && let Some(lang) = code_block_sdk_language(cb)
        {
            present.insert(lang);
        }
    }
    ApiLanguage::ALL
        .into_iter()
        .filter(|lang| !present.contains(lang))
        .collect()
}

/// Walks `blocks` and returns every `<LangTabs>` block that omits one or more
/// [`ApiLanguage::ALL`] languages or is nested inside `<LangOnly>`.
#[must_use]
pub fn find_incomplete_langtabs(blocks: &[Block]) -> Vec<IncompleteLangTabs> {
    let mut out = Vec::new();
    walk_blocks_for_incomplete_langtabs(blocks, false, &mut out);
    out
}

fn walk_blocks_for_incomplete_langtabs(
    blocks: &[Block],
    in_lang_only: bool,
    out: &mut Vec<IncompleteLangTabs>,
) {
    for block in blocks {
        match block {
            Block::Component(comp) => {
                if comp.name == LANG_TABS_COMPONENT {
                    let missing = langtabs_missing_languages(comp);
                    if !missing.is_empty() || in_lang_only {
                        out.push(IncompleteLangTabs {
                            line: comp.pos.line,
                            missing,
                            inside_lang_only: in_lang_only,
                        });
                    }
                }
                let child_in_lang_only = in_lang_only || comp.name == LANG_ONLY_COMPONENT;
                walk_blocks_for_incomplete_langtabs(&comp.children, child_in_lang_only, out);
            }
            other => visit_non_component_children(other, &mut |children| {
                walk_blocks_for_incomplete_langtabs(children, in_lang_only, out);
            }),
        }
    }
}

/// Checks whether any `<LangTabs>` block in `blocks` (outside `<LangOnly>`) covers all 6
/// [`ApiLanguage::ALL`] languages.
#[must_use]
pub fn check_blocks_langtabs_complete(blocks: &[Block]) -> LangTabsCompleteness {
    let mut best_missing: Option<Vec<ApiLanguage>> = None;
    walk_blocks_for_langtabs(blocks, &mut best_missing);
    match best_missing {
        None => LangTabsCompleteness::NoLangTabs,
        Some(missing) if missing.is_empty() => LangTabsCompleteness::Complete,
        Some(missing) => LangTabsCompleteness::MissingLanguages(missing),
    }
}

fn walk_blocks_for_langtabs(blocks: &[Block], best_missing: &mut Option<Vec<ApiLanguage>>) {
    for block in blocks {
        if best_missing.as_ref().is_some_and(Vec::is_empty) {
            return;
        }
        match block {
            Block::Component(comp) => {
                if comp.name == LANG_ONLY_COMPONENT {
                    continue;
                }
                if comp.name == LANG_TABS_COMPONENT {
                    let missing = langtabs_missing_languages(comp);
                    let is_better = best_missing
                        .as_ref()
                        .is_none_or(|prev| missing.len() < prev.len());
                    if is_better {
                        *best_missing = Some(missing);
                    }
                }
                walk_blocks_for_langtabs(&comp.children, best_missing);
            }
            other => visit_non_component_children(other, &mut |children| {
                walk_blocks_for_langtabs(children, best_missing);
            }),
        }
    }
}

/// Validates all page-level `<LangTabs>`, `<LangOnly>`, and unwrapped Rust/TOML rules in a single
/// pass.
///
/// When `allow_partial_langtabs` is `false`, every `<LangTabs>` must cover all 6 SDK languages;
/// when `true` (`docs/content/hosts/`), every `<LangTabs>` must still cover at least 2 distinct
/// SDK languages so a 1-language `<LangTabs>` cannot bypass unwrapped-Rust checks.
#[must_use]
pub fn validate_page_lang_blocks(blocks: &[Block], allow_partial_langtabs: bool) -> Vec<LangPageIssue> {
    let coverage = if allow_partial_langtabs {
        LangTabsCoverage::AtLeastTwo
    } else {
        LangTabsCoverage::AllSix
    };
    validate_page_lang_blocks_with_coverage(blocks, coverage)
}

/// Validates all page-level `<LangTabs>`, `<LangOnly>`, and unwrapped Rust/TOML rules using an
/// explicit [`LangTabsCoverage`] policy:
///
/// - Unwrapped `rust`, `rs`, or non-`nativeview.toml` `toml` code blocks outside `<LangTabs>` and
///   strictly Rust `<LangOnly lang="rust">`.
/// - `<LangOnly lang="...">` attribute validation via [`parse_lang_only_languages`].
/// - `<LangTabs>` structural checks (non-empty, fenced `CodeBlock` children only, recognized SDK
///   language on every child, no duplicate SDK language tabs).
/// - `<LangTabs>` nesting inside `<LangOnly>` and SDK language coverage per `coverage`.
#[must_use]
pub fn validate_page_lang_blocks_with_coverage(
    blocks: &[Block],
    coverage: LangTabsCoverage,
) -> Vec<LangPageIssue> {
    let mut out = Vec::new();
    walk_page_lang_blocks(blocks, false, false, coverage, &mut out);
    out
}

fn walk_page_lang_blocks(
    blocks: &[Block],
    in_strict_rust_lang_only: bool,
    in_any_lang_only: bool,
    coverage: LangTabsCoverage,
    out: &mut Vec<LangPageIssue>,
) {
    for block in blocks {
        match block {
            Block::CodeBlock(cb) => {
                if !in_strict_rust_lang_only
                    && let Some(token) = unwrapped_rust_fence_token(cb)
                {
                    out.push(LangPageIssue {
                        line: cb.line,
                        column: 1,
                        snippet: format!("```{token}"),
                        message: format!(
                            "Unwrapped `{token}` code block: upgrade to a 6-language `<LangTabs>` block or wrap Rust-only snippets in `<LangOnly lang=\"rust\">` ([INV:langtabs-complete])"
                        ),
                    });
                }
            }
            Block::Component(comp) if comp.name == LANG_ONLY_COMPONENT => {
                let raw = match comp.prop("lang") {
                    Some(PropValue::String(s)) => s.as_str(),
                    _ => "",
                };
                let is_strictly_rust = match parse_lang_only_languages(raw) {
                    Ok(langs) => langs.as_slice() == [ApiLanguage::Rust],
                    Err(msg) => {
                        out.push(LangPageIssue {
                            line: comp.pos.line,
                            column: comp.pos.column,
                            snippet: format!("<{LANG_ONLY_COMPONENT}>"),
                            message: format!("{msg} ([INV:langtabs-complete])"),
                        });
                        false
                    }
                };
                walk_page_lang_blocks(
                    &comp.children,
                    in_strict_rust_lang_only || is_strictly_rust,
                    true,
                    coverage,
                    out,
                );
            }
            Block::Component(comp) if comp.name == LANG_TABS_COMPONENT => {
                validate_lang_tabs_component(comp, in_any_lang_only, coverage, out);
            }
            Block::Component(comp) => {
                walk_page_lang_blocks(
                    &comp.children,
                    in_strict_rust_lang_only,
                    in_any_lang_only,
                    coverage,
                    out,
                );
            }
            other => visit_non_component_children(other, &mut |children| {
                walk_page_lang_blocks(
                    children,
                    in_strict_rust_lang_only,
                    in_any_lang_only,
                    coverage,
                    out,
                );
            }),
        }
    }
}

fn unwrapped_rust_fence_token(cb: &CodeBlock) -> Option<String> {
    let raw_lang = cb.lang.as_deref()?;
    let token = raw_lang
        .split(',')
        .next()
        .unwrap_or(raw_lang)
        .trim()
        .to_ascii_lowercase();
    if matches!(token.as_str(), "rust" | "rs" | "toml") && !is_cross_language_manifest(&token, cb) {
        Some(token)
    } else {
        None
    }
}

fn validate_lang_tabs_component(
    comp: &ComponentNode,
    in_any_lang_only: bool,
    coverage: LangTabsCoverage,
    out: &mut Vec<LangPageIssue>,
) {
    if in_any_lang_only && coverage != LangTabsCoverage::Allowlisted {
        out.push(LangPageIssue {
            line: comp.pos.line,
            column: comp.pos.column,
            snippet: format!("<{LANG_TABS_COMPONENT}>"),
            message: format!(
                "nests `<{LANG_TABS_COMPONENT}>` inside `<{LANG_ONLY_COMPONENT}>`, hiding it from non-matching languages ([INV:langtabs-complete])"
            ),
        });
    }

    if comp.children.is_empty() {
        out.push(LangPageIssue {
            line: comp.pos.line,
            column: comp.pos.column,
            snippet: format!("<{LANG_TABS_COMPONENT}>"),
            message: format!("<{LANG_TABS_COMPONENT}> is empty ([INV:langtabs-complete])"),
        });
        return;
    }

    let mut present = BTreeSet::new();
    for child in &comp.children {
        match child {
            Block::CodeBlock(cb) => match code_block_sdk_language(cb) {
                Some(language) if !present.insert(language) => out.push(LangPageIssue {
                    line: cb.line,
                    column: 1,
                    snippet: format!("<{LANG_TABS_COMPONENT}> ({})", language.as_str()),
                    message: format!(
                        "<{LANG_TABS_COMPONENT}> has two {} blocks ([INV:langtabs-complete])",
                        language.label()
                    ),
                }),
                Some(_) => {}
                None => out.push(LangPageIssue {
                    line: cb.line,
                    column: 1,
                    snippet: cb.lang.clone().unwrap_or_default(),
                    message: format!(
                        "<{LANG_TABS_COMPONENT}> block `{}` names no SDK language: use a language fence tag or add `sdk=<rust|swift|kotlin|dart|cpp|typescript>` ([INV:langtabs-complete])",
                        cb.lang.as_deref().unwrap_or("")
                    ),
                }),
            },
            _ => out.push(LangPageIssue {
                line: comp.pos.line,
                column: comp.pos.column,
                snippet: format!("<{LANG_TABS_COMPONENT}>"),
                message: format!(
                    "<{LANG_TABS_COMPONENT}> children must be fenced code blocks ([INV:langtabs-complete])"
                ),
            }),
        }
    }

    match coverage {
        LangTabsCoverage::AllSix => {
            let missing: Vec<&str> = ApiLanguage::ALL
                .into_iter()
                .filter(|lang| !present.contains(lang))
                .map(ApiLanguage::as_str)
                .collect();
            if !missing.is_empty() {
                let names = missing.join(", ");
                out.push(LangPageIssue {
                    line: comp.pos.line,
                    column: comp.pos.column,
                    snippet: names.clone(),
                    message: format!(
                        "`<{LANG_TABS_COMPONENT}>` is missing SDK language(s): {names} ([INV:langtabs-complete])"
                    ),
                });
            }
        }
        LangTabsCoverage::AtLeastTwo => {
            if present.len() < 2 {
                let found: Vec<&str> = present.iter().map(|l| l.as_str()).collect();
                let found_desc = if found.is_empty() {
                    "0".to_owned()
                } else {
                    format!("{} ({})", found.len(), found.join(", "))
                };
                out.push(LangPageIssue {
                    line: comp.pos.line,
                    column: comp.pos.column,
                    snippet: if found.is_empty() {
                        format!("<{LANG_TABS_COMPONENT}>")
                    } else {
                        found.join(", ")
                    },
                    message: format!(
                        "`<{LANG_TABS_COMPONENT}>` requires at least 2 distinct SDK languages (found {found_desc}); wrap single-language snippets in `<{LANG_ONLY_COMPONENT}>` instead ([INV:langtabs-complete])"
                    ),
                });
            }
        }
        LangTabsCoverage::Allowlisted => {}
    }
}

#[cfg(test)]
mod tests;
