//! Line breaking, `text-wrap: balance | pretty`, UAX #9 BiDi visual reordering, and vertical
//! placeholder placement for mixed inline text + embedded widget paragraphs.

use nativeview_abi::{NodeId, NvTextParagraphView, NV_BASE_DIR_LTR, NV_BASE_DIR_RTL};
use nativeview_tables::tables::{OverflowWrap, TextWrap, VerticalAlign, WordBreak};
use unicode_bidi::{BidiInfo, Level};

use super::effective_paragraph_align;
use crate::cache::line_align_offset_logical;

pub(super) struct ShapedAtomGlyph {
    pub font_id: cosmic_text::fontdb::ID,
    pub glyph_id: u16,
    pub font_size: f32,
    pub x: f32,
    pub x_offset: f32,
    pub y: f32,
    pub y_offset: f32,
}

#[derive(Clone, Copy)]
pub(super) struct ShapedAtomCluster {
    pub rel_start: u32,
    pub rel_end: u32,
    pub x: f32,
    pub w: f32,
    pub glyph_start: u32,
    pub glyph_end: u32,
}

pub(super) enum FlowAtom {
    Text {
        run_idx: usize,
        byte_start: usize,
        byte_end: usize,
        w: f32,
        h: f32,
        ascent: f32,
        descent: f32,
        is_space: bool,
        nowrap: bool,
        glued_to_prev: bool,
        bidi_level: u8,
        para_level: u8,
        glyphs: Vec<ShapedAtomGlyph>,
        clusters: Vec<ShapedAtomCluster>,
    },
    HardBreak {
        byte_end: usize,
        h: f32,
        ascent: f32,
        descent: f32,
        para_level: u8,
    },
    Placeholder {
        node_id: NodeId,
        byte_start: usize,
        byte_end: usize,
        w: f32,
        h: f32,
        va: VerticalAlign,
        hidden: bool,
        bidi_level: u8,
        para_level: u8,
    },
}

/// One visual item on a wrapped [`FlowLine`]: either a whole [`FlowAtom`] (`cluster_range: None`)
/// or a grapheme-cluster sub-slice of an oversized word split under `overflow-wrap: break-word |
/// anywhere` or `word-break: break-word`.
#[derive(Clone, Copy)]
pub(super) struct FlowLineItem {
    pub atom_idx: usize,
    pub cluster_range: Option<(u32, u32)>,
    pub atom_x_offset: f32,
    pub width: f32,
}

#[derive(Clone, Copy)]
pub(super) struct FlowLine {
    pub item_start: usize,
    pub item_end: usize,
    pub width: f32,
    pub height: f32,
    pub baseline: f32,
    pub para_rtl: bool,
    pub hard_break_end: Option<usize>,
}

pub(super) struct PlacedAtom {
    pub atom_idx: usize,
    pub cluster_range: Option<(u32, u32)>,
    pub atom_x_offset: f32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub line_y: f32,
    pub line_top: f32,
    pub line_height: f32,
    pub rtl: bool,
}

#[derive(Default)]
pub(super) struct BreakScratch {
    pub groups: Vec<f32>,
    pub probe_lines: Vec<FlowLine>,
    pub probe_items: Vec<FlowLineItem>,
    pub visual_order: Vec<(usize, u8)>,
}

/// Resolves UAX #9 paragraph embedding levels and per-byte embedding levels across hard breaks.
pub(super) fn resolve_bidi_for_text(
    para_text: &str,
    base_direction: u8,
    levels_out: &mut Vec<u8>,
    para_levels_out: &mut Vec<u8>,
) -> bool {
    levels_out.clear();
    para_levels_out.clear();
    levels_out.resize(para_text.len(), 0);
    para_levels_out.resize(para_text.len(), 0);
    let default_level = match base_direction {
        NV_BASE_DIR_RTL => Some(Level::rtl()),
        NV_BASE_DIR_LTR => Some(Level::ltr()),
        _ => None,
    };
    if para_text.is_empty() {
        return default_level.is_some_and(|level| level.is_rtl());
    }
    let bidi = BidiInfo::new(para_text, default_level);
    for (i, lvl) in bidi.levels.iter().enumerate() {
        if i < levels_out.len() {
            levels_out[i] = lvl.number();
        }
    }
    let first_rtl = bidi
        .paragraphs
        .first()
        .map_or(default_level.is_some_and(|level| level.is_rtl()), |p| p.level.is_rtl());
    for para in &bidi.paragraphs {
        let p_lvl = para.level.number();
        let end = para.range.end.min(para_levels_out.len());
        let start = para.range.start.min(end);
        for slot in &mut para_levels_out[start..end] {
            *slot = p_lvl;
        }
    }
    first_rtl
}

/// Precomputes O(N) total advance width of each glued cross-run word group at its head atom.
fn precompute_glued_group_widths(atoms: &[FlowAtom], out: &mut Vec<f32>) {
    out.clear();
    out.resize(atoms.len(), 0.0);
    let mut acc = 0.0f32;
    for i in (0..atoms.len()).rev() {
        match &atoms[i] {
            FlowAtom::Text { w, glued_to_prev, .. } => {
                acc += *w;
                out[i] = acc;
                if !*glued_to_prev {
                    acc = 0.0;
                }
            }
            _ => {
                acc = 0.0;
            }
        }
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn finish_line(
    item_start: usize,
    item_end: usize,
    width: f32,
    asc: f32,
    desc: f32,
    box_h: f32,
    fallback_h: f32,
    para_rtl: bool,
    hard_break_end: Option<usize>,
) -> FlowLine {
    let base_asc = if asc > 0.0 { asc } else { fallback_h * 0.8 };
    let base_desc = if asc > 0.0 { desc } else { fallback_h * 0.2 };
    let height = (base_asc + base_desc).max(box_h).max(fallback_h);
    let baseline = base_asc + (height - (base_asc + base_desc)).max(0.0) * 0.5;
    FlowLine {
        item_start,
        item_end,
        width,
        height,
        baseline,
        para_rtl,
        hard_break_end,
    }
}

#[allow(clippy::too_many_arguments)]
fn break_atoms_into_lines(
    atoms: &[FlowAtom],
    group_widths: &[f32],
    fallback_h: f32,
    default_rtl: bool,
    wrap_w: Option<f32>,
    allow_emergency_break: bool,
    max_lines: u32,
    items_out: &mut Vec<FlowLineItem>,
    lines_out: &mut Vec<FlowLine>,
) {
    items_out.clear();
    lines_out.clear();
    let eps = wrap_w.map_or(0.0, |mw| (mw * 1e-5).max(1e-5));
    let (mut ls, mut cw, mut ca, mut cd, mut cb) = (0usize, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut cur_rtl = default_rtl;
    let mut ended_with_hard_break = false;
    let mut after_soft_wrap = false;
    let mut i = 0usize;

    while i < atoms.len() {
        match &atoms[i] {
            FlowAtom::HardBreak { byte_end, h, ascent, descent, para_level } => {
                let prtl = (*para_level & 1) != 0;
                if ls == items_out.len() {
                    cur_rtl = prtl;
                }
                lines_out.push(finish_line(
                    ls,
                    items_out.len(),
                    cw,
                    ca.max(*ascent),
                    cd.max(*descent),
                    cb.max(*h),
                    fallback_h,
                    cur_rtl,
                    Some(*byte_end),
                ));
                ended_with_hard_break = true;
                after_soft_wrap = false;
                i += 1;
                (ls, cw, ca, cd, cb) = (items_out.len(), 0.0, 0.0, 0.0, 0.0);
                cur_rtl = prtl;
            }
            FlowAtom::Text { w, h, ascent, descent, is_space, nowrap, glued_to_prev, para_level, clusters, .. } => {
                ended_with_hard_break = false;
                if ls == items_out.len() {
                    cur_rtl = (*para_level & 1) != 0;
                }
                if *is_space && after_soft_wrap && cw == 0.0 && wrap_w.is_some() {
                    i += 1;
                    continue;
                }
                if !*is_space && !*nowrap && !*glued_to_prev && let Some(mw) = wrap_w {
                    let group_w = group_widths.get(i).copied().unwrap_or(*w);
                    if cw > 0.0 && cw + group_w > mw + eps {
                        lines_out.push(finish_line(
                            ls, items_out.len(), cw, ca, cd, cb, fallback_h, cur_rtl, None,
                        ));
                        (ls, cw, ca, cd, cb) = (items_out.len(), 0.0, 0.0, 0.0, 0.0);
                        cur_rtl = (*para_level & 1) != 0;
                        after_soft_wrap = true;
                    }
                }
                // Emergency grapheme-cluster break for oversized words (including single-cluster
                // glued continuations) under `overflow-wrap: break-word | anywhere` or
                // `word-break: break-word`. Consumes clusters in logical order (back-to-front for
                // RTL atoms whose visual `clusters` run right-to-left) in O(clusters).
                if allow_emergency_break
                    && !*is_space
                    && !*nowrap
                    && let Some(mw) = wrap_w
                    && cw + *w > mw + eps
                {
                    if clusters.len() <= 1 {
                        if cw > 0.0 {
                            lines_out.push(finish_line(
                                ls, items_out.len(), cw, ca, cd, cb, fallback_h, cur_rtl, None,
                            ));
                            (ls, cw, ca, cd, cb) = (items_out.len(), 0.0, 0.0, 0.0, 0.0);
                            cur_rtl = (*para_level & 1) != 0;
                        }
                    } else if clusters[0].rel_start > clusters[clusters.len() - 1].rel_start {
                        let mut rem_end = clusters.len();
                        while rem_end > 0 {
                            let avail = (mw - cw).max(0.0);
                            let mut c_start = rem_end;
                            let (mut min_x, mut max_x) = (f32::INFINITY, f32::NEG_INFINITY);
                            let (mut accepted_x0, mut accepted_w) = (0.0f32, 0.0f32);
                            while c_start > 0 {
                                let c = clusters[c_start - 1];
                                let next_min = min_x.min(c.x);
                                let next_max = max_x.max(c.x + c.w);
                                let sw = (next_max - next_min).max(0.0);
                                if sw > avail + eps {
                                    if c_start == rem_end {
                                        if cw > 0.0 { break; }
                                        (accepted_x0, accepted_w) = (next_min, sw);
                                        c_start -= 1;
                                    }
                                    break;
                                }
                                (min_x, max_x, accepted_x0, accepted_w) = (next_min, next_max, next_min, sw);
                                c_start -= 1;
                            }
                            if c_start == rem_end {
                                lines_out.push(finish_line(
                                    ls, items_out.len(), cw, ca, cd, cb, fallback_h, cur_rtl, None,
                                ));
                                (ls, cw, ca, cd, cb) = (items_out.len(), 0.0, 0.0, 0.0, 0.0);
                                cur_rtl = (*para_level & 1) != 0;
                                after_soft_wrap = true;
                                continue;
                            }
                            items_out.push(FlowLineItem {
                                atom_idx: i,
                                cluster_range: Some((c_start as u32, rem_end as u32)),
                                atom_x_offset: accepted_x0,
                                width: accepted_w,
                            });
                            cw += accepted_w;
                            ca = ca.max(*ascent);
                            cd = cd.max(*descent);
                            cb = cb.max(*h);
                            after_soft_wrap = false;
                            rem_end = c_start;
                            if rem_end > 0 {
                                lines_out.push(finish_line(
                                    ls, items_out.len(), cw, ca, cd, cb, fallback_h, cur_rtl, None,
                                ));
                                (ls, cw, ca, cd, cb) = (items_out.len(), 0.0, 0.0, 0.0, 0.0);
                                cur_rtl = (*para_level & 1) != 0;
                                after_soft_wrap = true;
                            }
                        }
                        i += 1;
                        continue;
                    } else {
                        let mut c_start = 0usize;
                        while c_start < clusters.len() {
                            let avail = (mw - cw).max(0.0);
                            let mut c_end = c_start;
                            let (mut min_x, mut max_x) = (f32::INFINITY, f32::NEG_INFINITY);
                            let (mut accepted_x0, mut accepted_w) = (0.0f32, 0.0f32);
                            while c_end < clusters.len() {
                                let c = clusters[c_end];
                                let next_min = min_x.min(c.x);
                                let next_max = max_x.max(c.x + c.w);
                                let sw = (next_max - next_min).max(0.0);
                                if sw > avail + eps {
                                    if c_end == c_start {
                                        if cw > 0.0 { break; }
                                        (accepted_x0, accepted_w) = (next_min, sw);
                                        c_end += 1;
                                    }
                                    break;
                                }
                                (min_x, max_x, accepted_x0, accepted_w) = (next_min, next_max, next_min, sw);
                                c_end += 1;
                            }
                            if c_end == c_start {
                                lines_out.push(finish_line(
                                    ls, items_out.len(), cw, ca, cd, cb, fallback_h, cur_rtl, None,
                                ));
                                (ls, cw, ca, cd, cb) = (items_out.len(), 0.0, 0.0, 0.0, 0.0);
                                cur_rtl = (*para_level & 1) != 0;
                                after_soft_wrap = true;
                                continue;
                            }
                            items_out.push(FlowLineItem {
                                atom_idx: i,
                                cluster_range: Some((c_start as u32, c_end as u32)),
                                atom_x_offset: accepted_x0,
                                width: accepted_w,
                            });
                            cw += accepted_w;
                            ca = ca.max(*ascent);
                            cd = cd.max(*descent);
                            cb = cb.max(*h);
                            after_soft_wrap = false;
                            c_start = c_end;
                            if c_start < clusters.len() {
                                lines_out.push(finish_line(
                                    ls, items_out.len(), cw, ca, cd, cb, fallback_h, cur_rtl, None,
                                ));
                                (ls, cw, ca, cd, cb) = (items_out.len(), 0.0, 0.0, 0.0, 0.0);
                                cur_rtl = (*para_level & 1) != 0;
                                after_soft_wrap = true;
                            }
                        }
                        i += 1;
                        continue;
                    }
                }
                items_out.push(FlowLineItem {
                    atom_idx: i,
                    cluster_range: None,
                    atom_x_offset: 0.0,
                    width: *w,
                });
                cw += *w;
                ca = ca.max(*ascent);
                cd = cd.max(*descent);
                cb = cb.max(*h);
                after_soft_wrap = false;
                i += 1;
            }
            FlowAtom::Placeholder { w, h, va, para_level, .. } => {
                ended_with_hard_break = false;
                if ls == items_out.len() {
                    cur_rtl = (*para_level & 1) != 0;
                }
                if let Some(mw) = wrap_w && cw > 0.0 && cw + *w > mw + eps {
                    lines_out.push(finish_line(
                        ls, items_out.len(), cw, ca, cd, cb, fallback_h, cur_rtl, None,
                    ));
                    (ls, cw, ca, cd, cb) = (items_out.len(), 0.0, 0.0, 0.0, 0.0);
                    cur_rtl = (*para_level & 1) != 0;
                }
                items_out.push(FlowLineItem {
                    atom_idx: i,
                    cluster_range: None,
                    atom_x_offset: 0.0,
                    width: *w,
                });
                cw += *w;
                if *va == VerticalAlign::Baseline { ca = ca.max(*h); } else { cb = cb.max(*h); }
                after_soft_wrap = false;
                i += 1;
            }
        }
    }
    if ls < items_out.len() || lines_out.is_empty() || ended_with_hard_break {
        lines_out.push(finish_line(
            ls, items_out.len(), cw, ca, cd, cb, fallback_h, cur_rtl, None,
        ));
    }
    if max_lines > 0 && lines_out.len() > max_lines as usize {
        lines_out.truncate(max_lines as usize);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn break_with_text_wrap(
    atoms: &[FlowAtom],
    fallback_h: f32,
    default_rtl: bool,
    wrap_w: Option<f32>,
    min_content: bool,
    view: &NvTextParagraphView,
    scratch: &mut BreakScratch,
    items_out: &mut Vec<FlowLineItem>,
    lines_out: &mut Vec<FlowLine>,
) {
    let wb = WordBreak::from_word(u32::from(view.word_break));
    let ow = OverflowWrap::from_word(u32::from(view.overflow_wrap));
    let allow_emergency = if min_content {
        matches!(wb, WordBreak::BreakAll | WordBreak::BreakWord) || ow == OverflowWrap::Anywhere
    } else {
        matches!(wb, WordBreak::BreakWord) || matches!(ow, OverflowWrap::BreakWord | OverflowWrap::Anywhere)
    };
    precompute_glued_group_widths(atoms, &mut scratch.groups);
    let Some(mw) = wrap_w.filter(|w| !min_content && w.is_finite() && *w > 1.0) else {
        break_atoms_into_lines(
            atoms, &scratch.groups, fallback_h, default_rtl, wrap_w, allow_emergency,
            view.max_lines, items_out, lines_out,
        );
        return;
    };
    let mode = TextWrap::from_word(u32::from(view.text_wrap));
    if mode == TextWrap::Balance || mode == TextWrap::Pretty {
        break_atoms_into_lines(
            atoms, &scratch.groups, fallback_h, default_rtl, wrap_w, allow_emergency,
            0, items_out, lines_out,
        );
        if mode == TextWrap::Balance && (2..=6).contains(&lines_out.len()) {
            let (target, mut lo, mut hi) = (lines_out.len(), (mw * 0.25).max(1.0), mw);
            for _ in 0..8 {
                let mid = 0.5 * (lo + hi);
                break_atoms_into_lines(
                    atoms, &scratch.groups, fallback_h, default_rtl, Some(mid), allow_emergency,
                    0, &mut scratch.probe_items, &mut scratch.probe_lines,
                );
                if scratch.probe_lines.len() <= target { hi = mid; } else { lo = mid; }
            }
            break_atoms_into_lines(
                atoms, &scratch.groups, fallback_h, default_rtl, Some(hi), allow_emergency,
                view.max_lines, items_out, lines_out,
            );
            return;
        }
        if mode == TextWrap::Pretty && (2..=128).contains(&lines_out.len()) {
            let (prev_w, last_w) = (lines_out[lines_out.len() - 2].width, lines_out[lines_out.len() - 1].width);
            if prev_w > 1.0 && last_w < prev_w * 0.35 {
                let (target, mut best_w, mut best_last) = (lines_out.len(), mw, last_w);
                for frac in [0.95f32, 0.90, 0.85, 0.80, 0.75, 0.70] {
                    let cand = (mw * frac).max(1.0);
                    break_atoms_into_lines(
                        atoms, &scratch.groups, fallback_h, default_rtl, Some(cand), allow_emergency,
                        0, &mut scratch.probe_items, &mut scratch.probe_lines,
                    );
                    let n = scratch.probe_lines.len();
                    if n < 2 || n > target { break; }
                    let (pw, lw) = (scratch.probe_lines[n - 2].width, scratch.probe_lines[n - 1].width);
                    if pw > 0.0 && lw > best_last {
                        (best_last, best_w) = (lw, cand);
                        if lw >= pw * 0.35 { break; }
                    }
                }
                break_atoms_into_lines(
                    atoms, &scratch.groups, fallback_h, default_rtl, Some(best_w), allow_emergency,
                    view.max_lines, items_out, lines_out,
                );
                return;
            }
        }
        if view.max_lines > 0 && lines_out.len() > view.max_lines as usize {
            lines_out.truncate(view.max_lines as usize);
        }
        return;
    }
    break_atoms_into_lines(
        atoms, &scratch.groups, fallback_h, default_rtl, wrap_w, allow_emergency,
        view.max_lines, items_out, lines_out,
    );
}

#[inline]
fn placeholder_y(y: f32, line: &FlowLine, h: f32, va: VerticalAlign) -> f32 {
    match va {
        VerticalAlign::Top | VerticalAlign::TextTop | VerticalAlign::Super => y,
        VerticalAlign::Bottom | VerticalAlign::TextBottom | VerticalAlign::Sub => {
            y + (line.height - h).max(0.0)
        }
        VerticalAlign::Middle => y + (line.height - h).max(0.0) * 0.5,
        VerticalAlign::Baseline => (y + line.baseline - h).clamp(y, y + (line.height - h).max(0.0)),
    }
}

/// Applies UAX #9 L1 (trailing whitespace reset to paragraph level) and L2 (contiguous level
/// reversal) to reorder items on one wrapped line into visual left-to-right order.
fn reorder_line_items_visual(
    atoms: &[FlowAtom],
    items: &[FlowLineItem],
    line: &FlowLine,
    order_out: &mut Vec<(usize, u8)>,
) {
    order_out.clear();
    let count = line.item_end.saturating_sub(line.item_start);
    if count == 0 {
        return;
    }
    let para_lvl = u8::from(line.para_rtl);
    for idx in line.item_start..line.item_end {
        let lvl = match &atoms[items[idx].atom_idx] {
            FlowAtom::Text { bidi_level, .. } | FlowAtom::Placeholder { bidi_level, .. } => *bidi_level,
            FlowAtom::HardBreak { para_level, .. } => *para_level,
        };
        order_out.push((idx, lvl));
    }
    // UAX #9 L1: trailing whitespace on a wrapped line resets to the paragraph embedding level.
    for pair in order_out.iter_mut().rev() {
        let is_ws = matches!(atoms[items[pair.0].atom_idx], FlowAtom::Text { is_space: true, .. });
        if is_ws {
            pair.1 = para_lvl;
        } else {
            break;
        }
    }
    let max_lvl = order_out.iter().fold(0u8, |m, &(_, l)| m.max(l));
    for lvl in (1..=max_lvl).rev() {
        let mut i = 0usize;
        while i < order_out.len() {
            if order_out[i].1 >= lvl {
                let rs = i;
                while i < order_out.len() && order_out[i].1 >= lvl {
                    i += 1;
                }
                order_out[rs..i].reverse();
            } else {
                i += 1;
            }
        }
    }
}

pub(super) fn place_lines(
    atoms: &[FlowAtom],
    items: &[FlowLineItem],
    lines: &[FlowLine],
    box_width: f32,
    view: &NvTextParagraphView,
    scratch: &mut BreakScratch,
    placed_out: &mut Vec<PlacedAtom>,
) {
    placed_out.clear();
    placed_out.reserve(items.len());
    let mut y = 0.0f32;
    for line in lines {
        let eff_dir = if line.para_rtl { NV_BASE_DIR_RTL } else { 0 };
        let align = effective_paragraph_align(view.text_align, eff_dir);
        let align_x = line_align_offset_logical(align, box_width, line.width);
        reorder_line_items_visual(atoms, items, line, &mut scratch.visual_order);
        let mut cur_x = align_x;
        for &(item_idx, lvl) in &scratch.visual_order {
            let item = items[item_idx];
            let rtl = (lvl & 1) != 0;
            match atoms[item.atom_idx] {
                FlowAtom::Text { .. } => {
                    placed_out.push(PlacedAtom {
                        atom_idx: item.atom_idx,
                        cluster_range: item.cluster_range,
                        atom_x_offset: item.atom_x_offset,
                        x: cur_x,
                        y,
                        w: item.width,
                        h: line.height,
                        line_y: y + line.baseline,
                        line_top: y,
                        line_height: line.height,
                        rtl,
                    });
                    cur_x += item.width;
                }
                FlowAtom::Placeholder { h, va, .. } => {
                    placed_out.push(PlacedAtom {
                        atom_idx: item.atom_idx,
                        cluster_range: None,
                        atom_x_offset: 0.0,
                        x: cur_x,
                        y: placeholder_y(y, line, h, va),
                        w: item.width,
                        h,
                        line_y: y + line.baseline,
                        line_top: y,
                        line_height: line.height,
                        rtl,
                    });
                    cur_x += item.width;
                }
                FlowAtom::HardBreak { .. } => {}
            }
        }
        y += line.height;
    }
}
