//! Stateful Direct-First [`MdxHybrid`](crate::spec::MdxHybrid) implementation backed by
//! `nativeview-mdx`'s CommonMark/GFM/MDX parser, recursive typed AST, syntax highlighter,
//! incremental streaming parser, and binary trigram search index.

mod convert;

use std::collections::HashMap;

use nativeview_abi::NvModStatus;

use self::convert::{flatten_frontmatter, to_u32, to_wire_block, to_wire_highlight_line};
use crate::ast::TocHeading as NativeTocHeading;
use crate::spec::{
    CompiledDocument, HighlightLine, KeyValue, MdxHybrid, SearchDocInput, SearchHit,
    SearchIndexHandle, StreamOptions, StreamParserHandle, StreamUpdate, TocHeading,
};
use crate::{SearchIndex, StreamingMarkdownParser};

/// Stateful Direct-FFI MDX engine owning [`StreamingMarkdownParser`] and [`SearchIndex`] instances
/// behind opaque [`StreamParserHandle`] and [`SearchIndexHandle`] IDs.
pub struct DirectMdxEngine {
    next_stream_id: u64,
    next_search_id: u64,
    streams: HashMap<u64, StreamingMarkdownParser>,
    searches: HashMap<u64, SearchIndex>,
}

impl Default for DirectMdxEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DirectMdxEngine {
    /// Creates an empty MDX engine with handle IDs starting at `1`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            next_stream_id: 1,
            next_search_id: 1,
            streams: HashMap::new(),
            searches: HashMap::new(),
        }
    }
}

fn build_stream_update(
    parser: &StreamingMarkdownParser,
    delta: &crate::StreamDelta,
) -> StreamUpdate {
    let committed = parser.committed();
    let start = delta.committed_range.start.min(committed.len());
    let end = delta.committed_range.end.min(committed.len());
    StreamUpdate {
        committed_start: to_u32(start),
        committed_end: to_u32(end),
        committed_invalidated: delta.committed_invalidated,
        tail_changed: delta.tail_changed,
        new_committed: committed[start..end].iter().map(to_wire_block).collect(),
        tail: parser.tail().iter().map(to_wire_block).collect(),
        finished: parser.is_finished(),
    }
}

impl MdxHybrid for DirectMdxEngine {
    fn compile_document(
        &mut self,
        route: &str,
        source_path: &str,
        source: &str,
    ) -> CompiledDocument {
        let page = crate::compile_document(route, source_path, source);
        CompiledDocument {
            route: page.route,
            source_path: page.source_path,
            title: page.title,
            description: page.description,
            frontmatter: flatten_frontmatter(&page.frontmatter),
            toc: page
                .toc
                .iter()
                .map(|h: &NativeTocHeading| TocHeading {
                    level: h.level,
                    id: h.id.clone(),
                    text: h.text.clone(),
                    line: to_u32(h.line),
                })
                .collect(),
            blocks: page.blocks.iter().map(to_wire_block).collect(),
            plain_text: page.plain_text,
        }
    }

    fn parse_frontmatter(&mut self, source: &str) -> Vec<KeyValue> {
        let (fm, _, _) = crate::parse_frontmatter(source);
        flatten_frontmatter(&fm)
    }

    fn highlight_code(&mut self, language: &str, code: &str) -> Vec<HighlightLine> {
        let lang = if language.trim().is_empty() {
            None
        } else {
            Some(language)
        };
        crate::highlight_code(lang, code, &[])
            .iter()
            .map(to_wire_highlight_line)
            .collect()
    }

    fn is_safe_url(&mut self, url: &str) -> bool {
        crate::is_safe_url(url)
    }

    fn slugify(&mut self, text: &str) -> String {
        crate::slugify(text)
    }

    fn stream_create(&mut self, options: StreamOptions) -> StreamParserHandle {
        let parser = StreamingMarkdownParser::with_options(crate::StreamOptions {
            close_unclosed_inlines: options.close_unclosed_inlines,
            highlight_streaming_code: options.highlight_streaming_code,
        });
        let id = self.next_stream_id;
        self.next_stream_id = self.next_stream_id.checked_add(1).unwrap_or(1);
        if self.next_stream_id == 0 {
            self.next_stream_id = 1;
        }
        self.streams.insert(id, parser);
        StreamParserHandle(id)
    }

    fn stream_push_chunk(
        &mut self,
        handle: StreamParserHandle,
        chunk: &str,
    ) -> Result<StreamUpdate, NvModStatus> {
        let parser = self
            .streams
            .get_mut(&handle.raw())
            .ok_or(NvModStatus::NullHandle)?;
        let delta = parser.push_chunk(chunk);
        Ok(build_stream_update(parser, &delta))
    }

    fn stream_finish(&mut self, handle: StreamParserHandle) -> Result<StreamUpdate, NvModStatus> {
        let parser = self
            .streams
            .get_mut(&handle.raw())
            .ok_or(NvModStatus::NullHandle)?;
        let delta = parser.finish();
        Ok(build_stream_update(parser, &delta))
    }

    fn stream_destroy(&mut self, handle: StreamParserHandle) -> Result<(), NvModStatus> {
        if self.streams.remove(&handle.raw()).is_some() {
            Ok(())
        } else {
            Err(NvModStatus::NullHandle)
        }
    }

    fn live_stream_count(&mut self) -> u32 {
        to_u32(self.streams.len())
    }

    fn search_build(&mut self, docs: Vec<SearchDocInput>) -> Result<SearchIndexHandle, NvModStatus> {
        let pages: Vec<crate::CompiledPage> = docs
            .iter()
            .map(|d| crate::compile_document(&d.route, &d.source_path, &d.source))
            .collect();
        let index = SearchIndex::build(&pages);
        let id = self.next_search_id;
        self.next_search_id = self.next_search_id.checked_add(1).unwrap_or(1);
        if self.next_search_id == 0 {
            self.next_search_id = 1;
        }
        self.searches.insert(id, index);
        Ok(SearchIndexHandle(id))
    }

    fn search_encode(&mut self, handle: SearchIndexHandle) -> Result<Vec<u8>, NvModStatus> {
        let index = self
            .searches
            .get(&handle.raw())
            .ok_or(NvModStatus::NullHandle)?;
        index.encode().map_err(|_| NvModStatus::Codec)
    }

    fn search_decode(&mut self, bytes: &[u8]) -> Result<SearchIndexHandle, NvModStatus> {
        let index = SearchIndex::decode(bytes).map_err(|_| NvModStatus::Codec)?;
        let id = self.next_search_id;
        self.next_search_id = self.next_search_id.checked_add(1).unwrap_or(1);
        if self.next_search_id == 0 {
            self.next_search_id = 1;
        }
        self.searches.insert(id, index);
        Ok(SearchIndexHandle(id))
    }

    fn search_query(
        &mut self,
        handle: SearchIndexHandle,
        text: &str,
        limit: u32,
    ) -> Result<Vec<SearchHit>, NvModStatus> {
        let index = self
            .searches
            .get(&handle.raw())
            .ok_or(NvModStatus::NullHandle)?;
        Ok(index
            .query(text, limit as usize)
            .into_iter()
            .map(|h| SearchHit {
                route: h.route,
                title: h.title,
                section: h.section,
                anchor: h.anchor,
                excerpt: h.excerpt,
                score: h.score,
            })
            .collect())
    }

    fn search_destroy(&mut self, handle: SearchIndexHandle) -> Result<(), NvModStatus> {
        if self.searches.remove(&handle.raw()).is_some() {
            Ok(())
        } else {
            Err(NvModStatus::NullHandle)
        }
    }

    fn live_search_count(&mut self) -> u32 {
        to_u32(self.searches.len())
    }
}
