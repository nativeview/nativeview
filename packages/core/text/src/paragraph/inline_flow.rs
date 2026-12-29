//! Mixed inline text + embedded widget placeholder (`TextRunFlags::PLACEHOLDER` /
//! `Display::InlineBlock` / `Display::InlineFlex`) paragraph layout, shaping, hit-testing,
//! and `TextLayout` extraction for [`CosmicTextEngine`].
//!
//! Uses ONE shared cached atom/line/visual-placement model across layout, shaping, hit-testing,
//! inline bounds, and selection/find-in-page highlights, with canonical wrap width, `unicode-bidi`
//! per-paragraph levels, grapheme-cluster emergency breaking, preserved glyph `x_offset`/`y_offset`,
//! hard-break newline advancement, and zero-allocation warm cache hits.

use cosmic_text::{Align, Buffer, Metrics, Shaping, Wrap};
use nativeview_abi::{ColorRgba, NodeId, NvTextParagraphView, NvTextRun, TextRunFlags, Xxh64Hasher};
use nativeview_compositor::SceneParagraph;
use nativeview_engine::editing::grapheme_boundaries_into;
use nativeview_engine::LayoutRect;
use nativeview_layout::{
    paragraph_run_features, paragraph_run_variations, paragraph_runs, paragraph_text_str,
    paragraph_wraps_with, run_font_family, run_line_height_points, run_text_slice,
    PlaceholderLayout, TextCluster, TextLayout, TextLine,
};
use nativeview_tables::tables::{
    OverflowWrap, TextDecoration, TextDecorationStyle, VerticalAlign, WordBreak,
};

use super::inline_flow_break::{
    break_with_text_wrap, place_lines, resolve_bidi_for_text, BreakScratch, FlowAtom, FlowLine,
    FlowLineItem, PlacedAtom, ShapedAtomCluster, ShapedAtomGlyph,
};
use super::{run_attrs, ParagraphGlyph, ShapedParagraph, TextDecorStroke};
use crate::cache::{
    canonical_f32, is_min_content_probe, line_height_for, sanitize_font_size, sanitize_wrap_width,
    MIN_CONTENT_PROBE_WIDTH,
};
use crate::fallback::FontSystemSlot;
use crate::CosmicTextEngine;

pub(crate) struct CachedInlineFlow {
    font_epoch: u64,
    wrap_w_bits: u32,
    box_w_bits: u32,
    min_content: bool,
    text_len: usize,
    run_count: usize,
    has_glyphs: bool,
    has_clusters: bool,
    atoms: Vec<FlowAtom>,
    lines: Vec<FlowLine>,
    placed: Vec<PlacedAtom>,
    fallback_h: f32,
}

impl CachedInlineFlow {
    fn estimated_bytes(&self) -> usize {
        let mut bytes = std::mem::size_of::<Self>()
            + self.atoms.capacity() * std::mem::size_of::<FlowAtom>()
            + self.lines.capacity() * std::mem::size_of::<FlowLine>()
            + self.placed.capacity() * std::mem::size_of::<PlacedAtom>();
        for a in &self.atoms {
            if let FlowAtom::Text { glyphs, clusters, .. } = a {
                bytes += glyphs.capacity() * std::mem::size_of::<ShapedAtomGlyph>()
                    + clusters.capacity() * std::mem::size_of::<ShapedAtomCluster>();
            }
        }
        bytes.max(64)
    }
}

#[derive(Default)]
pub(crate) struct InlineFlowScratch {
    para_text: String,
    run_seg_starts: Vec<usize>,
    bidi_levels: Vec<u8>,
    para_levels: Vec<u8>,
    grapheme_bounds: Vec<usize>,
    buf_slot: Option<(f32, f32, crate::ShapedText)>,
    break_scratch: BreakScratch,
    items: Vec<FlowLineItem>,
}

#[inline]
fn canonical_placeholder_wrap_w(wraps: bool, max_width: Option<f32>, min_content: bool) -> Option<f32> {
    if !wraps { None }
    else if min_content { Some(MIN_CONTENT_PROBE_WIDTH) }
    else { sanitize_wrap_width(max_width) }
}

fn hash_inline_flow_key(
    view: &NvTextParagraphView,
    font_epoch: u64,
    wrap_w: Option<f32>,
    box_w_override: Option<f32>,
    min_content: bool,
) -> u64 {
    let (text, runs) = (paragraph_text_str(view), paragraph_runs(view));
    let mut h = Xxh64Hasher::new(0x494E_4C46);
    h.update_u64(font_epoch);
    h.update(text.as_bytes());
    h.update(&[0xFF]);
    h.update_u32(view.max_lines);
    h.update(&[
        view.text_align, view.white_space, view.word_break, view.overflow_wrap,
        view.base_direction, view.text_wrap, view.flags, u8::from(min_content),
    ]);
    h.update_u32(wrap_w.map_or(u32::MAX, |w| canonical_f32(w).to_bits()));
    h.update_u32(box_w_override.map_or(u32::MAX, |w| canonical_f32(w).to_bits()));
    for r in runs {
        h.update_u32(r.text_off.raw());
        h.update_u32(r.text_len.raw());
        h.update_u32(r.node_id.raw());
        h.update_u32(r.font_size.to_bits());
        h.update_u32(r.letter_spacing.to_bits());
        h.update_u32(r.line_height.to_bits());
        h.update(&r.font_weight.to_le_bytes());
        h.update(&[r.line_height_unit, r.font_style, r.run_flags.0]);
        if r.font_family_len.raw() > 0 {
            h.update(run_font_family(view, r).as_bytes());
            h.update(&[0xFE]);
        }
        for ax in paragraph_run_variations(view, r).iter().chain(paragraph_run_features(view, r)) {
            h.update_u32(ax.tag);
            h.update_u32(ax.value.to_bits());
        }
    }
    h.digest()
}

#[allow(clippy::too_many_arguments)]
fn shape_atom_slice(
    font_system: &mut FontSystemSlot,
    view: &NvTextParagraphView,
    run: &NvTextRun,
    run_idx: usize,
    slice: &str,
    collect_glyphs: bool,
    collect_clusters: bool,
    buf_slot: &mut Option<(f32, f32, crate::ShapedText)>,
) -> (f32, f32, f32, Vec<ShapedAtomGlyph>, Vec<ShapedAtomCluster>) {
    let fs = sanitize_font_size(run.font_size);
    let lh = run_line_height_points(run).unwrap_or_else(|| line_height_for(fs));
    let reuse = buf_slot
        .as_ref()
        .is_some_and(|&(bfs, blh, _)| bfs.to_bits() == fs.to_bits() && blh.to_bits() == lh.to_bits());
    if !reuse {
        let mut b = Buffer::new_empty(Metrics::new(fs, lh));
        b.set_wrap(Wrap::None);
        b.set_size(None, None);
        *buf_slot = Some((fs, lh, crate::ShapedText::new(b)));
    }
    let Some((_, _, buf)) = buf_slot.as_mut() else {
        return (0.0, lh, fs * 0.85, Vec::<ShapedAtomGlyph>::new(), Vec::<ShapedAtomCluster>::new());
    };
    let attrs = run_attrs(font_system, view, run, run_idx);
    buf.source.set_rich_text([(slice, attrs.clone())], &attrs, Shaping::Advanced, Some(Align::Left));
    buf.shape(font_system, Some(view));
    let (mut w, mut h, mut baseline) = (0.0f32, lh, fs * 0.85);
    let mut glyphs = Vec::<ShapedAtomGlyph>::new();
    let mut clusters = Vec::<ShapedAtomCluster>::new();
    if let Some(lr) = buf.layout_runs().next() {
        w = if lr.line_w.is_finite() { lr.line_w } else { 0.0 };
        h = if lr.line_height.is_finite() && lr.line_height > 0.0 { lr.line_height } else { lh };
        baseline = if lr.line_y.is_finite() { lr.line_y } else { baseline };
        if collect_glyphs {
            glyphs.extend(lr.glyphs.iter().map(|g| ShapedAtomGlyph {
                font_id: g.font_id, glyph_id: g.glyph_id, font_size: g.font_size,
                x: g.x, x_offset: g.x_offset, y: g.y, y_offset: g.y_offset,
            }));
        }
        if collect_clusters {
            for (gi, g) in lr.glyphs.iter().enumerate() {
                let (rs, re, gx, gw) = (g.start as u32, g.end as u32, g.x, g.w.max(0.0));
                let g_end = (gi + 1) as u32;
                match clusters.last_mut() {
                    Some(c) if c.rel_start == rs && c.rel_end == re => {
                        if c.w == 0.0 { (c.x, c.w) = (gx, gw); }
                        else if gw > 0.0 {
                            let r = (c.x + c.w).max(gx + gw);
                            c.x = c.x.min(gx);
                            c.w = r - c.x;
                        }
                        c.glyph_end = g_end;
                    }
                    _ => clusters.push(ShapedAtomCluster {
                        rel_start: rs, rel_end: re, x: gx, w: gw,
                        glyph_start: gi as u32, glyph_end: g_end,
                    }),
                }
            }
        }
    }
    (w, h, baseline, glyphs, clusters)
}

#[inline]
fn is_breakable_space(ch: char) -> bool {
    ch.is_whitespace() && !matches!(ch, '\u{00A0}' | '\u{202F}' | '\u{2007}' | '\u{FEFF}')
}

#[inline]
fn is_cjk_base(ch: char) -> bool {
    matches!(ch as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF)
}

fn tokenize_paragraph(
    font_system: &mut FontSystemSlot,
    view: &NvTextParagraphView,
    collect_glyphs: bool,
    collect_clusters: bool,
    scratch: &mut InlineFlowScratch,
) -> (Vec<FlowAtom>, f32, bool) {
    let (full_text, runs) = (paragraph_text_str(view), paragraph_runs(view));
    let _ = font_system.ensure_fonts_for_text(full_text, "");
    for r in runs {
        let fam = run_font_family(view, r);
        if !fam.is_empty() { let _ = font_system.ensure_fonts_for_text("", fam); }
    }
    // Build contiguous paragraph string for UAX #9 BiDi analysis (placeholders are U+FFFC ON).
    scratch.para_text.clear();
    scratch.run_seg_starts.clear();
    scratch.run_seg_starts.reserve(runs.len());
    for run in runs {
        scratch.run_seg_starts.push(scratch.para_text.len());
        if run.run_flags.contains(TextRunFlags::PLACEHOLDER) { scratch.para_text.push('\u{FFFC}'); }
        else { scratch.para_text.push_str(run_text_slice(full_text, run)); }
    }
    let default_rtl = resolve_bidi_for_text(
        &scratch.para_text, view.base_direction, &mut scratch.bidi_levels, &mut scratch.para_levels,
    );
    let wb = WordBreak::from_word(u32::from(view.word_break));
    let ow = OverflowWrap::from_word(u32::from(view.overflow_wrap));
    let (break_all, cjk_breaks) = (wb == WordBreak::BreakAll, wb != WordBreak::KeepAll);
    let allow_cluster_fallback = matches!(wb, WordBreak::BreakWord) || ow != OverflowWrap::Normal;

    let mut atoms = Vec::with_capacity(runs.len() * 4);
    let (mut fallback_text_h, mut fallback_any_h) = (0.0f32, 16.0f32);
    let mut prev_ended_mid_word = false;

    for (run_idx, run) in runs.iter().enumerate() {
        let run_start = run.text_off.0 as usize;
        let run_end = (run_start + run.text_len.0 as usize).min(full_text.len());
        let seg_base = scratch.run_seg_starts[run_idx];
        if run.run_flags.contains(TextRunFlags::PLACEHOLDER) {
            let w = if run.font_size.is_finite() && run.font_size > 0.0 { run.font_size } else { 0.0 };
            let h = if run.line_height.is_finite() && run.line_height > 0.0 { run.line_height } else { 0.0 };
            fallback_any_h = fallback_any_h.max(h);
            atoms.push(FlowAtom::Placeholder {
                node_id: run.node_id, byte_start: run_start, byte_end: run_end, w, h,
                va: VerticalAlign::from_word(u32::from(run.line_height_unit)),
                hidden: run.run_flags.contains(TextRunFlags::HIDDEN),
                bidi_level: scratch.bidi_levels.get(seg_base).copied().unwrap_or(u8::from(default_rtl)),
                para_level: scratch.para_levels.get(seg_base).copied().unwrap_or(u8::from(default_rtl)),
            });
            prev_ended_mid_word = false;
            continue;
        }
        let fs = sanitize_font_size(run.font_size);
        let lh = run_line_height_points(run).unwrap_or_else(|| line_height_for(fs));
        fallback_text_h = fallback_text_h.max(lh);
        fallback_any_h = fallback_any_h.max(lh);
        let nowrap = run.run_flags.contains(TextRunFlags::NOWRAP);
        let slice = run_text_slice(full_text, run);
        if slice.is_empty() { continue; }
        grapheme_boundaries_into(slice, &mut scratch.grapheme_bounds);
        let mut gi = 0usize;
        while gi + 1 < scratch.grapheme_bounds.len() {
            let (g_start, g_end) = (scratch.grapheme_bounds[gi], scratch.grapheme_bounds[gi + 1]);
            let cluster = &slice[g_start..g_end];
            let bidi_level = scratch.bidi_levels.get(seg_base + g_start).copied().unwrap_or(u8::from(default_rtl));
            let para_level = scratch.para_levels.get(seg_base + g_start).copied().unwrap_or(u8::from(default_rtl));
            if cluster == "\n" || cluster == "\r\n" {
                let asc = (fs * 0.85).min(lh);
                atoms.push(FlowAtom::HardBreak {
                    byte_end: run_start + g_end, h: lh, ascent: asc, descent: (lh - asc).max(0.0), para_level,
                });
                prev_ended_mid_word = false;
                gi += 1;
                continue;
            }
            let first_ch = cluster.chars().next().unwrap_or(' ');
            let is_space = is_breakable_space(first_ch);
            let mut end_gi = gi + 1;
            let cjk_single = !is_space && cjk_breaks && is_cjk_base(first_ch);
            if !break_all && !cjk_single {
                while end_gi + 1 < scratch.grapheme_bounds.len() {
                    let (ns, ne) = (scratch.grapheme_bounds[end_gi], scratch.grapheme_bounds[end_gi + 1]);
                    let nc = &slice[ns..ne];
                    if nc == "\n" || nc == "\r\n" { break; }
                    if scratch.bidi_levels.get(seg_base + ns).copied().unwrap_or(bidi_level) != bidi_level { break; }
                    let nch = nc.chars().next().unwrap_or(' ');
                    if is_breakable_space(nch) != is_space || (!is_space && cjk_breaks && is_cjk_base(nch)) { break; }
                    end_gi += 1;
                }
            }
            let (seg_start, seg_end) = (scratch.grapheme_bounds[gi], scratch.grapheme_bounds[end_gi]);
            let seg = &slice[seg_start..seg_end];
            let glued = !is_space && !break_all && !cjk_single && prev_ended_mid_word;
            let (w, h, baseline, glyphs, clusters) = shape_atom_slice(
                font_system, view, run, run_idx, seg, collect_glyphs,
                collect_clusters || allow_cluster_fallback, &mut scratch.buf_slot,
            );
            let ascent = baseline.clamp(0.0, h);
            atoms.push(FlowAtom::Text {
                run_idx, byte_start: run_start + seg_start, byte_end: run_start + seg_end,
                w, h, ascent, descent: (h - ascent).max(0.0), is_space, nowrap,
                glued_to_prev: glued, bidi_level, para_level, glyphs, clusters,
            });
            prev_ended_mid_word = !is_space && !cjk_single && !break_all;
            gi = end_gi;
        }
    }
    (atoms, if fallback_text_h > 0.0 { fallback_text_h } else { fallback_any_h }, default_rtl)
}

impl CosmicTextEngine {
    /// Looks up or builds cached inline-flow geometry and invokes `f` on it. Warm hits execute
    /// with zero HarfBuzz reshapes and zero heap allocations.
    #[allow(clippy::too_many_arguments)]
    fn with_cached_inline_flow<R>(
        &self,
        view: &NvTextParagraphView,
        wrap_w: Option<f32>,
        box_w_override: Option<f32>,
        min_content: bool,
        want_glyphs: bool,
        want_clusters: bool,
        f: impl FnOnce(&CachedInlineFlow) -> R,
    ) -> R {
        let epoch = self.font_epoch();
        let wrap_w_bits = wrap_w.map_or(u32::MAX, |w| canonical_f32(w).to_bits());
        let box_w_bits = box_w_override.map_or(u32::MAX, |w| canonical_f32(w).to_bits());
        let text_len = paragraph_text_str(view).len();
        let run_count = paragraph_runs(view).len();
        let key = hash_inline_flow_key(view, epoch, wrap_w, box_w_override, min_content);
        {
            let mut cache = self.inline_flow_cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = cache.get_mut(&key)
                && entry.font_epoch == epoch
                && entry.wrap_w_bits == wrap_w_bits
                && entry.box_w_bits == box_w_bits
                && entry.min_content == min_content
                && entry.text_len == text_len
                && entry.run_count == run_count
                && (!want_glyphs || entry.has_glyphs)
                && (!want_clusters || entry.has_clusters)
            {
                return f(entry);
            }
        }
        let mut scratch = {
            let mut slot = self.inline_flow_scratch.lock().unwrap_or_else(|e| e.into_inner());
            slot.take().unwrap_or_default()
        };
        let (collect_glyphs, collect_clusters) = (want_glyphs, want_clusters || want_glyphs);
        let (atoms, fallback_h, default_rtl) = {
            let mut fs = self.lock_font_system();
            let res = tokenize_paragraph(&mut fs, view, collect_glyphs, collect_clusters, &mut scratch);
            self.sync_loaded_font_count(&fs);
            res
        };
        let mut lines = Vec::new();
        break_with_text_wrap(
            &atoms, fallback_h, default_rtl, wrap_w, min_content, view,
            &mut scratch.break_scratch, &mut scratch.items, &mut lines,
        );
        let max_line_w = lines.iter().fold(0.0f32, |m, l| m.max(l.width));
        let box_w = box_w_override.map_or(max_line_w, |bw| bw.max(max_line_w));
        let mut placed = Vec::new();
        place_lines(&atoms, &scratch.items, &lines, box_w, view, &mut scratch.break_scratch, &mut placed);
        {
            let mut slot = self.inline_flow_scratch.lock().unwrap_or_else(|e| e.into_inner());
            *slot = Some(scratch);
        }
        let entry = CachedInlineFlow {
            font_epoch: epoch, wrap_w_bits, box_w_bits, min_content, text_len, run_count,
            has_glyphs: collect_glyphs, has_clusters: collect_clusters,
            atoms, lines, placed, fallback_h,
        };
        let res = f(&entry);
        if self.font_epoch() == epoch {
            let est_bytes = entry.estimated_bytes();
            let mut cache = self.inline_flow_cache.lock().unwrap_or_else(|e| e.into_inner());
            cache.insert(key, entry, est_bytes);
        }
        res
    }

    /// Lays out a placeholder-bearing paragraph at `max_width`, writing placed widget rects into
    /// `out` and returning the overall `(width, height)` of the paragraph.
    pub fn layout_placeholder_paragraph(
        &self,
        view: &NvTextParagraphView,
        max_width: Option<f32>,
        out: &mut Vec<PlaceholderLayout>,
    ) -> (f32, f32) {
        out.clear();
        if !self.has_system_fonts() {
            return nativeview_layout::heuristic_layout_paragraph_placeholders(view, max_width, out);
        }
        let wraps = paragraph_wraps_with(view.white_space, view.text_wrap);
        let effective_mw = max_width.filter(|_| wraps);
        let min_content = effective_mw.is_some_and(|w| is_min_content_probe(Some(w)));
        let wrap_w = canonical_placeholder_wrap_w(wraps, effective_mw, min_content);
        let box_w = max_width.filter(|w| w.is_finite() && *w > 0.0).map(canonical_f32);
        self.with_cached_inline_flow(view, wrap_w, box_w, min_content, false, false, |flow| {
            for p in &flow.placed {
                if let FlowAtom::Placeholder { node_id, w, h, .. } = flow.atoms[p.atom_idx] {
                    out.push(PlaceholderLayout { node_id, x: p.x, y: p.y, width: w, height: h });
                }
            }
            let max_line_w = flow.lines.iter().fold(0.0f32, |m, l| m.max(l.width));
            let total_h: f32 = flow.lines.iter().map(|l| l.height).sum();
            let ceiled_w = (max_line_w + 1.0).ceil().max(1.0);
            let final_w = if min_content { ceiled_w } else { wrap_w.map_or(ceiled_w, |mw| ceiled_w.min(mw)) };
            (final_w, total_h.max(flow.fallback_h).ceil())
        })
    }

    pub(super) fn shape_placeholder_paragraph(
        &self,
        para: &SceneParagraph,
        box_width: f32,
        out: &mut ShapedParagraph,
    ) -> bool {
        out.clear();
        if !self.has_system_fonts() { return false; }
        let view = para.as_view();
        let wraps = paragraph_wraps_with(view.white_space, view.text_wrap);
        let wrap_w = canonical_placeholder_wrap_w(wraps, Some(box_width), false);
        let box_w = (box_width.is_finite() && box_width > 0.0).then(|| canonical_f32(box_width));
        self.with_cached_inline_flow(&view, wrap_w, box_w, false, true, false, |flow| {
            for p in &flow.placed {
                let FlowAtom::Text { run_idx, glyphs, clusters, .. } = &flow.atoms[p.atom_idx] else { continue };
                let Some(run) = para.runs.get(*run_idx) else { continue };
                let hidden = run.run_flags.contains(TextRunFlags::HIDDEN);
                let (fg, bg) = (ColorRgba::from_u32(run.color), ColorRgba::from_u32(run.background));
                if !hidden && bg.a > 0 && p.w > 0.0 {
                    out.bg_rects.push((LayoutRect { x: p.x, y: p.line_top, width: p.w, height: p.line_height }, bg));
                }
                if !hidden && fg.a > 0 {
                    let vshift = -run.baseline_shift;
                    let mut emit_glyph = |g: &ShapedAtomGlyph| {
                        let gx = p.x + (g.x - p.atom_x_offset) + g.font_size * g.x_offset;
                        let gy = p.line_y + vshift + g.y - g.font_size * g.y_offset;
                        if gx.is_finite() && gy.is_finite() && g.font_size.is_finite() {
                            out.glyphs.push(ParagraphGlyph {
                                font_id: g.font_id, glyph_id: crate::GlyphId(g.glyph_id), font_size: g.font_size,
                                font_weight: crate::sanitize_font_weight(run.font_weight), color: fg, run_idx: *run_idx as u32, x: gx, y: gy,
                            });
                        }
                    };
                    if let Some((cs, ce)) = p.cluster_range {
                        let s = (cs as usize).min(clusters.len());
                        let e = (ce as usize).clamp(s, clusters.len());
                        for c in &clusters[s..e] {
                            let gs = (c.glyph_start as usize).min(glyphs.len());
                            let ge = (c.glyph_end as usize).clamp(gs, glyphs.len());
                            for g in &glyphs[gs..ge] { emit_glyph(g); }
                        }
                    } else {
                        for g in glyphs { emit_glyph(g); }
                    }
                    let fs = sanitize_font_size(run.font_size);
                    let thickness = (fs * 0.075).max(1.0);
                    let deco = TextDecoration::from_bits_truncate(run.text_decoration);
                    let style = TextDecorationStyle::from_word(u32::from(run.text_decoration_style));
                    if deco.contains(TextDecoration::UNDERLINE) && p.w > 0.0 {
                        out.decor_rects.push(TextDecorStroke {
                            rect: LayoutRect { x: p.x, y: p.line_y + vshift + (fs * 0.14).max(1.5), width: p.w, height: thickness },
                            color: fg, style,
                        });
                    }
                    if deco.contains(TextDecoration::OVERLINE) && p.w > 0.0 {
                        out.decor_rects.push(TextDecorStroke {
                            rect: LayoutRect { x: p.x, y: p.line_y + vshift - fs * 0.85, width: p.w, height: thickness },
                            color: fg, style,
                        });
                    }
                    if deco.contains(TextDecoration::LINE_THROUGH) && p.w > 0.0 {
                        out.decor_rects.push(TextDecorStroke {
                            rect: LayoutRect { x: p.x, y: p.line_y + vshift - fs * 0.30, width: p.w, height: thickness },
                            color: fg, style,
                        });
                    }
                }
                if para.is_run_focused(*run_idx) && p.w > 0.0 {
                    out.focus_rects.push(LayoutRect { x: (p.x - 1.0).max(0.0), y: p.line_top, width: p.w + 2.0, height: p.line_height });
                }
            }
        });
        true
    }

    pub(super) fn placeholder_text_layout(&self, para: &SceneParagraph, box_width: f32) -> TextLayout {
        let view = para.as_view();
        let wraps = paragraph_wraps_with(view.white_space, view.text_wrap);
        let wrap_w = canonical_placeholder_wrap_w(wraps, Some(box_width), false);
        let box_w = (box_width.is_finite() && box_width > 0.0).then(|| canonical_f32(box_width));
        self.with_cached_inline_flow(&view, wrap_w, box_w, false, false, true, |flow| {
            let mut layout = TextLayout::default();
            let (mut p_cursor, mut y, mut prev_end) = (0usize, 0.0f32, 0usize);
            for line in &flow.lines {
                let c_start = layout.clusters.len();
                let (mut l_start, mut l_end) = (usize::MAX, 0usize);
                while p_cursor < flow.placed.len() && flow.placed[p_cursor].line_top == y {
                    let p = &flow.placed[p_cursor];
                    match &flow.atoms[p.atom_idx] {
                        FlowAtom::Text { byte_start, byte_end, clusters, .. } if *byte_start < *byte_end => {
                            let slice = match p.cluster_range {
                                Some((cs, ce)) => {
                                    let s = (cs as usize).min(clusters.len());
                                    &clusters[s..(ce as usize).clamp(s, clusters.len())]
                                }
                                None => clusters.as_slice(),
                            };
                            if slice.is_empty() {
                                (l_start, l_end) = (l_start.min(*byte_start), l_end.max(*byte_end));
                                layout.clusters.push(TextCluster { start: *byte_start, end: *byte_end, x: p.x, width: p.w, rtl: p.rtl });
                            } else {
                                for c in slice {
                                    let cs = (*byte_start + c.rel_start as usize).min(*byte_end);
                                    let ce = (*byte_start + c.rel_end as usize).clamp(cs, *byte_end);
                                    (l_start, l_end) = (l_start.min(cs), l_end.max(ce));
                                    layout.clusters.push(TextCluster { start: cs, end: ce, x: p.x + (c.x - p.atom_x_offset), width: c.w, rtl: p.rtl });
                                }
                            }
                        }
                        FlowAtom::Placeholder { byte_start, byte_end, .. } if *byte_start < *byte_end => {
                            (l_start, l_end) = (l_start.min(*byte_start), l_end.max(*byte_end));
                            layout.clusters.push(TextCluster { start: *byte_start, end: *byte_end, x: p.x, width: p.w, rtl: p.rtl });
                        }
                        _ => {}
                    }
                    p_cursor += 1;
                }
                layout.clusters[c_start..].sort_by_key(|c| c.start);
                if l_start == usize::MAX { (l_start, l_end) = (prev_end, prev_end); }
                prev_end = line.hard_break_end.unwrap_or(l_end).max(l_end).max(prev_end);
                layout.lines.push(TextLine {
                    start: l_start, end: l_end, y, height: line.height.max(1.0),
                    rtl: line.para_rtl, clusters: c_start..layout.clusters.len(),
                });
                y += line.height;
            }
            if layout.lines.is_empty() { TextLayout::empty(flow.fallback_h) } else { layout }
        })
    }

    pub(super) fn hit_test_placeholder_paragraph(&self, view: &NvTextParagraphView, box_width: f32, lx: f32, ly: f32) -> Option<NodeId> {
        let runs = paragraph_runs(view);
        let wraps = paragraph_wraps_with(view.white_space, view.text_wrap);
        let wrap_w = canonical_placeholder_wrap_w(wraps, Some(box_width), false);
        let box_w = (box_width.is_finite() && box_width > 0.0).then(|| canonical_f32(box_width));
        self.with_cached_inline_flow(view, wrap_w, box_w, false, false, false, |flow| {
            for p in &flow.placed {
                if lx >= p.x && lx < p.x + p.w && ly >= p.y && ly < p.y + p.h {
                    return match flow.atoms[p.atom_idx] {
                        FlowAtom::Text { run_idx, .. } => runs.get(run_idx)
                            .filter(|r| !r.run_flags.contains(TextRunFlags::HIDDEN) && !r.node_id.is_null())
                            .map(|r| r.node_id),
                        FlowAtom::Placeholder { node_id, hidden, .. } => (!hidden && !node_id.is_null()).then_some(node_id),
                        FlowAtom::HardBreak { .. } => None,
                    };
                }
            }
            None
        })
    }

    pub(super) fn inline_node_bounds_placeholder(
        &self,
        view: &NvTextParagraphView,
        box_width: f32,
        target: NodeId,
        store: &nativeview_store::NodeStore,
    ) -> Option<LayoutRect> {
        let runs = paragraph_runs(view);
        let wraps = paragraph_wraps_with(view.white_space, view.text_wrap);
        let wrap_w = canonical_placeholder_wrap_w(wraps, Some(box_width), false);
        let box_w = (box_width.is_finite() && box_width > 0.0).then(|| canonical_f32(box_width));
        self.with_cached_inline_flow(view, wrap_w, box_w, false, false, false, |flow| {
            let (mut min_x, mut min_y, mut max_x, mut max_y, mut found) =
                (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY, false);
            for p in &flow.placed {
                let nid = match flow.atoms[p.atom_idx] {
                    FlowAtom::Text { run_idx, .. } => runs.get(run_idx)
                        .filter(|r| !r.run_flags.contains(TextRunFlags::HIDDEN))
                        .map_or(NodeId::NULL, |r| r.node_id),
                    FlowAtom::Placeholder { node_id, hidden, .. } => if hidden { NodeId::NULL } else { node_id },
                    FlowAtom::HardBreak { .. } => NodeId::NULL,
                };
                if !nid.is_null() && nativeview_compositor::paragraph_arena::is_same_or_inline_descendant(store, nid, target) {
                    (min_x, max_x, min_y, max_y, found) =
                        (min_x.min(p.x), max_x.max(p.x + p.w), min_y.min(p.y), max_y.max(p.y + p.h), true);
                }
            }
            found.then_some(LayoutRect {
                x: min_x, y: min_y, width: (max_x - min_x).max(0.0), height: (max_y - min_y).max(0.0),
            })
        })
    }
}
