//! `text-overflow` cuts computed once in core for every host: where `max_lines` truncates a
//! paragraph, the longest
//! grapheme prefix that still fits in `max_lines` lines with the token appended is found with
//! the host's own [`TextMeasurer`], and the paragraph publishes that prefix plus the token as
//! its painted text. Hosts render it as ordinary text; layout keeps measuring the full text
//! ([`ParagraphStore::layout_paragraph_view`]), so a cut never changes a box's size.
//! The published span keeps addressing the logical text (`full_text_{off,len}`), which
//! assistive technology reads on every host.
//! [`TextOverflow::Ellipsis`] is the token `…` (hosts' own ellipsis never triggers on text that
//! fits, and hosts without one, such as Skia, get it too); [`TextOverflow::Clip`] the empty token.

use nativeview_abi::{
    ArenaOffset, ByteLen, NodeId, NvParagraphSpan, NvStrSlice, NvTextParagraphView, NvTextRun,
    ParagraphRunCount, ParagraphRunIndex, TextRunFlags, Xxh64Hasher, NV_PARAGRAPH_FLAG_MULTI_STYLE,
    NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
};
use nativeview_engine::editing::grapheme_boundaries_into;
use nativeview_store::{NodeStore, Span};
use nativeview_tables::tables::TextOverflow;

use crate::measure::TextMeasurer;

use super::measure::paragraph_wraps;
use super::{ParagraphMeta, ParagraphStore};

/// The mark of [`TextOverflow::Ellipsis`].
const ELLIPSIS: &str = "\u{2026}";
/// Width tolerance (points): a cut line may not exceed the content box by more than this.
const WIDTH_EPS: f32 = 0.01;
/// Height tolerance (points) between a candidate's unclamped and `max_lines`-clamped height.
const HEIGHT_EPS: f32 = 0.5;

/// The full-text span a display overlay replaced, plus the overlay's own pool spans (`text` holds
/// the display bytes, followed by a copy of the logical text when the source lives in the store's
/// text slab).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Display {
    pub(crate) source: NvParagraphSpan,
    text: Span<u8>,
    runs: Span<NvTextRun>,
}

/// Last computed cut of one paragraph and the inputs it was computed from.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CutMemo {
    /// Hash of the cut's inputs (`0` = never computed).
    key: u64,
    /// Byte length of the kept prefix (before trailing whitespace is trimmed), `None` when the
    /// text fits.
    cut: Option<u32>,
}

impl ParagraphMeta {
    /// The runs [`ParagraphStore::paragraph_view`] paints.
    #[inline]
    pub(super) fn display_runs(&self) -> Span<NvTextRun> {
        self.display.map_or(self.run_span, |d| d.runs)
    }

    /// `true` when this paragraph is clamped, so it may need a `text-overflow` cut.
    #[inline]
    fn cuts_in_core(&self, span: &NvParagraphSpan) -> bool {
        span.max_lines > 0
    }
}

impl ParagraphStore {
    /// Paragraph roots whose `text-overflow` cut core computes, with their compact slot: the
    /// input list of [`Self::apply_text_overflow`].
    pub fn text_overflow_roots(&self) -> impl Iterator<Item = (u32, NodeId)> + '_ {
        self.meta.iter().enumerate().filter_map(|(slot, meta)| {
            let span = meta.display.as_ref().map_or(&self.spans[slot], |d| &d.source);
            meta.cuts_in_core(span).then_some((slot as u32, span.owner_node_id))
        })
    }

    /// Forgets every computed cut (the text measurer changed), so the next
    /// [`Self::apply_text_overflow`] re-measures them.
    pub fn invalidate_text_overflow(&mut self) {
        for meta in &mut self.meta {
            meta.cut = CutMemo::default();
        }
    }

    /// Applies the `text-overflow` cut of every `(slot, content_width)` in `roots` (from
    /// [`Self::text_overflow_roots`], widths of the laid-out content boxes), measuring with
    /// `measurer`. Unchanged inputs reuse the memoized cut without measuring. Returns `true` when
    /// any painted paragraph changed (those are recorded paint-dirty and the epoch is bumped).
    pub fn apply_text_overflow(
        &mut self,
        store: &NodeStore,
        measurer: &dyn TextMeasurer,
        roots: &[(u32, f32)],
    ) -> bool {
        let mut changed = false;
        for &(slot, width) in roots {
            let slot = slot as usize;
            if slot >= self.meta.len() {
                continue;
            }
            changed |= self.apply_slot(store, measurer, slot, width);
        }
        changed
    }

    fn apply_slot(
        &mut self,
        store: &NodeStore,
        measurer: &dyn TextMeasurer,
        slot: usize,
        width: f32,
    ) -> bool {
        let meta = self.meta[slot];
        let source = meta.display.map_or(self.spans[slot], |d| d.source);
        if !meta.cuts_in_core(&source) || !width.is_finite() {
            return self.restore_display(slot);
        }
        let width = width.max(0.0);
        let token = match meta.overflow.mode {
            TextOverflow::Ellipsis => ELLIPSIS,
            TextOverflow::Clip => "",
            TextOverflow::Token => store.text(meta.overflow.token.span),
        };
        let mut h = Xxh64Hasher::new(0x5452_554E_4341_5445);
        h.update_u64(meta.layout_hash);
        h.update_u32(width.to_bits());
        h.update(token.as_bytes());
        let key = h.digest() | 1;
        let cut = if meta.cut.key == key {
            meta.cut.cut
        } else {
            let cut = self.measure_cut(store, measurer, slot, source, width, token, meta.cut.cut);
            self.meta[slot].cut = CutMemo { key, cut };
            cut
        };
        let Some(cut) = cut else {
            return self.restore_display(slot);
        };
        // Recompiles restore the full text, so a missing overlay is rebuilt from the memo; a
        // present one is current (its runs were cut from the runs compiled with this key).
        if meta.cut.key == key && meta.display.is_some() {
            return false;
        }
        self.write_display(store, slot, source, cut as usize, token);
        true
    }

    /// The prefix length (before trimming) of the longest grapheme prefix of `source` that fits
    /// `max_lines` lines at `width` with `token` appended, `None` when the full text fits.
    #[allow(clippy::too_many_arguments)]
    fn measure_cut(
        &mut self,
        store: &NodeStore,
        measurer: &dyn TextMeasurer,
        slot: usize,
        source: NvParagraphSpan,
        width: f32,
        token: &str,
        previous: Option<u32>,
    ) -> Option<u32> {
        let run_span = self.meta[slot].run_span;
        let settings_span = self.meta[slot].settings_span;
        let full = self.build_view(store, &source, run_span, settings_span);
        let wraps = paragraph_wraps(source.white_space);
        let Probe { fits, unclamped, clamped } = probe(measurer, &full, width, wraps);
        if fits {
            return None;
        }
        let text = super::measure::paragraph_text_str(&full);
        let mut bounds = core::mem::take(&mut self.scratch_bounds);
        grapheme_boundaries_into(text, &mut bounds);
        // `bounds[last]` is the full text, which does not fit: search `0..last`.
        let last = bounds.len() - 1;
        let guess = match previous {
            Some(p) => bounds.partition_point(|&b| b <= p as usize).saturating_sub(1),
            None => {
                let ratio = if wraps {
                    clamped.1 / unclamped.1.max(f32::MIN_POSITIVE)
                } else {
                    width / unclamped.0.max(f32::MIN_POSITIVE)
                };
                ((last as f32 * ratio.clamp(0.0, 1.0)) as usize).min(last.saturating_sub(1))
            }
        };
        let mut fits_at = |i: usize| {
            let cut = bounds[i];
            let view = self.candidate(&full, text, cut, token);
            probe(measurer, &view, width, wraps).fits
        };
        let best = gallop_last_true(guess, last, &mut fits_at).unwrap_or(0);
        let cut = bounds[best] as u32;
        self.scratch_bounds = bounds;
        Some(cut)
    }

    /// Fills the scratch buffers with `text[..cut]` (trailing whitespace trimmed) + `token` and
    /// returns a view of them styled like `full`.
    fn candidate(
        &mut self,
        full: &NvTextParagraphView,
        text: &str,
        cut: usize,
        token: &str,
    ) -> NvTextParagraphView {
        let kept = text[..cut].trim_end().len();
        self.scratch_text.clear();
        self.scratch_text.extend_from_slice(&text.as_bytes()[..kept]);
        self.scratch_text.extend_from_slice(token.as_bytes());
        cut_runs(super::measure::paragraph_runs(full), kept, token.len(), &mut self.scratch_runs);
        NvTextParagraphView {
            text: NvStrSlice { ptr: nativeview_abi::slab_ptr(&self.scratch_text), len: self.scratch_text.len() },
            runs: nativeview_abi::slab_ptr(&self.scratch_runs),
            run_count: self.scratch_runs.len() as u32,
            ..*full
        }
    }

    /// Publishes `source`'s text cut at `cut` plus `token` in `spans[slot]`.
    fn write_display(
        &mut self,
        store: &NodeStore,
        slot: usize,
        source: NvParagraphSpan,
        cut: usize,
        token: &str,
    ) {
        let meta = self.meta[slot];
        let full = self.build_view(store, &source, meta.run_span, meta.settings_span);
        let text = super::measure::paragraph_text_str(&full);
        let _ = self.candidate(&full, text, cut.min(text.len()), token);
        let display_len = self.scratch_text.len() as u32;
        // The display text lives in `paragraph_text`; the logical text must share its slab, so a
        // source in the store's text slab is copied right after the display bytes.
        let in_store = (source.flags & NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB) != 0;
        if in_store {
            self.scratch_text.extend_from_slice(text.as_bytes());
        }
        let (old_text, old_runs) = meta.display.map_or((Span::EMPTY, Span::EMPTY), |d| (d.text, d.runs));
        let text = self.text.replace(old_text, &self.scratch_text);
        let runs = self.runs.replace(old_runs, &self.scratch_runs);
        let mut flags = source.flags & !NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB;
        if runs.len() > 1 {
            flags |= NV_PARAGRAPH_FLAG_MULTI_STYLE;
        }
        let full_text_off = if in_store { ArenaOffset(text.off() + display_len) } else { source.text_off };
        self.spans[slot] = NvParagraphSpan {
            text_off: ArenaOffset(text.off()),
            text_len: ByteLen(display_len),
            full_text_off,
            full_text_len: source.text_len,
            run_off: ParagraphRunIndex(runs.off()),
            run_len: ParagraphRunCount(runs.len()),
            flags,
            ..source
        };
        self.meta[slot].display = Some(Display { source, text, runs });
        self.bump_content_epoch();
        self.record_paint_dirty(source.owner_node_id);
    }

    /// Republishes `slot`'s full text if a cut was applied. Returns `true` when it was.
    pub(super) fn restore_display(&mut self, slot: usize) -> bool {
        let Some(display) = self.meta[slot].display.take() else {
            return false;
        };
        self.spans[slot] = display.source;
        self.text.free(display.text);
        self.runs.free(display.runs);
        self.bump_content_epoch();
        self.record_paint_dirty(display.source.owner_node_id);
        true
    }
}

/// Measured fit of one paragraph view.
struct Probe {
    fits: bool,
    unclamped: (f32, f32),
    clamped: (f32, f32),
}

/// Whether `view` fits `view.max_lines` lines at `width`: its unclamped height equals its
/// clamped height (no line past the clamp), and a non-wrapping line is no wider than `width`.
fn probe(measurer: &dyn TextMeasurer, view: &NvTextParagraphView, width: f32, wraps: bool) -> Probe {
    let max_width = wraps.then_some(width);
    let unclamped = measurer.measure_paragraph(&NvTextParagraphView { max_lines: 0, ..*view }, max_width);
    let clamped = measurer.measure_paragraph(view, max_width);
    let fits = unclamped.1 <= clamped.1 + HEIGHT_EPS && (wraps || unclamped.0 <= width + WIDTH_EPS);
    Probe { fits, unclamped, clamped }
}

/// `runs` cut to the first `kept` bytes, then a `token_len`-byte run styled like the last
/// visible kept run (or the first run when nothing is kept), into `out`.
fn cut_runs(runs: &[NvTextRun], kept: usize, token_len: usize, out: &mut Vec<NvTextRun>) {
    out.clear();
    let kept32 = kept as u32;
    for run in runs {
        let start = run.text_off.raw();
        if start >= kept32 {
            break;
        }
        let end = start.saturating_add(run.text_len.raw()).min(kept32);
        out.push(NvTextRun { text_len: ByteLen(end - start), ..*run });
    }
    if token_len == 0 {
        return;
    }
    let style = out
        .iter()
        .rev()
        .find(|r| r.text_len.raw() > 0 && !r.run_flags.contains(TextRunFlags::HIDDEN))
        .or_else(|| runs.first())
        .copied();
    if let Some(style) = style {
        out.push(NvTextRun {
            text_off: ArenaOffset(kept32),
            text_len: ByteLen(token_len as u32),
            run_flags: TextRunFlags(style.run_flags.raw() & !TextRunFlags::HIDDEN.raw()),
            ..style
        });
    }
}

/// The largest `i < end` with `fits(i)`, for a predicate that is `true` up to some index and
/// `false` after, starting near `guess`: gallops outward then bisects, so a cut close to the
/// previous one costs a few probes. `None` when even `fits(0)` is `false`.
fn gallop_last_true(guess: usize, end: usize, fits: &mut impl FnMut(usize) -> bool) -> Option<usize> {
    if end == 0 {
        return None;
    }
    let guess = guess.min(end - 1);
    // Invariant once bracketed: `fits(lo)` (or `lo == None`), `!fits(hi)` (or `hi == end`).
    let (mut lo, mut hi);
    if fits(guess) {
        lo = Some(guess);
        hi = end;
        let mut step = 1;
        while let Some(l) = lo {
            let next = l + step;
            if next >= end {
                break;
            }
            if fits(next) {
                lo = Some(next);
                step *= 2;
            } else {
                hi = next;
                break;
            }
        }
    } else {
        hi = guess;
        lo = None;
        let mut step = 1;
        loop {
            let Some(next) = hi.checked_sub(step) else {
                if hi > 0 && fits(0) {
                    lo = Some(0);
                }
                break;
            };
            if fits(next) {
                lo = Some(next);
                break;
            }
            hi = next;
            step *= 2;
        }
    }
    let mut l = lo?;
    while hi - l > 1 {
        let mid = l + (hi - l) / 2;
        if fits(mid) {
            l = mid;
        } else {
            hi = mid;
        }
    }
    Some(l)
}

#[cfg(test)]
mod tests {
    use super::gallop_last_true;

    #[test]
    fn gallop_finds_the_last_true_index_from_any_guess() {
        for end in 0..40usize {
            for answer in 0..=end {
                // `fits(i)` for `i < answer`; `answer == 0` means nothing fits.
                for guess in 0..end.max(1) {
                    let mut calls = 0;
                    let got = gallop_last_true(guess, end, &mut |i| {
                        calls += 1;
                        assert!(i < end, "probe {i} out of 0..{end}");
                        i < answer
                    });
                    let want = answer.checked_sub(1).filter(|_| end > 0);
                    assert_eq!(got, want, "end {end} answer {answer} guess {guess}");
                    assert!(calls <= 2 * (usize::BITS - end.leading_zeros()) as usize + 2, "{calls} probes");
                }
            }
        }
    }
}
