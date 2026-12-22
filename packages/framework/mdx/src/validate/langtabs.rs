//! Shared `<LangTabs>` language-coverage helpers used by `nativeview-docs`,
//! `nativeview-docs-site check`, and `[INV:langtabs-complete]` in `nativeview-arch-invariants`.

use std::collections::BTreeSet;

use crate::api::ApiLanguage;
use crate::ast::{Block, CodeBlock, DirectiveBlock, Frontmatter};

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

/// Recursively walks `blocks` and returns every Rust (`rust`, `rs`) or TOML (`toml`) fenced
/// code block that is not enclosed by `<LangTabs>` or `<LangOnly>`.
#[must_use]
pub fn find_unwrapped_rust_code_blocks(blocks: &[Block]) -> Vec<UnwrappedRustCodeBlock> {
    let mut out = Vec::new();
    walk_blocks_for_unwrapped_rust(blocks, &mut out);
    out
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
                if comp.name == LANG_TABS_COMPONENT || comp.name == LANG_ONLY_COMPONENT {
                    continue;
                }
                walk_blocks_for_unwrapped_rust(&comp.children, out);
            }
            Block::Directive(DirectiveBlock::Callout { blocks, .. })
            | Block::Directive(DirectiveBlock::Demo { blocks, .. })
            | Block::Directive(DirectiveBlock::Custom { blocks, .. })
            | Block::Blockquote { blocks, .. } => {
                walk_blocks_for_unwrapped_rust(blocks, out);
            }
            Block::Directive(DirectiveBlock::Tabs { items, .. }) => {
                for item in items {
                    walk_blocks_for_unwrapped_rust(&item.blocks, out);
                }
            }
            Block::Directive(DirectiveBlock::Steps { items, .. }) => {
                for item in items {
                    walk_blocks_for_unwrapped_rust(&item.blocks, out);
                }
            }
            Block::Directive(DirectiveBlock::Cards { items, .. }) => {
                for item in items {
                    walk_blocks_for_unwrapped_rust(&item.blocks, out);
                }
            }
            Block::List { items, .. } => {
                for item in items {
                    walk_blocks_for_unwrapped_rust(&item.blocks, out);
                }
            }
            Block::Heading { .. }
            | Block::Paragraph { .. }
            | Block::Table { .. }
            | Block::Math { .. }
            | Block::ThematicBreak { .. } => {}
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

/// Checks whether any `<LangTabs>` block in `blocks` covers all 6 [`ApiLanguage::ALL`] languages.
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
                if comp.name == LANG_TABS_COMPONENT {
                    let mut present = BTreeSet::new();
                    for child in &comp.children {
                        if let Block::CodeBlock(cb) = child
                            && let Some(lang) = code_block_sdk_language(cb)
                        {
                            present.insert(lang);
                        }
                    }
                    let missing: Vec<ApiLanguage> = ApiLanguage::ALL
                        .into_iter()
                        .filter(|lang| !present.contains(lang))
                        .collect();
                    let is_better = best_missing
                        .as_ref()
                        .is_none_or(|prev| missing.len() < prev.len());
                    if is_better {
                        *best_missing = Some(missing);
                    }
                }
                walk_blocks_for_langtabs(&comp.children, best_missing);
            }
            Block::Directive(DirectiveBlock::Callout { blocks, .. })
            | Block::Directive(DirectiveBlock::Demo { blocks, .. })
            | Block::Directive(DirectiveBlock::Custom { blocks, .. })
            | Block::Blockquote { blocks, .. } => {
                walk_blocks_for_langtabs(blocks, best_missing);
            }
            Block::Directive(DirectiveBlock::Tabs { items, .. }) => {
                for item in items {
                    walk_blocks_for_langtabs(&item.blocks, best_missing);
                }
            }
            Block::Directive(DirectiveBlock::Steps { items, .. }) => {
                for item in items {
                    walk_blocks_for_langtabs(&item.blocks, best_missing);
                }
            }
            Block::Directive(DirectiveBlock::Cards { items, .. }) => {
                for item in items {
                    walk_blocks_for_langtabs(&item.blocks, best_missing);
                }
            }
            Block::List { items, .. } => {
                for item in items {
                    walk_blocks_for_langtabs(&item.blocks, best_missing);
                }
            }
            Block::Heading { .. }
            | Block::Paragraph { .. }
            | Block::Table { .. }
            | Block::CodeBlock(_)
            | Block::Math { .. }
            | Block::ThematicBreak { .. } => {}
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
}
