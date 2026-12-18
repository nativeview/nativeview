//! Shared `<LangTabs>` language-coverage helpers used by `nativeview-docs`,
//! `nativeview-docs-site check`, and `[INV:langtabs-complete]` in `nativeview-arch-invariants`.

use std::collections::BTreeSet;

use crate::api::ApiLanguage;
use crate::ast::{Block, CodeBlock, DirectiveBlock};

/// MDX tag name of `<LangTabs>`.
pub const LANG_TABS_COMPONENT: &str = "LangTabs";

/// Repository-relative path of the shrinking `[INV:langtabs-complete]` allowlist.
pub const LANGTABS_ALLOWLIST_PATH: &str = "docs/langtabs-allowlist.txt";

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
}
