//! Table-driven CJK line breaking (UAX #14 / JIS X 4051 kinsoku-shori + lightweight
//! Japanese/Chinese phrase-boundary scoring + 0-alloc steady-state DP line breaking).
//!
//! Zero external crates, zero steady-state heap allocations on hot heuristic measurement paths,
//! and zero panics on any valid UTF-8 input (including empty strings, emoji/ZWJ sequences,
//! combining marks, variation selectors, and supplementary CJK Extension B–F codepoints).

use std::cell::RefCell;

use nativeview_engine::editing::grapheme_indices;
use nativeview_tables::tables::TextWrap;

pub use super::cjk_tables::{
    can_break_between, cjk_break_penalty, contains_cjk, is_cjk_char, is_inseparable_pair,
    is_kinsoku_no_end, is_kinsoku_no_start,
};

/// One laid-out visual line returned by [`break_cjk_lines`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CjkLine {
    /// Start UTF-8 byte offset (inclusive).
    pub start: usize,
    /// End UTF-8 byte offset (exclusive, excluding trailing hard newline `\n` / `\r\n` / `\r`).
    pub end: usize,
    /// Effective cluster advance width on this line (excluding collapsed trailing soft spaces).
    pub width: f32,
}

#[derive(Default)]
struct CjkScratch {
    offsets: Vec<usize>,
    prefix: Vec<f32>,
    soft_space: Vec<bool>,
    penalties: Vec<Option<u16>>,
    dp_cost: Vec<f32>,
    dp_prev: Vec<usize>,
    greedy: Vec<(usize, usize)>,
    chosen: Vec<(usize, usize)>,
    lines: Vec<CjkLine>,
}

thread_local! {
    static CJK_SCRATCH: RefCell<CjkScratch> = RefCell::new(CjkScratch::default());
}

#[inline]
fn is_collapsible_soft_space(glyph: &str) -> bool {
    glyph.len() == 1 && matches!(glyph.as_bytes()[0], b' ' | b'\t')
}

/// Effective visual width of cluster slice `start..end`, collapsing trailing ASCII soft spaces.
#[inline]
fn effective_line_width(prefix: &[f32], soft_space: &[bool], start: usize, end: usize) -> f32 {
    let mut eff = end;
    while eff > start && soft_space[eff - 1] {
        eff -= 1;
    }
    (prefix[eff] - prefix[start]).max(0.0)
}

/// Breaks `text` into visual lines under `max_width` and `text_wrap`, using caller-supplied
/// per-grapheme widths `cluster_width(cluster_str) -> width`.
///
/// Honors hard line breaks (`\n`, `\r\n`, `\r`), `max_lines` (`0` = unlimited), UAX #14 / JIS X
/// 4051 kinsoku-shori prohibitions, Japanese/Chinese phrase-boundary scoring, and `TextWrap::Balance`
/// / `TextWrap::Pretty` optimal dynamic programming.
pub fn break_cjk_lines(
    text: &str,
    max_width: f32,
    text_wrap: TextWrap,
    max_lines: u32,
    mut cluster_width: impl FnMut(&str) -> f32,
) -> Vec<CjkLine> {
    CJK_SCRATCH.with(|cell| {
        let mut sc = cell.borrow_mut();
        let _ = break_cjk_lines_into(
            text,
            max_width,
            text_wrap,
            max_lines,
            &mut cluster_width,
            &mut || {},
            &mut sc,
        );
        sc.lines.clone()
    })
}

fn break_cjk_lines_into(
    text: &str,
    max_width: f32,
    text_wrap: TextWrap,
    max_lines: u32,
    cluster_width: &mut impl FnMut(&str) -> f32,
    on_hard_break: &mut impl FnMut(),
    sc: &mut CjkScratch,
) -> bool {
    sc.lines.clear();
    if text.is_empty() {
        return false;
    }
    let safe_mw = if max_width.is_finite() && max_width > 0.0 { max_width } else { 0.0 };
    let eps = (safe_mw * 1e-5).max(1e-5);
    let mut para_start = 0usize;
    let bytes = text.as_bytes();
    let mut i = 0usize;
    let mut ended_with_break = false;
    let mut soft_wrapped = false;

    while i <= bytes.len() {
        let is_end = i == bytes.len();
        let break_len = if is_end {
            0
        } else if bytes[i] == b'\r' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' { 2 } else { 1 }
        } else if bytes[i] == b'\n' {
            1
        } else {
            0
        };
        if !is_end && break_len == 0 {
            i += 1;
            continue;
        }
        let para = &text[para_start..i];
        let remaining = if max_lines == 0 {
            usize::MAX
        } else {
            (max_lines as usize).saturating_sub(sc.lines.len())
        };
        if remaining == 0 {
            ended_with_break = false;
            break;
        }
        if para.is_empty() {
            sc.lines.push(CjkLine { start: para_start, end: para_start, width: 0.0 });
        } else if break_paragraph_cjk(
            para,
            para_start,
            safe_mw,
            eps,
            text_wrap,
            remaining,
            cluster_width,
            sc,
        ) {
            soft_wrapped = true;
        }
        if break_len > 0 {
            on_hard_break();
            ended_with_break = true;
            i += break_len;
            para_start = i;
            if max_lines > 0 && sc.lines.len() >= max_lines as usize {
                ended_with_break = false;
                break;
            }
        } else {
            ended_with_break = false;
            break;
        }
    }
    if ended_with_break && (max_lines == 0 || sc.lines.len() < max_lines as usize) {
        sc.lines.push(CjkLine { start: text.len(), end: text.len(), width: 0.0 });
    }
    soft_wrapped
}

#[allow(clippy::too_many_arguments)]
fn break_paragraph_cjk(
    para: &str,
    base_off: usize,
    max_width: f32,
    eps: f32,
    text_wrap: TextWrap,
    max_lines: usize,
    cluster_width: &mut impl FnMut(&str) -> f32,
    sc: &mut CjkScratch,
) -> bool {
    sc.offsets.clear();
    sc.prefix.clear();
    sc.soft_space.clear();
    sc.prefix.push(0.0);
    let mut acc = 0.0f32;
    for (pos, glyph) in grapheme_indices(para) {
        sc.offsets.push(pos);
        sc.soft_space.push(is_collapsible_soft_space(glyph));
        let w = cluster_width(glyph);
        acc += if w.is_finite() && w > 0.0 { w } else { 0.0 };
        sc.prefix.push(acc);
    }
    sc.offsets.push(para.len());
    let n = sc.offsets.len() - 1;
    if n == 0 {
        return false;
    }

    let trimmed_full = effective_line_width(&sc.prefix, &sc.soft_space, 0, n);
    if text_wrap == TextWrap::NoWrap || max_width <= 0.0 || trimmed_full <= max_width + eps {
        let width = if text_wrap == TextWrap::NoWrap { acc } else { trimmed_full };
        sc.lines.push(CjkLine { start: base_off, end: base_off + para.len(), width });
        return false;
    }

    sc.penalties.clear();
    sc.penalties.push(Some(0));
    for idx in 1..n {
        sc.penalties.push(cjk_break_penalty(para, sc.offsets[idx]));
    }
    sc.penalties.push(Some(0));

    let greedy_limit = if matches!(text_wrap, TextWrap::Balance | TextWrap::Pretty) {
        usize::MAX
    } else {
        max_lines
    };
    let truncated = solve_greedy_cjk(
        &sc.offsets,
        &sc.prefix,
        &sc.soft_space,
        &sc.penalties,
        max_width,
        eps,
        greedy_limit,
        &mut sc.greedy,
    );
    let min_lines = sc.greedy.len();
    let wrapped = min_lines > 1 || truncated;

    let use_chosen = if min_lines <= 1 {
        false
    } else if text_wrap == TextWrap::Balance && min_lines <= 6 && n <= 256 {
        solve_balance_2d_cjk(
            &sc.offsets,
            &sc.prefix,
            &sc.soft_space,
            &sc.penalties,
            max_width,
            eps,
            min_lines,
            &mut sc.dp_cost,
            &mut sc.dp_prev,
            &mut sc.chosen,
        )
    } else if text_wrap == TextWrap::Pretty && min_lines <= 128 && n <= 384 {
        solve_pretty_1d_cjk(
            &sc.offsets,
            &sc.prefix,
            &sc.soft_space,
            &sc.penalties,
            max_width,
            eps,
            min_lines,
            &mut sc.dp_cost,
            &mut sc.dp_prev,
            &mut sc.chosen,
        )
    } else {
        false
    };

    let ranges = if use_chosen { &sc.chosen } else { &sc.greedy };
    for &(s_idx, e_idx) in ranges.iter().take(max_lines) {
        let line_w = effective_line_width(&sc.prefix, &sc.soft_space, s_idx, e_idx);
        sc.lines.push(CjkLine {
            start: base_off + sc.offsets[s_idx],
            end: base_off + sc.offsets[e_idx],
            width: line_w,
        });
    }
    wrapped
}

/// Greedy line breaker honoring kinsoku-shori, preferring nearby natural phrase boundaries, and
/// stopping early once `line_limit` lines are emitted. Returns `true` when input was truncated.
#[allow(clippy::too_many_arguments)]
fn solve_greedy_cjk(
    offsets: &[usize],
    prefix: &[f32],
    soft_space: &[bool],
    penalties: &[Option<u16>],
    max_width: f32,
    eps: f32,
    line_limit: usize,
    lines: &mut Vec<(usize, usize)>,
) -> bool {
    let n = offsets.len() - 1;
    lines.clear();
    let mut start = 0usize;
    while start < n && lines.len() < line_limit {
        if effective_line_width(prefix, soft_space, start, n) <= max_width + eps {
            lines.push((start, n));
            return false;
        }
        let mut fit = start;
        while fit < n && effective_line_width(prefix, soft_space, start, fit + 1) <= max_width + eps
        {
            fit += 1;
        }
        if fit == start {
            lines.push((start, start + 1));
            start += 1;
            continue;
        }
        // Allow modest pullback (~32% of `max_width`) to land on a clean phrase/punctuation boundary.
        let min_preferred_w = max_width * 0.68;
        let (mut best_k, mut best_score) = (None::<usize>, f32::INFINITY);
        for k in (start + 1..=fit).rev() {
            let Some(pen) = penalties[k] else { continue };
            let lw = effective_line_width(prefix, soft_space, start, k);
            if best_k.is_some() && lw < min_preferred_w {
                break;
            }
            let score = f32::from(pen) + ((max_width - lw) / max_width).max(0.0) * 140.0;
            if score < best_score {
                best_score = score;
                best_k = Some(k);
            }
        }
        let next = best_k.unwrap_or(fit);
        lines.push((start, next));
        start = next;
    }
    start < n
}

/// 1D O(N·W) DP line breaker for `TextWrap::Pretty` (~4.6 KiB scratch vs ~600 KiB 2D table).
/// Never adds extra lines beyond `max_lines`.
#[allow(clippy::too_many_arguments)]
fn solve_pretty_1d_cjk(
    offsets: &[usize],
    prefix: &[f32],
    soft_space: &[bool],
    penalties: &[Option<u16>],
    max_width: f32,
    eps: f32,
    max_lines: usize,
    cost: &mut Vec<f32>,
    prev: &mut Vec<usize>,
    out: &mut Vec<(usize, usize)>,
) -> bool {
    const LINE_COST: f32 = 1500.0;
    let n = offsets.len() - 1;
    cost.clear();
    cost.resize(n + 1, f32::INFINITY);
    prev.clear();
    prev.resize(n + 1, 0);
    cost[0] = 0.0;

    for i in 0..n {
        let base_cost = cost[i];
        if !base_cost.is_finite() {
            continue;
        }
        let (mut had_legal, mut fit) = (false, i);
        for j in i + 1..=n {
            let lw = effective_line_width(prefix, soft_space, i, j);
            if lw > max_width + eps {
                break;
            }
            fit = j;
            let Some(pen) = penalties[j] else { continue };
            had_legal = true;
            let is_last = j == n;
            let slack = ((max_width - lw) / max_width).max(0.0);
            let orphan = if is_last && lw < max_width * 0.30 {
                400.0 + ((max_width * 0.30 - lw) / max_width) * 800.0
            } else {
                0.0
            };
            let line_cost = LINE_COST
                + (if is_last { 0.0 } else { slack * slack * 600.0 })
                + f32::from(pen) * 1.6
                + orphan;
            let cand = base_cost + line_cost;
            if cand < cost[j] {
                cost[j] = cand;
                prev[j] = i;
            }
        }
        if !had_legal {
            let j = fit.max(i + 1);
            let cand = base_cost + LINE_COST + 2000.0;
            if cand < cost[j] {
                cost[j] = cand;
                prev[j] = i;
            }
        }
    }

    if !cost[n].is_finite() {
        return false;
    }
    out.clear();
    let mut cur = n;
    while cur > 0 {
        let p = prev[cur];
        if p >= cur || out.len() >= max_lines {
            return false;
        }
        out.push((p, cur));
        cur = p;
    }
    out.reverse();
    true
}

/// 2D exact-line-count DP for `TextWrap::Balance` (`max_lines <= 6`, `n <= 256`).
#[allow(clippy::too_many_arguments)]
fn solve_balance_2d_cjk(
    offsets: &[usize],
    prefix: &[f32],
    soft_space: &[bool],
    penalties: &[Option<u16>],
    max_width: f32,
    eps: f32,
    max_lines: usize,
    cost: &mut Vec<f32>,
    prev: &mut Vec<usize>,
    out: &mut Vec<(usize, usize)>,
) -> bool {
    let n = offsets.len() - 1;
    let target = effective_line_width(prefix, soft_space, 0, n) / max_lines as f32;
    let stride = n + 1;
    let total = (max_lines + 1) * stride;
    cost.clear();
    cost.resize(total, f32::INFINITY);
    prev.clear();
    prev.resize(total, 0);
    cost[0] = 0.0;

    for l in 0..max_lines {
        let (row, next_row) = (l * stride, (l + 1) * stride);
        for i in 0..n {
            let base_cost = cost[row + i];
            if !base_cost.is_finite() {
                continue;
            }
            let (mut had_legal, mut fit) = (false, i);
            for j in i + 1..=n {
                let lw = effective_line_width(prefix, soft_space, i, j);
                if lw > max_width + eps {
                    break;
                }
                fit = j;
                let Some(pen) = penalties[j] else { continue };
                had_legal = true;
                let is_last = j == n;
                let diff = (lw - target) / max_width;
                let orphan = if is_last && lw < target * 0.45 { 180.0 } else { 0.0 };
                let line_cost = diff * diff * 1200.0 + f32::from(pen) * 1.8 + orphan;
                let cand = base_cost + line_cost;
                if cand < cost[next_row + j] {
                    cost[next_row + j] = cand;
                    prev[next_row + j] = i;
                }
            }
            if !had_legal {
                let j = fit.max(i + 1);
                let cand = base_cost + 2000.0;
                if cand < cost[next_row + j] {
                    cost[next_row + j] = cand;
                    prev[next_row + j] = i;
                }
            }
        }
    }

    let (mut best_l, mut best_c) = (None, f32::INFINITY);
    for l in 1..=max_lines {
        let c = cost[l * stride + n];
        if c.is_finite() && c + (l as f32) * 10.0 < best_c {
            best_c = c + (l as f32) * 10.0;
            best_l = Some(l);
        }
    }
    let Some(mut cur_l) = best_l else {
        return false;
    };
    let mut cur = n;
    out.clear();
    while cur_l > 0 {
        let p = prev[cur_l * stride + cur];
        out.push((p, cur));
        cur = p;
        cur_l -= 1;
    }
    out.reverse();
    true
}

/// Zero-steady-state-allocation CJK-aware line walker shared by `HeuristicTextMeasurer::measure`
/// and `text_layout`.
pub(super) fn walk_heuristic_lines_cjk(
    text: &str,
    style: &crate::measure::TextStyle<&str>,
    mw: f32,
    char_w: f32,
    line_h: f32,
    mut out: Option<&mut super::TextLayout>,
) -> (f32, u32, f32, bool) {
    CJK_SCRATCH.with(|cell| {
        let mut sc = cell.borrow_mut();
        let at_word_start = core::cell::Cell::new(true);
        let soft_wrapped = break_cjk_lines_into(
            text,
            mw,
            style.text_wrap,
            style.max_lines,
            &mut |glyph| {
                let mut ws = at_word_start.get();
                let n = super::transformed_cluster_scalars(glyph, style.text_transform, &mut ws);
                at_word_start.set(ws);
                char_w * n as f32
            },
            &mut || at_word_start.set(true),
            &mut sc,
        );
        let mut max_line_w = 0.0f32;
        let mut word_start = true;
        let line_count = sc.lines.len();
        for idx in 0..line_count {
            let line = sc.lines[idx];
            max_line_w = max_line_w.max(line.width);
            if let Some(tl) = out.as_deref_mut() {
                let c_start = tl.clusters.len();
                let mut x = 0.0f32;
                for (rel, glyph) in grapheme_indices(&text[line.start..line.end]) {
                    let gw = char_w
                        * super::transformed_cluster_scalars(
                            glyph,
                            style.text_transform,
                            &mut word_start,
                        ) as f32;
                    let s = line.start + rel;
                    tl.clusters.push(super::TextCluster {
                        start: s,
                        end: s + glyph.len(),
                        x,
                        width: gw,
                        rtl: false,
                    });
                    x += gw;
                }
                tl.lines.push(super::TextLine {
                    start: line.start,
                    end: line.end,
                    y: idx as f32 * line_h,
                    height: line_h,
                    rtl: false,
                    clusters: c_start..tl.clusters.len(),
                });
                // Reset `Capitalize` word-start ONLY across hard breaks (`\n`/`\r`), never on soft wrap.
                if sc.lines.get(idx + 1).is_some_and(|next| line.end < next.start) {
                    word_start = true;
                }
            }
        }
        (max_line_w, line_count as u32, line_h, soft_wrapped)
    })
}
