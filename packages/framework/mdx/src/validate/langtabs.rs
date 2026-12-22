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

/// A Rust (`rust`, `rs`) or TOML (`toml`) fenced code block found outside `<LangTabs>` and
/// `<LangOnly>`.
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
    let Some(PropValue::String(raw)) = comp.prop("lang") else {
        return false;
    };
    let mut found_any = false;
    for part in raw.split(',') {
        let token = part.trim();
        if token.is_empty() {
            continue;
        }
        found_any = true;
        if ApiLanguage::parse(token) != Some(ApiLanguage::Rust) {
            return false;
        }
    }
    found_any
}

/// Recursively walks `blocks` and returns every Rust (`rust`, `rs`) or TOML (`toml`) fenced
/// code block that is not enclosed by `<LangTabs>` or a strictly Rust `<LangOnly lang="rust">`.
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
                if let Some(raw_lang) = cb.lang.as_deref() {
                    let token = raw_lang
                        .split(',')
                        .next()
                        .unwrap_or(raw_lang)
                        .trim()
                        .to_ascii_lowercase();
                    if matches!(token.as_str(), "rust" | "rs" | "toml") {
                        out.push(UnwrappedRustCodeBlock {
                            line: cb.line,
                            lang: token,
                        });
                    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile_document;

    #[test]
    fn detects_complete_missing_and_absent_langtabs() {
        let complete = compile_document(
            "/m",
            "m.mdx",
            "<LangTabs>\n\n```rust\nfn a() {}\n```\n\n```swift\nfunc a() {}\n```\n\n```kotlin\nfun a() {}\n```\n\n```dart\nvoid a() {}\n```\n\n```cpp\nvoid a() {}\n```\n\n```typescript\nfunction a() {}\n```\n\n</LangTabs>\n",
        );
        assert_eq!(
            check_blocks_langtabs_complete(&complete.blocks),
            LangTabsCompleteness::Complete
        );

        let partial = compile_document(
            "/m",
            "m.mdx",
            "<LangTabs>\n\n```rust\nfn a() {}\n```\n\n```yaml sdk=dart\nname: x\n```\n\n</LangTabs>\n",
        );
        assert_eq!(
            check_blocks_langtabs_complete(&partial.blocks),
            LangTabsCompleteness::MissingLanguages(vec![
                ApiLanguage::Swift,
                ApiLanguage::Kotlin,
                ApiLanguage::Cpp,
                ApiLanguage::TypeScript,
            ])
        );

        let none = compile_document("/m", "m.mdx", "# Title\n\n```rust\nfn a() {}\n```\n");
        assert_eq!(
            check_blocks_langtabs_complete(&none.blocks),
            LangTabsCompleteness::NoLangTabs
        );
    }

    #[test]
    fn finds_unwrapped_rust_rs_and_toml_with_accurate_line_numbers() {
        let mdx = "\
---
title: Test
---

```rust
fn plain() {}
```

```rust,ignore
fn ignored() {}
```

```rs
fn short_tag() {}
```

```toml
[dependencies]
foo = \"0.1\"
```
";
        let page = compile_document("/m", "m.mdx", mdx);
        assert_eq!(
            find_unwrapped_rust_code_blocks(&page.blocks),
            vec![
                UnwrappedRustCodeBlock {
                    line: 5,
                    lang: "rust".into()
                },
                UnwrappedRustCodeBlock {
                    line: 9,
                    lang: "rust".into()
                },
                UnwrappedRustCodeBlock {
                    line: 13,
                    lang: "rust".into()
                },
                UnwrappedRustCodeBlock {
                    line: 17,
                    lang: "toml".into()
                },
            ]
        );

        // Defensive check for raw AST blocks whose `lang` was not normalized by the parser.
        let raw_blocks = vec![
            Block::CodeBlock(CodeBlock {
                lang: Some("rs,no_run".into()),
                title: None,
                highlight_lines: Vec::new(),
                show_line_numbers: false,
                live: false,
                meta: String::new(),
                code: "let _ = 1;".into(),
                highlighted: Vec::new(),
                line: 42,
            }),
            Block::CodeBlock(CodeBlock {
                lang: Some("TOML".into()),
                title: None,
                highlight_lines: Vec::new(),
                show_line_numbers: false,
                live: false,
                meta: String::new(),
                code: "x = 1".into(),
                highlighted: Vec::new(),
                line: 48,
            }),
        ];
        assert_eq!(
            find_unwrapped_rust_code_blocks(&raw_blocks),
            vec![
                UnwrappedRustCodeBlock {
                    line: 42,
                    lang: "rs".into()
                },
                UnwrappedRustCodeBlock {
                    line: 48,
                    lang: "toml".into()
                },
            ]
        );
    }

    #[test]
    fn ignores_fences_inside_langtabs_and_langonly_including_nested_containers() {
        let mdx = "\
---
title: Scoped
---

<LangTabs>

```rust
fn in_tabs() {}
```

```toml sdk=rust
[dependencies]
foo = \"0.1\"
```

</LangTabs>

<LangOnly lang=\"rust\">

```rust
fn in_lang_only() {}
```

:::callout{type=\"tip\"}

```toml
[dependencies]
bar = \"0.1\"
```

:::

:::tabs
@tab Cargo
```rust,ignore
fn inside_directive_tabs() {}
```
:::

- List item:

  ```rs
  fn inside_list() {}
  ```

</LangOnly>
";
        let page = compile_document("/m", "m.mdx", mdx);
        assert!(
            find_unwrapped_rust_code_blocks(&page.blocks).is_empty(),
            "fences inside <LangTabs>/<LangOnly> must not be flagged: {:?}",
            find_unwrapped_rust_code_blocks(&page.blocks)
        );
    }

    #[test]
    fn ignores_non_rust_fences_and_flags_nested_unwrapped_fences() {
        let ok_mdx = "\
---
title: Non-Rust
---

```xml
<manifest/>
```

```json
{\"ok\": true}
```

```css
body { color: red; }
```

```bash
echo hi
```

```wgsl
@fragment fn main() -> @location(0) vec4<f32> { return vec4(1.0); }
```

```javascript
console.log(1);
```
";
        let ok_page = compile_document("/m", "m.mdx", ok_mdx);
        assert!(find_unwrapped_rust_code_blocks(&ok_page.blocks).is_empty());

        let nested_bad = "\
:::callout{type=\"note\"}

```rust
fn leaked_in_callout() {}
```

:::

- item

  ```toml
  a = 1
  ```
";
        let bad_page = compile_document("/m", "m.mdx", nested_bad);
        assert_eq!(
            find_unwrapped_rust_code_blocks(&bad_page.blocks),
            vec![
                UnwrappedRustCodeBlock {
                    line: 3,
                    lang: "rust".into()
                },
                UnwrappedRustCodeBlock {
                    line: 11,
                    lang: "toml".into()
                },
            ]
        );
    }

    #[test]
    fn detects_rust_only_frontmatter_badge() {
        let ro = compile_document(
            "/m",
            "m.mdx",
            "---\ntitle: Internal\nbadge: \"Rust-only\"\n---\n",
        );
        assert!(frontmatter_is_rust_only(&ro.frontmatter));

        let ro_lower = compile_document(
            "/m",
            "m.mdx",
            "---\ntitle: Internal\nbadge: \" rust-only \"\n---\n",
        );
        assert!(frontmatter_is_rust_only(&ro_lower.frontmatter));

        let normal = compile_document(
            "/m",
            "m.mdx",
            "---\ntitle: Normal\nbadge: \"New\"\n---\n",
        );
        assert!(!frontmatter_is_rust_only(&normal.frontmatter));
    }

    #[test]
    fn closes_non_rust_langonly_nested_langtabs_and_incomplete_subpage_loopholes() {
        // 1. Non-Rust and mixed <LangOnly> must NOT suppress unwrapped rust/rs/toml fences.
        let non_rust_only = compile_document(
            "/m",
            "m.mdx",
            "<LangOnly lang=\"swift\">\n\n```rust\nfn leak_swift() {}\n```\n\n</LangOnly>\n\n\
             <LangOnly lang=\"rust,swift\">\n\n```toml\n[dependencies]\n```\n\n</LangOnly>\n\n\
             <LangOnly lang=\"swift,kotlin\">\n\n```rs\nfn leak_sk() {}\n```\n\n</LangOnly>\n",
        );
        let leaks = find_unwrapped_rust_code_blocks(&non_rust_only.blocks);
        assert_eq!(leaks.len(), 3, "expected all 3 non-strictly-Rust <LangOnly> fences flagged: {leaks:?}");

        // 2. <LangTabs> hidden inside <LangOnly> must NOT satisfy completeness and MUST be flagged.
        let hidden_tabs = compile_document(
            "/m",
            "m.mdx",
            "<LangOnly lang=\"rust\">\n\n<LangTabs>\n\n```rust\nfn a() {}\n```\n\n```swift\nfunc a() {}\n```\n\n```kotlin\nfun a() {}\n```\n\n```dart\nvoid a() {}\n```\n\n```cpp\nvoid a() {}\n```\n\n```typescript\nfunction a() {}\n```\n\n</LangTabs>\n\n</LangOnly>\n",
        );
        assert_eq!(check_blocks_langtabs_complete(&hidden_tabs.blocks), LangTabsCompleteness::NoLangTabs);
        let hidden_hits = find_incomplete_langtabs(&hidden_tabs.blocks);
        assert_eq!(hidden_hits.len(), 1);
        assert!(hidden_hits[0].inside_lang_only && hidden_hits[0].missing.is_empty());

        // 3. Partial <LangTabs> on any page (even alongside a complete one) is flagged by find_incomplete_langtabs.
        let subpage = compile_document(
            "/m",
            "m.mdx",
            "<LangTabs>\n\n```rust\nfn a() {}\n```\n\n</LangTabs>\n",
        );
        let inc = find_incomplete_langtabs(&subpage.blocks);
        assert_eq!(inc.len(), 1);
        assert!(!inc[0].inside_lang_only);
        assert_eq!(inc[0].missing.len(), 5);

        // 4. Shared allowlist format validator catches duplicates and unsorted entries.
        let errs = validate_langtabs_allowlist_format("# comment\nbeta\nalpha\nbeta\n");
        assert_eq!(errs.len(), 2, "expected unsorted + duplicate errors: {errs:?}");
        assert!(validate_langtabs_allowlist_format("# comment\nalpha\nbeta\n").is_empty());
    }
}
