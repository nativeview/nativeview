//! Fills stored analysis while the site is built.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::codec::{encode_docs, encode_highlight};
use super::{StoredCodeRefs, StoredCrate, StoredSpan, StoredTarget, for_each_api_text, snippet_key};
use crate::api::code_refs::{CodeRef, CodeRefTarget, highlighted_source};
use crate::api::scope::for_each_code;
use crate::api::{ApiIndex, ApiLanguage, ApiScope, ResolvedApiLink};
use crate::ast::CompiledPage;
use crate::highlight::highlight_code;
use crate::page_codec::PageCodecError;

/// Collects links, storing each distinct target once.
#[derive(Default)]
struct Collector {
    refs: StoredCodeRefs,
    ids: BTreeMap<StoredTarget, u32>,
}

impl Collector {
    fn target(&mut self, target: StoredTarget) -> u32 {
        if let Some(&id) = self.ids.get(&target) {
            return id;
        }
        let id = self.refs.targets.len() as u32;
        self.refs.targets.push(target.clone());
        self.ids.insert(target, id);
        id
    }

    fn api_target(&mut self, link: ResolvedApiLink<'_>) -> u32 {
        self.target(StoredTarget::Api(link.item.language, link.route, link.anchor))
    }

    fn snippet(&mut self, language: ApiLanguage, source: &str, refs: Vec<CodeRef<'_>>) {
        if refs.is_empty() {
            return;
        }
        let spans = refs
            .into_iter()
            .map(|r| StoredSpan {
                start: r.range.start as u32,
                end: r.range.end as u32,
                target: match r.target {
                    CodeRefTarget::Api(link) => self.api_target(link),
                    CodeRefTarget::Crate(krate) => {
                        self.target(StoredTarget::Crate(krate.name.clone()))
                    }
                    CodeRefTarget::Std(url) => self.target(StoredTarget::Std(url.to_owned())),
                },
            })
            .collect();
        self.refs
            .snippets
            .insert(snippet_key(language.as_str(), source), spans);
    }
}

impl ApiIndex {
    /// Links of every code block of `page` in every SDK language, plus each inline code span the
    /// browser would resolve differently without the analyzer.
    #[must_use]
    pub fn stored_page_refs(&self, page: &CompiledPage) -> StoredCodeRefs {
        let mut out = Collector::default();
        for language in ApiLanguage::ALL {
            let scope = self.scope_for_page_in(&page.route, &page.blocks, language);
            let no_refs = |_: &str, _: &ApiScope| Vec::new();
            let browser_scope =
                self.scope_for_page_with(&page.route, &page.blocks, language, &no_refs);
            for_each_code(&page.blocks, language, &mut |code, is_block| {
                if is_block {
                    out.snippet(language, code, self.resolve_code_refs(code, &scope));
                    return;
                }
                let link = self.resolve_inline_code(code, &scope);
                let browser = self.resolve_inline_code_with(code, &browser_scope, &no_refs);
                if link != browser {
                    let target = link.map(|link| out.api_target(link));
                    out.refs
                        .inline
                        .insert(snippet_key(language.as_str(), code), target);
                }
            });
        }
        out.refs
    }

    /// Stores in `shard` (one of [`Self::crate_shard_in`]) what its API pages show from the
    /// highlighter, the analyzer, and the Markdown parser, resolved against this full index.
    pub fn store_shard_analysis(&self, shard: &mut ApiIndex) -> Result<(), PageCodecError> {
        for (crate_idx, krate) in shard.crates.iter().enumerate() {
            let mut out = Collector::default();
            let mut stored = StoredCrate::default();
            let (mut signatures, mut docs) = (Vec::new(), Vec::new());
            for_each_api_text(
                krate,
                shard
                    .items
                    .iter()
                    .filter(|it| usize::from(it.crate_idx) == crate_idx),
                &mut |language, text| signatures.push((language, text.to_owned())),
                &mut |route, text| docs.push((route.to_owned(), text.to_owned())),
            );
            for (language, signature) in &signatures {
                let key = snippet_key(language.as_str(), signature);
                if stored.highlights.contains_key(&key) {
                    continue;
                }
                let highlighted = highlight_code(Some(language.highlight_tag()), signature, &[]);
                stored
                    .highlights
                    .insert(key, encode_highlight(&highlighted)?);
                let scope = ApiScope::for_crate_in(Some(&krate.name), *language);
                // The UI links the highlighted text, which has no `\r`.
                let source = highlighted_source(&highlighted, signature);
                out.snippet(*language, &source, self.resolve_code_refs(&source, &scope));
            }
            for (route, text) in &docs {
                if text.trim().is_empty() {
                    continue;
                }
                let page = self.compile_docs(route, text);
                for language in ApiLanguage::ALL {
                    let scope = ApiScope::for_crate_in(Some(&krate.name), language);
                    for_each_code(&page.blocks, language, &mut |code, is_block| {
                        let code = if is_block { code } else { code.trim() };
                        if is_block || self.inline_needs_code_refs(code, &scope) {
                            out.snippet(language, code, self.resolve_code_refs(code, &scope));
                        }
                    });
                }
                stored
                    .docs
                    .insert(snippet_key(route, text), encode_docs(&page)?);
            }
            stored.refs = out.refs;
            shard
                .stored
                .insert(krate.name.clone(), vec![Arc::new(stored)]);
        }
        Ok(())
    }
}
