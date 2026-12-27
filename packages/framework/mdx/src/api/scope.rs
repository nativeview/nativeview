//! [`ApiScope`]: the resolution context of a docs page (its crate and the API types it works
//! with), which disambiguates unqualified names like `take_photo` the way a reader would.

use std::collections::HashMap;

use crate::api::code_refs::{CodeRef, highlighted_source};
use crate::api::resolve::is_test_double;
use crate::api::{ApiIndex, ApiItemKind, ApiLanguage};
use crate::ast::{Block, ComponentNode, DirectiveBlock, Inline};

/// Resolution context for API references on one page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApiScope {
    /// Cargo package name resolved first for unqualified names (e.g. `"nativeview-camera"`).
    pub preferred_crate: Option<String>,
    /// SDK language to resolve API items, syntax, and stdlib links in.
    pub language: ApiLanguage,
    /// Indices into [`ApiIndex::items`] of the types (structs, classes, enums, traits, interfaces)
    /// in scope, most referenced first: the owners searched for unqualified members.
    pub types: Vec<usize>,
}

impl ApiScope {
    /// Scope preferring `crate_name` in Rust with no types in scope.
    #[must_use]
    pub fn for_crate(crate_name: Option<&str>) -> Self {
        Self::for_crate_in(crate_name, ApiLanguage::Rust)
    }

    /// Scope preferring `crate_name` in `language` with no types in scope.
    #[must_use]
    pub fn for_crate_in(crate_name: Option<&str>, language: ApiLanguage) -> Self {
        Self {
            preferred_crate: crate_name.map(str::to_owned),
            language,
            types: Vec::new(),
        }
    }

    /// Returns a copy of this scope targeting `language`.
    #[must_use]
    pub fn with_language(mut self, language: ApiLanguage) -> Self {
        self.language = language;
        self
    }
}

impl ApiIndex {
    /// Scope of the page at `content_route` in Rust: its crate only (see
    /// [`Self::preferred_crate_for_route`]).
    #[must_use]
    pub fn scope_for_route(&self, content_route: &str) -> ApiScope {
        self.scope_for_route_in(content_route, ApiLanguage::Rust)
    }

    /// Scope of the page at `content_route` in `language`: its crate only.
    #[must_use]
    pub fn scope_for_route_in(&self, content_route: &str, language: ApiLanguage) -> ApiScope {
        ApiScope::for_crate_in(self.preferred_crate_for_route(content_route), language)
    }

    /// Scope of a page in Rust: its crate plus every type its inline code and Rust code blocks
    /// reference, ordered by reference count (ties by first reference), test doubles
    /// (`MemoryCameraBackend`, `Mock*`) after production types.
    #[must_use]
    pub fn scope_for_page(&self, content_route: &str, blocks: &[Block]) -> ApiScope {
        self.scope_for_page_in(content_route, blocks, ApiLanguage::Rust)
    }

    /// Scope of a page in `language`: its crate plus every struct, class, enum, trait, and
    /// interface its inline code and `language` code blocks reference, ordered by reference count
    /// (ties by first reference), test doubles after production types.
    #[must_use]
    pub fn scope_for_page_in(
        &self,
        content_route: &str,
        blocks: &[Block],
        language: ApiLanguage,
    ) -> ApiScope {
        self.scope_for_page_with(content_route, blocks, language, &|code, scope| {
            self.resolve_code_refs(code, scope)
        })
    }

    /// [`Self::scope_for_page_in`] with `code_refs` analyzing code.
    pub(crate) fn scope_for_page_with<'a>(
        &'a self,
        content_route: &str,
        blocks: &[Block],
        language: ApiLanguage,
        code_refs: &dyn Fn(&str, &ApiScope) -> Vec<CodeRef<'a>>,
    ) -> ApiScope {
        let mut scope = self.scope_for_route_in(content_route, language);
        scope.types = self
            .referenced_items_with(blocks, &scope, code_refs)
            .into_iter()
            .filter(|&idx| {
                matches!(
                    self.items[idx].kind,
                    ApiItemKind::Struct
                        | ApiItemKind::Class
                        | ApiItemKind::Enum
                        | ApiItemKind::Trait
                        | ApiItemKind::Interface
                )
            })
            .collect();
        scope
            .types
            .sort_by_key(|&idx| is_test_double(&self.items[idx].name));
        scope
    }

    /// Indices into [`Self::items`] of every item (or member owner) that the inline code and
    /// `scope.language` code blocks of `blocks` reference, most referenced first (ties by first
    /// reference).
    #[must_use]
    pub fn referenced_items(&self, blocks: &[Block], scope: &ApiScope) -> Vec<usize> {
        self.referenced_items_with(blocks, scope, &|code, scope| {
            self.resolve_code_refs(code, scope)
        })
    }

    fn referenced_items_with<'a>(
        &'a self,
        blocks: &[Block],
        scope: &ApiScope,
        code_refs: &dyn Fn(&str, &ApiScope) -> Vec<CodeRef<'a>>,
    ) -> Vec<usize> {
        if self.is_empty() {
            return Vec::new();
        }
        let mut counts: HashMap<usize, (usize, usize)> = HashMap::new();
        let mut order = 0usize;
        let mut count = |idx: usize| {
            counts.entry(idx).or_insert((0, order)).0 += 1;
            order += 1;
        };
        for_each_code(blocks, scope.language, &mut |code, is_block| {
            if is_block {
                for r in code_refs(code, scope) {
                    if let Some(link) = r.target.into_api() {
                        count(link.item_idx);
                    }
                }
            } else if let Some(link) = self.resolve_inline_code_with(code, scope, code_refs) {
                count(link.item_idx);
            }
        });
        let mut ranked: Vec<(usize, (usize, usize))> = counts.into_iter().collect();
        ranked.sort_by_key(|&(_, (n, first))| (std::cmp::Reverse(n), first));
        ranked.into_iter().map(|(idx, _)| idx).collect()
    }
}

/// Calls `f(code, is_code_block)` for every inline code span and `language` code block in `blocks`.
pub(crate) fn for_each_code(
    blocks: &[Block],
    language: ApiLanguage,
    f: &mut dyn FnMut(&str, bool),
) {
    for block in blocks {
        match block {
            Block::Heading { content, .. } | Block::Paragraph { content, .. } => {
                inlines(content, language, f)
            }
            Block::List { items, .. } => items
                .iter()
                .for_each(|i| for_each_code(&i.blocks, language, f)),
            Block::Table { headers, rows, .. } => headers
                .iter()
                .chain(rows.iter().flatten())
                .for_each(|cell| inlines(cell, language, f)),
            Block::Blockquote { blocks, .. } => for_each_code(blocks, language, f),
            Block::CodeBlock(code) => {
                if code.lang.as_deref().and_then(ApiLanguage::parse) == Some(language) {
                    // Same text the code block view links: highlighting drops `\r`.
                    if code.highlighted.is_empty() {
                        f(&code.code, true);
                    } else {
                        f(&highlighted_source(&code.highlighted, &code.code), true);
                    }
                }
            }
            Block::Directive(dir) => match dir {
                DirectiveBlock::Callout { blocks, .. }
                | DirectiveBlock::Demo { blocks, .. }
                | DirectiveBlock::Custom { blocks, .. } => for_each_code(blocks, language, f),
                DirectiveBlock::Tabs { items, .. } => items
                    .iter()
                    .for_each(|i| for_each_code(&i.blocks, language, f)),
                DirectiveBlock::Steps { items, .. } => items
                    .iter()
                    .for_each(|i| for_each_code(&i.blocks, language, f)),
                DirectiveBlock::Cards { items, .. } => items
                    .iter()
                    .for_each(|i| for_each_code(&i.blocks, language, f)),
            },
            Block::Component(comp) => component(comp, language, f),
            Block::Details {
                summary, blocks, ..
            } => {
                inlines(summary, language, f);
                for_each_code(blocks, language, f);
            }
            Block::Math { .. } | Block::ThematicBreak { .. } => {}
        }
    }
}

fn component(comp: &ComponentNode, language: ApiLanguage, f: &mut dyn FnMut(&str, bool)) {
    for_each_code(&comp.children, language, f);
}

fn inlines(content: &[Inline], language: ApiLanguage, f: &mut dyn FnMut(&str, bool)) {
    for inline in content {
        match inline {
            Inline::Code(code) => f(code, false),
            Inline::Strong(c)
            | Inline::Emphasis(c)
            | Inline::Strikethrough(c)
            | Inline::Underline(c)
            | Inline::Highlight(c)
            | Inline::Kbd(c)
            | Inline::Subscript(c)
            | Inline::Superscript(c) => {
                inlines(c, language, f)
            }
            Inline::Link { text, .. } => inlines(text, language, f),
            Inline::InlineComponent(comp) => component(comp, language, f),
            Inline::Text(_)
            | Inline::Math(_)
            | Inline::Image { .. }
            | Inline::Autolink { .. }
            | Inline::HardBreak => {}
        }
    }
}
