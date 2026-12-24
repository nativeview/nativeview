//! Incremental streaming Markdown / MDX parser for real-time AI/LLM output.
//!
//! [`StreamingMarkdownParser`] maintains an immutable prefix of finalized top-level [`Block`]s
//! (`committed()`) and parses only the in-progress trailing slice (`tail()`) as chunks arrive.
//! Completed blocks are never re-parsed unless a forward-referencing link definition
//! (`[ref]: url`) arrives later and an earlier committed block contained `[`.
//!
//! Calling [`StreamingMarkdownParser::finish`] flushes the active tail into `committed()` and
//! guarantees output identical to [`crate::parser::parse_markdown_body`] on the full source.

mod boundary;
mod preview;
#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::collections::hash_map::Entry;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use crate::ast::{Block, Frontmatter, LiveBlock, SlugGenerator, TocHeading};
use crate::highlight::{CodeHighlighter, IncrementalHighlighter};
use crate::inline::LinkDefMap;
use crate::parser::{
    collect_blocks_plain_text, collect_link_defs, rehighlight_blocks, ParseCtx, ParsedBody,
};

use self::boundary::find_safe_commit_byte_len;
use self::preview::close_unclosed_inline_preview;

/// Configuration controlling live tail preview behavior during active streaming.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamOptions {
    /// When `true` (default), unclosed inline delimiters (`` ` ``, `$`, `$$`, `**`, `*`, `~~`) in
    /// the active non-code tail are speculatively closed for smooth rendering before `finish()`.
    pub close_unclosed_inlines: bool,
    /// When `true` (default), in-progress fenced code blocks in the active tail are syntax
    /// highlighted on every chunk. Set to `false` to defer `limn-hl` highlighting until each fence
    /// closes and commits.
    pub highlight_streaming_code: bool,
}

impl Default for StreamOptions {
    fn default() -> Self {
        Self {
            close_unclosed_inlines: true,
            highlight_streaming_code: true,
        }
    }
}

/// Summary returned by [`StreamingMarkdownParser::push_chunk`] and
/// [`StreamingMarkdownParser::finish`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamDelta {
    /// Index range inside [`StreamingMarkdownParser::committed`] newly appended by this call.
    pub committed_range: Range<usize>,
    /// `true` if a newly arrived link reference definition forced committed blocks to re-resolve.
    /// Consumers should replace their committed view list when `true` (rare: only on late
    /// `[label]: url` definitions referenced by earlier blocks).
    pub committed_invalidated: bool,
    /// `true` if [`StreamingMarkdownParser::tail`] changed during this call.
    pub tail_changed: bool,
}

/// Incremental CommonMark + GFM + MDX streaming parser with `O(tail)` per-chunk updates.
#[derive(Clone)]
pub struct StreamingMarkdownParser {
    options: StreamOptions,
    highlighter: Option<Arc<dyn CodeHighlighter>>,
    fm: Frontmatter,
    route_prefix: String,
    raw: String,
    committed_byte_offset: usize,
    committed_line_base: usize,
    committed: Vec<Block>,
    committed_toc: Vec<TocHeading>,
    committed_live_blocks: Vec<LiveBlock>,
    slugs: SlugGenerator,
    link_defs: LinkDefMap,
    has_committed_brackets: bool,
    tail: Vec<Block>,
    tail_toc: Vec<TocHeading>,
    tail_live_blocks: Vec<LiveBlock>,
    tail_highlighter: IncrementalHighlighter,
    tail_code_line: Option<usize>,
    finished: bool,
}

impl fmt::Debug for StreamingMarkdownParser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamingMarkdownParser")
            .field("options", &self.options)
            .field(
                "highlighter",
                &self.highlighter.as_ref().map(|_| "<CodeHighlighter>"),
            )
            .field("committed_len", &self.committed.len())
            .field("tail_len", &self.tail.len())
            .field("finished", &self.finished)
            .finish()
    }
}

impl Default for StreamingMarkdownParser {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamingMarkdownParser {
    /// Creates a streaming parser with default [`StreamOptions`] and empty frontmatter.
    #[must_use]
    pub fn new() -> Self {
        Self::with_options(StreamOptions::default())
    }

    /// Creates a streaming parser with explicit [`StreamOptions`].
    #[must_use]
    pub fn with_options(options: StreamOptions) -> Self {
        Self::with_frontmatter(Frontmatter::default(), "", options)
    }

    /// Creates a streaming parser bound to `fm` and `route_prefix` (for `{frontmatter.*}` and
    /// `live` code block IDs).
    #[must_use]
    pub fn with_frontmatter(
        fm: Frontmatter,
        route_prefix: impl Into<String>,
        options: StreamOptions,
    ) -> Self {
        Self {
            options,
            highlighter: None,
            fm,
            route_prefix: route_prefix.into(),
            raw: String::new(),
            committed_byte_offset: 0,
            committed_line_base: 1,
            committed: Vec::new(),
            committed_toc: Vec::new(),
            committed_live_blocks: Vec::new(),
            slugs: SlugGenerator::default(),
            link_defs: LinkDefMap::new(),
            has_committed_brackets: false,
            tail: Vec::new(),
            tail_toc: Vec::new(),
            tail_live_blocks: Vec::new(),
            tail_highlighter: IncrementalHighlighter::new(),
            tail_code_line: None,
            finished: false,
        }
    }

    /// Attaches a pluggable [`CodeHighlighter`] used while committing and previewing code blocks.
    #[must_use]
    pub fn with_code_highlighter(mut self, highlighter: impl CodeHighlighter + 'static) -> Self {
        self.highlighter = Some(Arc::new(highlighter));
        self
    }

    /// Attaches a shared [`CodeHighlighter`] used while committing and previewing code blocks.
    #[must_use]
    pub fn with_shared_code_highlighter(mut self, highlighter: Arc<dyn CodeHighlighter>) -> Self {
        self.highlighter = Some(highlighter);
        self
    }

    /// Replaces the parser's [`CodeHighlighter`], re-highlighting any already-parsed committed and
    /// tail code blocks once in place when the highlighter changes. Returns `true` if `committed`
    /// is non-empty or at least one tail code block was re-highlighted.
    pub fn set_code_highlighter(&mut self, highlighter: Option<Arc<dyn CodeHighlighter>>) -> bool {
        let same = match (&self.highlighter, &highlighter) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return false;
        }
        self.highlighter = highlighter;
        self.tail_highlighter.reset();
        self.tail_code_line = None;
        let committed_updated = if !self.committed.is_empty() {
            let _ = rehighlight_blocks(&mut self.committed, self.highlighter.as_deref());
            true
        } else {
            false
        };
        let tail_updated = if !self.tail.is_empty() && self.options.highlight_streaming_code {
            rehighlight_blocks(&mut self.tail, self.highlighter.as_deref())
        } else {
            false
        };
        committed_updated || tail_updated
    }

    /// Returns the configured [`CodeHighlighter`], if any.
    #[must_use]
    pub fn code_highlighter(&self) -> Option<Arc<dyn CodeHighlighter>> {
        self.highlighter.clone()
    }

    /// Returns the configured [`StreamOptions`].
    #[must_use]
    pub const fn options(&self) -> StreamOptions {
        self.options
    }

    /// Clears document state while retaining allocated buffers for reuse across streamed messages.
    pub fn reset(&mut self) {
        self.raw.clear();
        self.committed_byte_offset = 0;
        self.committed_line_base = 1;
        self.committed.clear();
        self.committed_toc.clear();
        self.committed_live_blocks.clear();
        self.slugs = SlugGenerator::default();
        self.link_defs.clear();
        self.has_committed_brackets = false;
        self.tail.clear();
        self.tail_toc.clear();
        self.tail_live_blocks.clear();
        self.tail_highlighter.reset();
        self.tail_code_line = None;
        self.finished = false;
    }

    /// Appends one UTF-8 chunk, committing any unambiguously finalized top-level blocks and
    /// re-parsing only the active tail.
    pub fn push_chunk(&mut self, chunk: &str) -> StreamDelta {
        if chunk.is_empty() {
            return StreamDelta {
                committed_range: self.committed.len()..self.committed.len(),
                committed_invalidated: false,
                tail_changed: false,
            };
        }
        self.finished = false;
        self.raw.push_str(chunk);

        let prev_committed = self.committed.len();
        let mut committed_invalidated = false;

        let pending = &self.raw[self.committed_byte_offset..];
        let safe_rel_bytes = find_safe_commit_byte_len(pending);
        if safe_rel_bytes > 0 {
            let slice_start = self.committed_byte_offset;
            let slice_end = slice_start + safe_rel_bytes;
            let new_defs = self.commit_slice(slice_start, slice_end);
            if new_defs && self.has_committed_brackets {
                self.reparse_committed_prefix();
                committed_invalidated = true;
            }
        }

        let tail_changed = self.reparse_tail();
        let committed_range = if committed_invalidated {
            0..self.committed.len()
        } else {
            prev_committed..self.committed.len()
        };

        StreamDelta {
            committed_range,
            committed_invalidated,
            tail_changed,
        }
    }

    /// Finalizes the stream, flushing all remaining bytes in `tail()` into `committed()` and
    /// guaranteeing exact equivalence with [`crate::parser::parse_markdown_body`].
    pub fn finish(&mut self) -> StreamDelta {
        if self.finished {
            return StreamDelta {
                committed_range: self.committed.len()..self.committed.len(),
                committed_invalidated: false,
                tail_changed: false,
            };
        }
        self.finished = true;

        let prev_committed = self.committed.len();
        let had_tail = !self.tail.is_empty();
        let mut committed_invalidated = false;

        if self.committed_byte_offset < self.raw.len() {
            let new_defs = self.commit_slice(self.committed_byte_offset, self.raw.len());
            if new_defs && self.has_committed_brackets {
                self.reparse_committed_prefix();
                committed_invalidated = true;
            }
        }

        self.tail.clear();
        self.tail_toc.clear();
        self.tail_live_blocks.clear();
        self.tail_highlighter.reset();
        self.tail_code_line = None;

        let committed_range = if committed_invalidated {
            0..self.committed.len()
        } else {
            prev_committed..self.committed.len()
        };
        StreamDelta {
            committed_range,
            committed_invalidated,
            tail_changed: had_tail,
        }
    }

    /// Immutable finalized top-level blocks (append-only unless `committed_invalidated` fired).
    #[must_use]
    pub fn committed(&self) -> &[Block] {
        &self.committed
    }

    /// In-progress trailing block(s) covering `source()[committed_byte_offset()..]`.
    #[must_use]
    pub fn tail(&self) -> &[Block] {
        &self.tail
    }

    /// Iterates all current blocks (`committed()` followed by `tail()`) without allocating.
    pub fn all_blocks(&self) -> impl Iterator<Item = &Block> {
        self.committed.iter().chain(self.tail.iter())
    }

    /// Finalized TOC headings from `committed()`.
    #[must_use]
    pub fn committed_toc(&self) -> &[TocHeading] {
        &self.committed_toc
    }

    /// Iterates all current TOC headings (`committed_toc()` followed by active tail headings).
    pub fn all_toc(&self) -> impl Iterator<Item = &TocHeading> {
        self.committed_toc.iter().chain(self.tail_toc.iter())
    }

    /// Full accumulated UTF-8 source buffer.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.raw
    }

    /// Byte offset inside [`Self::source`] where `committed()` ends and `tail()` begins.
    #[must_use]
    pub const fn committed_byte_offset(&self) -> usize {
        self.committed_byte_offset
    }

    /// `true` once [`Self::finish`] has flushed the entire document.
    #[must_use]
    pub const fn is_finished(&self) -> bool {
        self.finished
    }

    /// Finalizes (if needed) and consumes the parser into a complete [`ParsedBody`].
    #[must_use]
    pub fn into_parsed_body(mut self) -> ParsedBody {
        let _ = self.finish();
        let plain_text = collect_blocks_plain_text(&self.committed);
        ParsedBody {
            blocks: self.committed,
            toc: self.committed_toc,
            live_blocks: self.committed_live_blocks,
            plain_text,
        }
    }

    fn commit_slice(&mut self, start: usize, end: usize) -> bool {
        let slice = &self.raw[start..end];
        let line_count = slice.as_bytes().iter().filter(|&&b| b == b'\n').count();
        let lines: Vec<&str> = slice.lines().collect();

        let slice_defs = collect_link_defs(&lines);
        let mut inserted_new_def = false;
        for (k, v) in slice_defs {
            if let Entry::Vacant(e) = self.link_defs.entry(k) {
                e.insert(v);
                inserted_new_def = true;
            }
        }

        let mut ctx = ParseCtx {
            fm: &self.fm,
            link_defs: self.link_defs.clone(),
            slugs: std::mem::take(&mut self.slugs),
            toc: std::mem::take(&mut self.committed_toc),
            live_blocks: std::mem::take(&mut self.committed_live_blocks),
            route_prefix: self.route_prefix.clone(),
            highlight_code_blocks: true,
            highlighter: self.highlighter.as_deref(),
        };
        let new_blocks = ctx.parse_lines(&lines, self.committed_line_base, 0);
        self.slugs = ctx.slugs;
        self.committed_toc = ctx.toc;
        self.committed_live_blocks = ctx.live_blocks;
        self.link_defs = ctx.link_defs;

        if slice.as_bytes().contains(&b'[') && !new_blocks.is_empty() {
            self.has_committed_brackets = true;
        }
        self.committed.extend(new_blocks);
        self.committed_byte_offset = end;
        self.committed_line_base += line_count;
        self.tail_highlighter.reset();
        self.tail_code_line = None;
        inserted_new_def
    }

    fn reparse_committed_prefix(&mut self) {
        let prefix = &self.raw[..self.committed_byte_offset];
        let lines: Vec<&str> = prefix.lines().collect();
        self.link_defs = collect_link_defs(&lines);
        let mut ctx = ParseCtx {
            fm: &self.fm,
            link_defs: self.link_defs.clone(),
            slugs: SlugGenerator::default(),
            toc: Vec::new(),
            live_blocks: Vec::new(),
            route_prefix: self.route_prefix.clone(),
            highlight_code_blocks: true,
            highlighter: self.highlighter.as_deref(),
        };
        self.committed = ctx.parse_lines(&lines, 1, 0);
        self.slugs = ctx.slugs;
        self.committed_toc = ctx.toc;
        self.committed_live_blocks = ctx.live_blocks;
    }

    fn reparse_tail(&mut self) -> bool {
        let pending = &self.raw[self.committed_byte_offset..];
        if pending.trim().is_empty() {
            let changed = !self.tail.is_empty();
            self.tail.clear();
            self.tail_toc.clear();
            self.tail_live_blocks.clear();
            return changed;
        }

        let preview: Cow<'_, str> = if self.options.close_unclosed_inlines {
            close_unclosed_inline_preview(pending)
        } else {
            Cow::Borrowed(pending)
        };
        let lines: Vec<&str> = preview.lines().collect();
        let mut tail_defs = self.link_defs.clone();
        for (k, v) in collect_link_defs(&lines) {
            tail_defs.entry(k).or_insert(v);
        }

        let use_incremental_tail =
            self.options.highlight_streaming_code && self.highlighter.is_none();
        let mut ctx = ParseCtx {
            fm: &self.fm,
            link_defs: tail_defs,
            slugs: self.slugs.clone(),
            toc: Vec::new(),
            live_blocks: Vec::new(),
            route_prefix: self.route_prefix.clone(),
            highlight_code_blocks: self.options.highlight_streaming_code && !use_incremental_tail,
            highlighter: self.highlighter.as_deref(),
        };
        let mut next_tail = ctx.parse_lines(&lines, self.committed_line_base, 0);
        if use_incremental_tail {
            // Use `IncrementalHighlighter` (`limn::Checkpoint` / `scan_from`) on the active
            // trailing code block so long streamed fences highlight in O(delta) instead of O(N²).
            let mut matched_incremental = false;
            if let Some(Block::CodeBlock(cb)) = next_tail.last_mut() {
                if self.tail_code_line != Some(cb.line) {
                    self.tail_highlighter.reset();
                    self.tail_code_line = Some(cb.line);
                }
                cb.highlighted = self
                    .tail_highlighter
                    .highlight_streaming(cb.lang.as_deref(), &cb.code, &cb.highlight_lines)
                    .clone();
                matched_incremental = true;
            }
            if !matched_incremental {
                self.tail_highlighter.reset();
                self.tail_code_line = None;
            }
            // Highlight any earlier or nested code blocks inside `next_tail` (e.g. inside a list
            // or blockquote) with the standard highlighter.
            let prefix_len = if matched_incremental {
                next_tail.len().saturating_sub(1)
            } else {
                next_tail.len()
            };
            if prefix_len > 0 {
                let _ = rehighlight_blocks(&mut next_tail[..prefix_len], None);
            }
        }
        let changed = self.tail != next_tail;
        self.tail = next_tail;
        self.tail_toc = ctx.toc;
        self.tail_live_blocks = ctx.live_blocks;
        changed
    }
}
