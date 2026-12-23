//! [`ApiScope`]: the resolution context of a docs page (its crate and the API types it works
//! with), which disambiguates unqualified names like `take_photo` the way a reader would.

use std::collections::HashMap;

use crate::api::resolve::is_test_double;
use crate::api::{ApiIndex, ApiItemKind};
use crate::ast::{Block, ComponentNode, DirectiveBlock, Inline};

/// Resolution context for API references on one page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApiScope {
    /// Cargo package name resolved first for unqualified names (e.g. `"nativeview-camera"`).
    pub preferred_crate: Option<String>,
    /// Indices into [`ApiIndex::items`] of the types (structs, enums, traits) in scope, most
    /// referenced first: the owners searched for unqualified members.
    pub types: Vec<usize>,
}

impl ApiScope {
    /// Scope preferring `crate_name` with no types in scope.
    #[must_use]
    pub fn for_crate(crate_name: Option<&str>) -> Self {
        Self {
            preferred_crate: crate_name.map(str::to_owned),
            types: Vec::new(),
        }
    }
}

impl ApiIndex {
    /// Scope of the page at `content_route`: its crate only (see [`Self::preferred_crate_for_route`]).
    #[must_use]
    pub fn scope_for_route(&self, content_route: &str) -> ApiScope {
        ApiScope::for_crate(self.preferred_crate_for_route(content_route))
    }

    /// Scope of a page: its crate plus every struct, enum, and trait its inline code and Rust code
    /// blocks reference, ordered by reference count (ties by first reference), test doubles
    /// (`MemoryCameraBackend`, `Mock*`) after production types.
    #[must_use]
    pub fn scope_for_page(&self, content_route: &str, blocks: &[Block]) -> ApiScope {
        let mut scope = self.scope_for_route(content_route);
        scope.types = self
            .referenced_items(blocks, &scope)
            .into_iter()
            .filter(|&idx| {
                matches!(
                    self.items[idx].kind,
                    ApiItemKind::Struct | ApiItemKind::Enum | ApiItemKind::Trait
                )
            })
            .collect();
        scope
            .types
            .sort_by_key(|&idx| is_test_double(&self.items[idx].name));
        scope
    }

    /// Indices into [`Self::items`] of every item (or member owner) that the inline code and
    /// Rust code blocks of `blocks` reference, most referenced first (ties by first reference).
    #[must_use]
    pub fn referenced_items(&self, blocks: &[Block], scope: &ApiScope) -> Vec<usize> {
        if self.is_empty() {
            return Vec::new();
        }
        let mut counts: HashMap<usize, (usize, usize)> = HashMap::new();
        let mut order = 0usize;
        let mut count = |idx: usize| {
            counts.entry(idx).or_insert((0, order)).0 += 1;
            order += 1;
        };
        for_each_code(blocks, &mut |code, is_block| {
            if is_block {
                #[cfg(feature = "compile")]
                for r in self.resolve_code_refs(code, scope) {
                    if let Some(link) = r.target.into_api() {
                        count(link.item_idx);
                    }
                }
            } else if let Some(link) = self.resolve_inline_code(code, scope) {
                count(link.item_idx);
            }
        });
        let mut ranked: Vec<(usize, (usize, usize))> = counts.into_iter().collect();
        ranked.sort_by_key(|&(_, (n, first))| (std::cmp::Reverse(n), first));
        ranked.into_iter().map(|(idx, _)| idx).collect()
    }
}

/// Calls `f(code, is_rust_block)` for every inline code span and Rust code block in `blocks`.
fn for_each_code(blocks: &[Block], f: &mut dyn FnMut(&str, bool)) {
    for block in blocks {
        match block {
            Block::Heading { content, .. } | Block::Paragraph { content, .. } => {
                inlines(content, f)
            }
            Block::List { items, .. } => items.iter().for_each(|i| for_each_code(&i.blocks, f)),
            Block::Table { headers, rows, .. } => headers
                .iter()
                .chain(rows.iter().flatten())
                .for_each(|cell| inlines(cell, f)),
            Block::Blockquote { blocks, .. } => for_each_code(blocks, f),
            Block::CodeBlock(code) => {
                if matches!(code.lang.as_deref(), Some("rust" | "rs")) {
                    f(&code.code, true);
                }
            }
            Block::Directive(dir) => match dir {
                DirectiveBlock::Callout { blocks, .. }
                | DirectiveBlock::Demo { blocks, .. }
                | DirectiveBlock::Custom { blocks, .. } => for_each_code(blocks, f),
                DirectiveBlock::Tabs { items, .. } => {
                    items.iter().for_each(|i| for_each_code(&i.blocks, f))
                }
                DirectiveBlock::Steps { items, .. } => {
                    items.iter().for_each(|i| for_each_code(&i.blocks, f))
                }
                DirectiveBlock::Cards { items, .. } => {
                    items.iter().for_each(|i| for_each_code(&i.blocks, f))
                }
            },
            Block::Component(comp) => component(comp, f),
            Block::Math { .. } | Block::ThematicBreak { .. } => {}
        }
    }
}

fn component(comp: &ComponentNode, f: &mut dyn FnMut(&str, bool)) {
    for_each_code(&comp.children, f);
}

fn inlines(content: &[Inline], f: &mut dyn FnMut(&str, bool)) {
    for inline in content {
        match inline {
            Inline::Code(code) => f(code, false),
            Inline::Strong(c) | Inline::Emphasis(c) | Inline::Strikethrough(c) => inlines(c, f),
            Inline::Link { text, .. } => inlines(text, f),
            Inline::InlineComponent(comp) => component(comp, f),
            Inline::Text(_)
            | Inline::Math(_)
            | Inline::Image { .. }
            | Inline::Autolink { .. }
            | Inline::HardBreak => {}
        }
    }
}
