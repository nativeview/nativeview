//! Incremental checkpoint-based syntax highlighter backed by `limn-hl`'s `Checkpoint` / `scan_from`.
//!
//! Avoids `O(N²)` re-highlighting on long streaming code blocks (e.g. LLM output) by caching the
//! last safe newline [`limn::Checkpoint`] together with the committed line/span prefix of
//! [`HighlightedCode`], so each incoming chunk only scans from the last checkpoint to EOF.

use super::builder::LineTokenBuilder;
use super::{HighlightLine, HighlightSpan, HighlightedCode, MdxTokenKind};

#[cfg(feature = "highlight-core")]
use super::grammar;

/// Suffix fingerprint length (bytes) checked before reusing a committed prefix.
const PREFIX_FINGERPRINT_LEN: usize = 32;

/// Incremental syntax highlighter that resumes from the last safe newline checkpoint when code
/// grows append-only (such as live LLM streaming fences).
#[derive(Clone, Default)]
pub struct IncrementalHighlighter {
    lang_tag: Option<String>,
    highlight_lines: Vec<usize>,
    committed_offset: usize,
    committed_line_count: usize,
    committed_span_count: usize,
    committed_tail_len: u8,
    committed_tail_bytes: [u8; PREFIX_FINGERPRINT_LEN],
    #[cfg(feature = "highlight-core")]
    checkpoint: limn::Checkpoint,
    output: HighlightedCode,
    last_scanned_bytes: usize,
}

impl std::fmt::Debug for IncrementalHighlighter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IncrementalHighlighter")
            .field("lang_tag", &self.lang_tag)
            .field("committed_offset", &self.committed_offset)
            .field("committed_line_count", &self.committed_line_count)
            .field("committed_span_count", &self.committed_span_count)
            .field("last_scanned_bytes", &self.last_scanned_bytes)
            .finish()
    }
}

impl IncrementalHighlighter {
    /// Creates an empty incremental highlighter with no cached checkpoint state.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Clears cached checkpoint and output buffers while retaining heap capacity for reuse.
    pub fn reset(&mut self) {
        self.lang_tag = None;
        self.highlight_lines.clear();
        self.committed_offset = 0;
        self.committed_line_count = 0;
        self.committed_span_count = 0;
        self.committed_tail_len = 0;
        #[cfg(feature = "highlight-core")]
        {
            self.checkpoint = limn::Checkpoint::initial();
        }
        self.output.clear();
        self.last_scanned_bytes = 0;
    }

    /// Byte offset of the latest committed newline checkpoint inside the highlighted source.
    #[must_use]
    pub const fn committed_offset(&self) -> usize {
        self.committed_offset
    }

    /// Number of bytes scanned during the most recent [`Self::highlight_streaming`] call.
    #[must_use]
    pub const fn last_scanned_bytes(&self) -> usize {
        self.last_scanned_bytes
    }

    /// Returns the most recently computed [`HighlightedCode`].
    #[must_use]
    pub const fn output(&self) -> &HighlightedCode {
        &self.output
    }

    fn can_resume(&self, lang_tag: Option<&str>, code: &str, highlight_lines: &[usize]) -> bool {
        if self.committed_offset == 0 || code.len() < self.committed_offset {
            return false;
        }
        if self.lang_tag.as_deref() != lang_tag || self.highlight_lines.as_slice() != highlight_lines
        {
            return false;
        }
        if !code.is_char_boundary(self.committed_offset) {
            return false;
        }
        let fp_len = usize::from(self.committed_tail_len);
        let fp_start = self.committed_offset - fp_len;
        code.as_bytes()[fp_start..self.committed_offset] == self.committed_tail_bytes[..fp_len]
    }

    fn record_fingerprint(&mut self, code: &str, offset: usize) {
        let fp_len = offset.min(PREFIX_FINGERPRINT_LEN);
        self.committed_tail_len = fp_len as u8;
        self.committed_tail_bytes[..fp_len]
            .copy_from_slice(&code.as_bytes()[offset - fp_len..offset]);
    }

    /// Incrementally highlights `code` for `lang_tag`, resuming from the last safe newline
    /// checkpoint whenever `code` extends the previously committed prefix.
    ///
    /// Guarantees output identical to [`super::highlight_code`].
    pub fn highlight_streaming(
        &mut self,
        lang_tag: Option<&str>,
        code: &str,
        highlight_lines: &[usize],
    ) -> &HighlightedCode {
        if code.is_empty() {
            self.reset();
            return &self.output;
        }

        let resume = self.can_resume(lang_tag, code, highlight_lines);
        if !resume {
            self.lang_tag = lang_tag.map(str::to_owned);
            self.highlight_lines.clear();
            self.highlight_lines.extend_from_slice(highlight_lines);
            self.committed_offset = 0;
            self.committed_line_count = 0;
            self.committed_span_count = 0;
            self.committed_tail_len = 0;
            #[cfg(feature = "highlight-core")]
            {
                self.checkpoint = limn::Checkpoint::initial();
            }
            self.output.clear();
        } else {
            self.output.lines.truncate(self.committed_line_count);
            self.output.spans.truncate(self.committed_span_count);
        }

        let base_offset = self.committed_offset;
        let tail = &code[base_offset..];
        self.last_scanned_bytes = tail.len();

        #[cfg(feature = "highlight-core")]
        {
            if let Some(grammar) = grammar::resolve_grammar(lang_tag) {
                let name = grammar.name();
                let is_rust = name == "rs";
                let is_swift = name == "swift";
                let is_objc = name == "objc" || name == "objcpp";
                let reg = grammar::embedded_registry(grammar);

                let builder = LineTokenBuilder::resume(
                    &mut self.output,
                    self.committed_line_count + 1,
                    highlight_lines,
                );
                let cursor = base_offset;
                let mut best_offset = base_offset;
                let mut best_lines = self.committed_line_count;
                let mut best_spans = self.committed_span_count;
                let mut best_cp: Option<limn::Checkpoint> = None;

                let resume_cp = self.checkpoint.clone();
                // `scan_from` invokes `on_token` and `on_checkpoint` sequentially from the same
                // VM loop; `RefCell` lets both closures mutate `(builder, cursor)` with zero heap
                // overhead.
                let shared = std::cell::RefCell::new((builder, cursor));
                limn::scan_from(
                    tail,
                    base_offset,
                    &resume_cp,
                    Some(grammar),
                    reg,
                    |tok| {
                        let mut guard = shared.borrow_mut();
                        let (ref mut b, ref mut cur) = *guard;
                        let start = tok.start as usize;
                        let end = tok.end as usize;
                        if start >= end || start < *cur || end > code.len() {
                            return;
                        }
                        let Some(text) = code.get(start..end) else {
                            return;
                        };
                        if start > *cur {
                            b.push_slice(MdxTokenKind::Plain, *cur, &code[*cur..start]);
                        }
                        let kind = grammar::classify_limn_token(
                            tok.kind, text, is_rust, is_swift, is_objc,
                        );
                        b.push_slice(kind, start, text);
                        *cur = end;
                    },
                    |abs_offset, cp| {
                        let mut guard = shared.borrow_mut();
                        let (ref mut b, ref mut cur) = *guard;
                        if abs_offset > best_offset
                            && abs_offset <= code.len()
                            && code.as_bytes()[abs_offset - 1] == b'\n'
                        {
                            if abs_offset > *cur
                                && let Some(gap) = code.get(*cur..abs_offset)
                            {
                                b.push_slice(MdxTokenKind::Plain, *cur, gap);
                                *cur = abs_offset;
                            }
                            if b.is_at_clean_line_start() {
                                best_offset = abs_offset;
                                best_lines = b.lines_len();
                                best_spans = b.spans_len();
                                best_cp = Some(cp.clone());
                            }
                        }
                        true
                    },
                );
                let (mut builder, cursor) = shared.into_inner();
                if cursor < code.len() {
                    builder.push_slice(MdxTokenKind::Plain, cursor, &code[cursor..]);
                }
                builder.finish();

                if let Some(cp) = best_cp {
                    self.committed_offset = best_offset;
                    self.committed_line_count = best_lines;
                    self.committed_span_count = best_spans;
                    self.checkpoint = cp;
                    self.record_fingerprint(code, best_offset);
                }
                return &self.output;
            }
        }

        // Plain-text fallback (no grammar): still commit up to the last '\n' in O(delta).
        let mut builder = LineTokenBuilder::resume(
            &mut self.output,
            self.committed_line_count + 1,
            highlight_lines,
        );
        if let Some(rel_nl) = tail.rfind('\n') {
            let split_abs = base_offset + rel_nl + 1;
            builder.push_slice(MdxTokenKind::Plain, base_offset, &code[base_offset..split_abs]);
            let new_lines = builder.lines_len();
            let new_spans = builder.spans_len();
            if split_abs < code.len() {
                builder.push_slice(MdxTokenKind::Plain, split_abs, &code[split_abs..]);
            }
            builder.finish();
            self.committed_offset = split_abs;
            self.committed_line_count = new_lines;
            self.committed_span_count = new_spans;
            self.record_fingerprint(code, split_abs);
        } else {
            builder.push_slice(MdxTokenKind::Plain, base_offset, tail);
            builder.finish();
        }
        &self.output
    }
}

#[allow(dead_code)]
fn _assert_copy_span_and_line(_: HighlightSpan, _: HighlightLine) {}
