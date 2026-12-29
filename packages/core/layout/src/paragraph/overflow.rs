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
    key: u64,
    cut: Option<u32>,
    width: f32,
    inset_left: f32,
    inset_top: f32,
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

    /// Records the `(left, top)` padding+border insets used for `text-overflow` cuts on `slot`.
    #[inline]
    pub fn set_overflow_content_insets(&mut self, slot: u32, left: f32, top: f32) {
        if let Some(meta) = self.meta.get_mut(slot as usize) {
            meta.cut.inset_left = if left.is_finite() { left.max(0.0) } else { 0.0 };
            meta.cut.inset_top = if top.is_finite() { top.max(0.0) } else { 0.0 };
        }
    }
    /// Returns `(inset_left, inset_top, content_width)` from the last overflow cut of `id`.
    #[inline]
    pub fn last_overflow_content_box(&self, id: NodeId) -> Option<(f32, f32, f32)> {
        let memo = self.meta.get(self.paragraph_slot(id)? as usize)?.cut;
        (memo.key != 0 && memo.width.is_finite()).then_some((memo.inset_left, memo.inset_top, memo.width))
    }
    /// Returns the content width from the last computed overflow cut of `id`.
    #[inline]
    pub fn last_overflow_content_width(&self, id: NodeId) -> Option<f32> {
        self.last_overflow_content_box(id).map(|(_, _, w)| w)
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
            TextOverflow::Token => store.text_res(meta.overflow.token),
        };
        let mut h = Xxh64Hasher::new(0x5452_554E_4341_5445);
        h.update_u64(meta.layout_hash);
        h.update_u32(width.to_bits());
        h.update(token.as_bytes());
        let key = h.digest() | 1;
        let cut = if meta.cut.key == key {
            self.meta[slot].cut.width = width;
            meta.cut.cut
        } else {
            let cut = self.measure_cut(store, measurer, slot, source, width, token, meta.cut.cut);
            self.meta[slot].cut = CutMemo {
                key, cut, width, inset_left: meta.cut.inset_left, inset_top: meta.cut.inset_top,
            };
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
        let wraps = super::measure::paragraph_wraps_with(source.white_space, source.text_wrap);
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
        .find(|r| {
            r.text_len.raw() > 0
                && !r.run_flags.contains(TextRunFlags::HIDDEN)
                && !r.run_flags.contains(TextRunFlags::PLACEHOLDER)
        })
        .or_else(|| {
            runs.iter()
                .find(|r| !r.run_flags.contains(TextRunFlags::PLACEHOLDER))
        })
        .copied();
    if let Some(style) = style {
        out.push(NvTextRun {
            text_off: ArenaOffset(kept32),
            text_len: ByteLen(token_len as u32),
            run_flags: TextRunFlags(
                style.run_flags.raw() & !(TextRunFlags::HIDDEN.raw() | TextRunFlags::PLACEHOLDER.raw()),
            ),
            ..style
        });
    } else if let Some(first) = runs.first() {
        // Paragraph contained only placeholder runs: synthesize a genuine text ellipsis run.
        out.push(NvTextRun {
            text_off: ArenaOffset(kept32),
            text_len: ByteLen(token_len as u32),
            node_id: first.node_id,
            color: 0xFF00_0000,
            font_size: 16.0,
            font_weight: 400,
            line_height_unit: nativeview_abi::NV_LINE_HEIGHT_AUTO,
            run_flags: TextRunFlags::EMPTY,
            ..NvTextRun::default()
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

#[derive(Clone, Copy)]
enum HeuristicTok {
    Word { w: f32, h: f32, nowrap: bool },
    Space { w: f32, h: f32 },
    Break { h: f32 },
    Widget { id: nativeview_abi::NodeId, w: f32, h: f32, va: nativeview_tables::tables::VerticalAlign },
}
#[derive(Default)]
struct HeuristicPlaceholderScratch {
    tokens: Vec<HeuristicTok>,
    lines: Vec<(f32, f32, usize, usize)>,
    widgets: Vec<(nativeview_abi::NodeId, f32, f32, f32, nativeview_tables::tables::VerticalAlign)>,
}
thread_local! {
    static HEURISTIC_PLACEHOLDER_SCRATCH: std::cell::RefCell<HeuristicPlaceholderScratch> =
        std::cell::RefCell::new(HeuristicPlaceholderScratch::default());
}

pub(crate) fn heuristic_measure_paragraph_placeholders(view: &NvTextParagraphView, max_width: Option<f32>) -> (f32, f32) {
    heuristic_layout_paragraph_placeholders_opt(view, max_width, None)
}
/// Measures a paragraph containing inline placeholders and writes their rects into `out`.
pub fn heuristic_layout_paragraph_placeholders(view: &NvTextParagraphView, max_width: Option<f32>, out: &mut Vec<crate::measure::PlaceholderLayout>) -> (f32, f32) {
    heuristic_layout_paragraph_placeholders_opt(view, max_width, Some(out))
}

fn heuristic_layout_paragraph_placeholders_opt(
    view: &NvTextParagraphView,
    max_width: Option<f32>,
    mut out: Option<&mut Vec<crate::measure::PlaceholderLayout>>,
) -> (f32, f32) {
    use nativeview_abi::NV_BASE_DIR_RTL;
    use nativeview_tables::tables::{TextAlign, TextWrap, VerticalAlign};
    use super::measure::{line_align_offset, paragraph_runs, paragraph_text_str, paragraph_wraps_with, run_metrics, run_text_slice};

    if let Some(buf) = out.as_deref_mut() { buf.clear(); }
    let (text, runs) = (paragraph_text_str(view), paragraph_runs(view));
    if runs.is_empty() { return (0.0, 0.0); }
    HEURISTIC_PLACEHOLDER_SCRATCH.with(|cell| {
        let mut sc = cell.borrow_mut();
        sc.tokens.clear();
        let (mut fallback_text_h, mut fallback_any_h) = (0.0f32, 0.0f32);
        let mut prev_ch = None::<char>;
        for run in runs {
            if run.run_flags.contains(TextRunFlags::PLACEHOLDER) {
                let w = if run.font_size.is_finite() && run.font_size > 0.0 { run.font_size } else { 0.0 };
                let h = if run.line_height.is_finite() && run.line_height > 0.0 { run.line_height } else { 0.0 };
                fallback_any_h = fallback_any_h.max(h);
                sc.tokens.push(HeuristicTok::Widget {
                    id: run.node_id, w, h, va: VerticalAlign::from_word(u32::from(run.line_height_unit)),
                });
                prev_ch = None;
                continue;
            }
            let (char_w, lh) = run_metrics(run);
            fallback_text_h = fallback_text_h.max(lh);
            fallback_any_h = fallback_any_h.max(lh);
            let nowrap = run.run_flags.contains(TextRunFlags::NOWRAP);
            let (mut word_w, mut word_h, mut word_nw) = (0.0f32, lh, nowrap);
            for ch in run_text_slice(text, run).chars() {
                if ch == '\n' {
                    if word_w > 0.0 { sc.tokens.push(HeuristicTok::Word { w: word_w, h: word_h, nowrap: word_nw }); word_w = 0.0; }
                    sc.tokens.push(HeuristicTok::Break { h: lh }); prev_ch = None;
                } else if ch.is_whitespace() && !matches!(ch, '\u{00A0}' | '\u{202F}' | '\u{2007}' | '\u{FEFF}') {
                    if word_w > 0.0 { sc.tokens.push(HeuristicTok::Word { w: word_w, h: word_h, nowrap: word_nw }); word_w = 0.0; }
                    sc.tokens.push(HeuristicTok::Space { w: char_w, h: lh }); prev_ch = None;
                } else {
                    if word_w == 0.0 && prev_ch.is_some_and(|p| !crate::text_layout::cjk_break::can_break_between(p, ch))
                        && let Some(HeuristicTok::Word { w, h, nowrap: nw }) = sc.tokens.last().copied()
                    {
                        sc.tokens.pop(); word_w = w; word_h = h.max(lh); word_nw = nw || nowrap;
                    } else if word_w > 0.0 && prev_ch.is_some_and(|p| crate::text_layout::cjk_break::can_break_between(p, ch)) {
                        sc.tokens.push(HeuristicTok::Word { w: word_w, h: word_h, nowrap: word_nw });
                        (word_w, word_h, word_nw) = (0.0, lh, nowrap);
                    }
                    word_w += char_w;
                    if !crate::text_layout::cjk_tables::is_combining_or_variation_selector(ch) { prev_ch = Some(ch); }
                }
            }
            if word_w > 0.0 { sc.tokens.push(HeuristicTok::Word { w: word_w, h: word_h, nowrap: word_nw }); }
        }
        let fallback_h = if fallback_text_h > 0.0 { fallback_text_h } else { fallback_any_h };
        let para_wraps = paragraph_wraps_with(view.white_space, view.text_wrap);
        let text_wrap = TextWrap::from_word(u32::from(view.text_wrap));
        let effective_mw = if para_wraps { max_width.filter(|w| w.is_finite()) } else { None };
        if let Some(mw) = effective_mw && mw <= 0.0 {
            let (mut max_w, mut total_h, mut lines, mut y) = (0.0f32, 0.0f32, 0u32, 0.0f32);
            for &tok in &sc.tokens {
                match tok {
                    HeuristicTok::Word { w, h, .. } => {
                        max_w = max_w.max(w);
                        if view.max_lines == 0 || lines < view.max_lines { total_h += h; y += h; lines += 1; }
                    }
                    HeuristicTok::Widget { id, w, h, .. } => {
                        max_w = max_w.max(w);
                        if let Some(buf) = out.as_deref_mut() {
                            buf.push(crate::measure::PlaceholderLayout { node_id: id, x: 0.0, y, width: w, height: h });
                        }
                        if view.max_lines == 0 || lines < view.max_lines { total_h += h; y += h; lines += 1; }
                    }
                    HeuristicTok::Break { h } if view.max_lines == 0 || lines < view.max_lines => { total_h += h; y += h; lines += 1; }
                    _ => {}
                }
            }
            return (max_w, total_h.max(fallback_h));
        }

        let HeuristicPlaceholderScratch { tokens, lines, widgets } = &mut *sc;
        let mut layout_at = |limit: Option<f32>, clamp: bool, mut out_places: Option<&mut Vec<crate::measure::PlaceholderLayout>>| -> (f32, f32, usize, f32, f32) {
            if let Some(buf) = out_places.as_deref_mut() { buf.clear(); }
            lines.clear();
            widgets.clear();
            let eps = limit.map_or(0.0, |mw| (mw * 1e-5).max(1e-5));
            let (mut cur_w, mut cur_h, mut w_start, mut after_soft) = (0.0f32, 0.0f32, 0usize, false);
            for &tok in tokens.iter() {
                match tok {
                    HeuristicTok::Break { h } => {
                        lines.push((cur_w, cur_h.max(h), w_start, widgets.len()));
                        (cur_w, cur_h, w_start, after_soft) = (0.0, 0.0, widgets.len(), false);
                    }
                    HeuristicTok::Space { w, h } => {
                        if after_soft && cur_w == 0.0 && limit.is_some() { continue; }
                        cur_w += w; cur_h = cur_h.max(h); after_soft = false;
                    }
                    HeuristicTok::Word { w, h, nowrap } => {
                        if !nowrap && let Some(mw) = limit && cur_w > 0.0 && cur_w + w > mw + eps {
                            lines.push((cur_w, cur_h.max(fallback_h), w_start, widgets.len()));
                            (cur_w, cur_h, w_start) = (0.0, 0.0, widgets.len());
                        }
                        cur_w += w; cur_h = cur_h.max(h); after_soft = false;
                    }
                    HeuristicTok::Widget { id, w, h, va } => {
                        if let Some(mw) = limit && cur_w > 0.0 && cur_w + w > mw + eps {
                            lines.push((cur_w, cur_h.max(fallback_h), w_start, widgets.len()));
                            (cur_w, cur_h, w_start) = (0.0, 0.0, widgets.len());
                        }
                        widgets.push((id, cur_w, w, h, va));
                        cur_w += w; cur_h = cur_h.max(h); after_soft = false;
                    }
                }
            }
            if cur_w > 0.0 || w_start < widgets.len() || lines.is_empty() {
                lines.push((cur_w, cur_h.max(fallback_h), w_start, widgets.len()));
            }
            let full_count = lines.len();
            let (prev_w, last_w) = if full_count >= 2 { (lines[full_count - 2].0, lines[full_count - 1].0) } else { (0.0, lines[0].0) };
            let used = if clamp && view.max_lines > 0 { full_count.min(view.max_lines as usize) } else { full_count };
            let max_w = lines.iter().take(used).fold(0.0f32, |a, &(lw, ..)| a.max(lw));
            let box_w = effective_mw.or(limit).map_or(max_w, |mw| mw.max(max_w));
            let rtl = view.base_direction == NV_BASE_DIR_RTL;
            let align = match TextAlign::from_word(u32::from(view.text_align)) {
                TextAlign::Start => if rtl { TextAlign::Right } else { TextAlign::Left },
                TextAlign::End => if rtl { TextAlign::Left } else { TextAlign::Right },
                other => other,
            };
            let mut y = 0.0f32;
            for &(lw, lh, ws, we) in lines.iter().take(used) {
                if let Some(buf) = out_places.as_deref_mut() {
                    let align_x = line_align_offset(align, box_w, lw);
                    for &(nid, wx, ww, wh, va) in &widgets[ws..we] {
                        let x = if rtl { align_x + (lw - wx - ww).max(0.0) } else { align_x + wx };
                        let wy = match va {
                            VerticalAlign::Top | VerticalAlign::TextTop | VerticalAlign::Super => y,
                            VerticalAlign::Bottom | VerticalAlign::TextBottom | VerticalAlign::Sub => y + (lh - wh).max(0.0),
                            VerticalAlign::Middle => y + (lh - wh).max(0.0) * 0.5,
                            VerticalAlign::Baseline => (y + lh * 0.85 - wh).clamp(y, y + (lh - wh).max(0.0)),
                        };
                        buf.push(crate::measure::PlaceholderLayout { node_id: nid, x, y: wy, width: ww, height: wh });
                    }
                }
                y += lh;
            }
            (limit.map_or(max_w, |mw| max_w.min(mw)).max(1.0), y.max(fallback_h), full_count, prev_w, last_w)
        };

        let (base_w, base_h, full_lines, prev_w, last_w) = layout_at(effective_mw, true, out.as_deref_mut());
        if let Some(mw) = effective_mw && mw > 1.0 {
            if text_wrap == TextWrap::Balance && (2..=6).contains(&full_lines) {
                let (mut lo, mut hi) = ((mw * 0.25).max(1.0), mw);
                for _ in 0..8 {
                    let mid = 0.5 * (lo + hi);
                    if layout_at(Some(mid), false, None).2 <= full_lines { hi = mid; } else { lo = mid; }
                }
                let (bw, bh, ..) = layout_at(Some(hi), true, out);
                return (bw.min(mw), bh);
            } else if text_wrap == TextWrap::Pretty && (2..=128).contains(&full_lines) && prev_w > 1.0 && last_w < prev_w * 0.35 {
                let (mut best_w, mut best_last) = (mw, last_w);
                for frac in [0.95f32, 0.90, 0.85, 0.80, 0.75, 0.70] {
                    let cand = (mw * frac).max(1.0);
                    let (_, _, n, pw, lw) = layout_at(Some(cand), false, None);
                    if n < 2 || n > full_lines { break; }
                    if pw > 0.0 && lw > best_last { best_last = lw; best_w = cand; if lw >= pw * 0.35 { break; } }
                }
                if best_w < mw { let (pw, ph, ..) = layout_at(Some(best_w), true, out); return (pw.min(mw), ph); }
            }
        }
        (base_w, base_h)
    })
}

#[cfg(test)]
mod tests {
    use super::gallop_last_true;

    #[test]
    fn gallop_finds_the_last_true_index_from_any_guess() {
        for end in 0..40usize {
            for answer in 0..=end {
                for guess in 0..end.max(1) {
                    let mut calls = 0;
                    let got = gallop_last_true(guess, end, &mut |i| { calls += 1; assert!(i < end); i < answer });
                    assert_eq!(got, answer.checked_sub(1).filter(|_| end > 0), "end {end} answer {answer} guess {guess}");
                    assert!(calls <= 2 * (usize::BITS - end.leading_zeros()) as usize + 2, "{calls} probes");
                }
            }
        }
    }
}
