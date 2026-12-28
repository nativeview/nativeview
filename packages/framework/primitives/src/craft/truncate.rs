//! UAX #29 extended grapheme-cluster-safe, RTL-aware, width-measurable middle truncation for
//! file paths, hashes, IDs, and filenames.
//!
//! Delegates all grapheme segmentation directly to the engine's canonical UAX #29 implementation
//! (`nativeview_engine::editing::grapheme`, backed by `unicode-segmentation`) with strictly
//! zero-allocation hot paths ([`middle_truncate_parts`], [`middle_truncate_to_width`]).

use core::fmt::Write as _;

use nativeview_engine::editing::grapheme as engine_grapheme;

/// Unicode First-Strong Isolate (`FSI`, U+2068).
pub const FSI: char = '\u{2068}';
/// Unicode Pop Directional Isolate (`PDI`, U+2069).
pub const PDI: char = '\u{2069}';
/// Unicode Left-to-Right Isolate (`LRI`, U+2066).
pub const LRI: char = '\u{2066}';

/// Configuration for [`middle_truncate_parts`], [`middle_truncate_to_width`], and
/// [`format_middle_truncated`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MiddleTruncateConfig {
    /// Total grapheme-cluster budget including the ellipsis glyph (fallback when width measurement
    /// is not provided).
    pub max_graphemes: usize,
    /// Minimum number of trailing grapheme clusters to preserve when truncating.
    pub tail_graphemes: usize,
    /// Ellipsis glyph inserted between head and tail (defaults to `"…"`).
    pub ellipsis: &'static str,
    /// When `true`, expands the tail (within budget) to keep a filename extension such as `.rs` or
    /// `.tar.gz` intact when one is present near the end.
    pub preserve_extension: bool,
    /// When `true`, marks the output as requiring directional isolation so paths and hashes
    /// rendered inside RTL containers never reorder their head/ellipsis/tail segments.
    pub rtl: bool,
}

impl Default for MiddleTruncateConfig {
    #[inline]
    fn default() -> Self {
        Self {
            max_graphemes: 28,
            tail_graphemes: 8,
            ellipsis: "…",
            preserve_extension: true,
            rtl: false,
        }
    }
}

impl MiddleTruncateConfig {
    /// Creates a config targeting `max_graphemes` total clusters with `tail_graphemes` preserved.
    #[inline]
    pub const fn new(max_graphemes: usize, tail_graphemes: usize) -> Self {
        Self {
            max_graphemes,
            tail_graphemes,
            ellipsis: "…",
            preserve_extension: true,
            rtl: false,
        }
    }

    /// Sets RTL directional isolation mode.
    #[inline]
    pub const fn with_rtl(mut self, rtl: bool) -> Self {
        self.rtl = rtl;
        self
    }

    /// Sets whether filename extension preservation is active.
    #[inline]
    pub const fn with_preserve_extension(mut self, preserve: bool) -> Self {
        self.preserve_extension = preserve;
        self
    }
}

/// Zero-allocation borrowed slices produced by [`middle_truncate_parts`] and
/// [`middle_truncate_to_width`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MiddleTruncateParts<'a> {
    /// Leading slice preserved before the ellipsis (or the full string when `!truncated`).
    pub head: &'a str,
    /// Trailing slice preserved after the ellipsis (empty when `!truncated`).
    pub tail: &'a str,
    /// `true` when the input exceeded the budget and was elided.
    pub truncated: bool,
    /// Ellipsis string separating `head` and `tail` (`""` when even the ellipsis does not fit).
    pub ellipsis: &'static str,
    /// `true` when directional isolation markers should wrap the rendered sequence.
    pub rtl_isolate: bool,
}

impl<'a> MiddleTruncateParts<'a> {
    /// Writes the formatted string into `out` without allocating when `out` has capacity.
    pub fn write_into(&self, out: &mut String) {
        out.clear();
        if !self.truncated {
            out.push_str(self.head);
            return;
        }
        if self.ellipsis.is_empty() && self.head.is_empty() && self.tail.is_empty() {
            return;
        }
        if self.rtl_isolate {
            let _ = write!(
                out,
                "{LRI}{FSI}{}{PDI}{}{FSI}{}{PDI}{PDI}",
                self.head, self.ellipsis, self.tail
            );
        } else {
            out.push_str(self.head);
            out.push_str(self.ellipsis);
            out.push_str(self.tail);
        }
    }
}

/// Returns the end byte index of the UAX #29 extended grapheme cluster containing `start` in `s`.
///
/// Delegates directly to `nativeview_engine::editing::grapheme::next_grapheme_boundary` so
/// mid-codepoint offsets (e.g. `next_grapheme_end("é", 1)`), Thai combining tone marks (`ก้`),
/// Hangul Jamo, Indic conjuncts, non-emoji ZWJ (`a\u{200D}b`), and emoji sequences follow full
/// UAX #29 rules with zero heap allocations.
#[inline]
pub fn next_grapheme_end(s: &str, start: usize) -> usize {
    engine_grapheme::next_grapheme_boundary(s, start)
}

/// Linear, zero-allocation iterator over `(byte_start, cluster_str)` UAX #29 extended grapheme
/// clusters backed by `nativeview_engine::editing::grapheme`.
#[derive(Debug, Clone)]
pub struct GraphemeIter<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> GraphemeIter<'a> {
    /// Creates a linear grapheme cluster iterator over `src`.
    #[inline]
    pub const fn new(src: &'a str) -> Self {
        Self { src, pos: 0 }
    }
}

impl<'a> Iterator for GraphemeIter<'a> {
    type Item = (usize, &'a str);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.pos >= self.src.len() {
            return None;
        }
        let start = self.pos;
        let len = engine_grapheme::next_grapheme_boundary(&self.src[start..], 0);
        let end = (start + len.max(1)).min(self.src.len());
        self.pos = end;
        Some((start, &self.src[start..end]))
    }
}

/// Counts UAX #29 extended grapheme clusters in `s` with zero heap allocations.
#[inline]
pub fn grapheme_count(s: &str) -> usize {
    engine_grapheme::grapheme_count(s)
}

/// Returns the byte offset of the `n`-th grapheme cluster boundary (`0` → `0`, `>= count` → `s.len()`).
#[inline]
fn byte_index_of_grapheme(s: &str, target: usize) -> usize {
    engine_grapheme::grapheme_prefix(s, target).len()
}

fn extension_tail_graphemes(input: &str) -> Option<usize> {
    let last_sep = input.rfind(['/', '\\']).map_or(0, |i| i + 1);
    let file_name = &input[last_sep..];
    let dot_rel = file_name.rfind('.')?;
    if dot_rel == 0 || dot_rel + 1 >= file_name.len() {
        return None;
    }
    let ext = &file_name[dot_rel..];
    let ext_clusters = grapheme_count(ext);
    (ext_clusters <= 12).then_some(ext_clusters + 2)
}

/// Splits `input` into borrowed `head` and `tail` slices according to `config` with **zero heap
/// allocations**.
pub fn middle_truncate_parts<'a>(
    input: &'a str,
    config: MiddleTruncateConfig,
) -> MiddleTruncateParts<'a> {
    let ellipsis = if config.ellipsis.is_empty() {
        "…"
    } else {
        config.ellipsis
    };
    let ellipsis_clusters = grapheme_count(ellipsis);
    let total = grapheme_count(input);

    if config.max_graphemes == 0 {
        return MiddleTruncateParts {
            head: "",
            tail: "",
            truncated: !input.is_empty(),
            ellipsis: "",
            rtl_isolate: false,
        };
    }

    if total <= config.max_graphemes {
        return MiddleTruncateParts {
            head: input,
            tail: "",
            truncated: false,
            ellipsis,
            rtl_isolate: false,
        };
    }

    if config.max_graphemes < ellipsis_clusters {
        return MiddleTruncateParts {
            head: "",
            tail: "",
            truncated: true,
            ellipsis: "",
            rtl_isolate: false,
        };
    }

    if config.max_graphemes == ellipsis_clusters {
        return MiddleTruncateParts {
            head: "",
            tail: "",
            truncated: true,
            ellipsis,
            rtl_isolate: config.rtl,
        };
    }

    let content_budget = config.max_graphemes - ellipsis_clusters;
    let mut desired_tail = config.tail_graphemes;
    if config.preserve_extension
        && let Some(ext_tail) = extension_tail_graphemes(input)
        && ext_tail > desired_tail
        && ext_tail < content_budget
    {
        desired_tail = ext_tail;
    }

    let tail_clusters = if content_budget == 1 {
        usize::from(desired_tail > 0)
    } else {
        desired_tail.min(content_budget - 1)
    };
    let head_clusters = content_budget - tail_clusters;

    let head_end = byte_index_of_grapheme(input, head_clusters);
    let tail_start = byte_index_of_grapheme(input, total - tail_clusters);

    MiddleTruncateParts {
        head: &input[..head_end],
        tail: &input[tail_start..],
        truncated: true,
        ellipsis,
        rtl_isolate: config.rtl,
    }
}

/// Splits `input` to fit inside `max_width_px` using caller-provided shaped advance measurement
/// `measure`, preserving distinctive head + tail on UAX #29 grapheme boundaries with **zero heap
/// allocations**.
///
/// When even `ellipsis` exceeds `max_width_px`, returns empty slices (`ellipsis: ""`) so rendered
/// glyphs never overflow narrow containers.
pub fn middle_truncate_to_width<'a, F>(
    input: &'a str,
    max_width_px: f32,
    config: MiddleTruncateConfig,
    measure: F,
) -> MiddleTruncateParts<'a>
where
    F: Fn(&str) -> f32,
{
    let ellipsis = if config.ellipsis.is_empty() {
        "…"
    } else {
        config.ellipsis
    };
    if !max_width_px.is_finite() || max_width_px <= 0.0 {
        return MiddleTruncateParts {
            head: "",
            tail: "",
            truncated: !input.is_empty(),
            ellipsis: "",
            rtl_isolate: false,
        };
    }
    if measure(input) <= max_width_px {
        return MiddleTruncateParts {
            head: input,
            tail: "",
            truncated: false,
            ellipsis,
            rtl_isolate: false,
        };
    }
    let ellipsis_w = measure(ellipsis);
    if !ellipsis_w.is_finite() || ellipsis_w > max_width_px {
        // Sub-ellipsis width: do not emit an ellipsis wider than the container.
        return MiddleTruncateParts {
            head: "",
            tail: "",
            truncated: true,
            ellipsis: "",
            rtl_isolate: false,
        };
    }

    let total = grapheme_count(input);
    let avail = (max_width_px - ellipsis_w).max(0.0);

    let mut desired_tail = config.tail_graphemes;
    if config.preserve_extension
        && let Some(ext_tail) = extension_tail_graphemes(input)
        && ext_tail > desired_tail
    {
        desired_tail = ext_tail;
    }
    let max_tail = total.saturating_sub(1);
    let mut tail_clusters = desired_tail.min(max_tail);
    let mut tail_start = byte_index_of_grapheme(input, total - tail_clusters);
    while tail_clusters > 0 && measure(&input[tail_start..]) > avail {
        tail_clusters -= 1;
        tail_start = byte_index_of_grapheme(input, total - tail_clusters);
    }
    let tail_w = measure(&input[tail_start..]);
    let head_budget_w = (avail - tail_w).max(0.0);

    let max_head = total.saturating_sub(tail_clusters + 1);
    let (mut lo, mut hi) = (0usize, max_head);
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let end = byte_index_of_grapheme(input, mid);
        if measure(&input[..end]) <= head_budget_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let head_end = byte_index_of_grapheme(input, lo);

    MiddleTruncateParts {
        head: &input[..head_end],
        tail: &input[tail_start..],
        truncated: true,
        ellipsis,
        rtl_isolate: config.rtl,
    }
}

/// Writes the middle-truncated representation of `input` into `out` without reallocating when
/// `out` already has sufficient capacity.
#[inline]
pub fn write_middle_truncated_into(input: &str, config: MiddleTruncateConfig, out: &mut String) {
    middle_truncate_parts(input, config).write_into(out);
}

/// Formats `input` with middle truncation according to `config`.
#[must_use]
pub fn format_middle_truncated(input: &str, config: MiddleTruncateConfig) -> String {
    let parts = middle_truncate_parts(input, config);
    let mut out = String::with_capacity(
        parts.head.len()
            + parts.tail.len()
            + parts.ellipsis.len()
            + usize::from(parts.rtl_isolate) * 18,
    );
    parts.write_into(&mut out);
    out
}
