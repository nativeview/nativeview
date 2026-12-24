//! Doc comments of API items compiled to page blocks.

use crate::api::ApiIndex;
use crate::ast::CompiledPage;

/// Convert rustdoc shortcut intra-doc links (``[`Item::method`]``) into plain inline code spans
/// (`` `Item::method` ``) so `nativeview-mdx` renders them without literal `[` / `]` brackets and
/// our inline auto-linker links them directly to embedded `/docs/api/...` pages.
#[cfg(feature = "compile")]
fn normalize_rustdoc_markdown(docs: &str) -> String {
    let mut out = String::with_capacity(docs.len());
    let mut in_fence = false;
    for (idx, line) in docs.lines().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            out.push_str(line);
            continue;
        }
        if in_fence {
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
