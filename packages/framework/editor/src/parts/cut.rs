//! Segment cut-point helpers: cutting texts at separators and active rewrite boundaries,
//! with P3 bridging over inactive inner rewrites and P9 clamping between neighboring places.

use core::ops::Range;

use nativeview_crdt::text::{IdSpan, TextAnchor, TextPosition, TextSeq};

use crate::SEPARATOR;
use crate::log::{Change, Edge, Effect, Id, SegmentId, text_of_entry};
use crate::parts::Source;
use crate::replace::{Rewrite, edge_anchor};
use crate::{FastMap, FastSet, fast_map_with_capacity, fast_set_with_capacity};

/// What a segment begins with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Begin {
    Text,
    Separator,
    /// The stretch `.1` of the rewrite `.0`: the passage itself, or what follows it.
    Passage(usize, usize),
    Behind(usize),
}

/// Place of a point among the characters of a text: class (0 = start, 1 = at a character, 2 = end),
/// the character, and the side (0 = in front of it, 1 = the character itself, 2 = behind it).
pub(crate) type Key = (u8, Option<TextPosition>, u8);

/// Where a segment begins and the one before it ends.
#[derive(Debug, Clone)]
pub(crate) struct Point {
    pub(crate) key: Key,
    pub(crate) ends: TextAnchor,
    pub(crate) begins: TextAnchor,
    pub(crate) bytes: Range<usize>,
    pub(crate) id: SegmentId,
    pub(crate) begin: Begin,
}

/// Effective stretch of a participating rewrite after P3 bridging over non-participating inner
/// rewrites and P5 detaching of stretches that parted into another block.
#[derive(Debug, Clone)]
pub(crate) struct EffectiveStretch {
    pub(crate) rewrite: usize,
    pub(crate) stretch_ix: usize,
    pub(crate) text: u64,
    pub(crate) from: Edge,
    pub(crate) to: Edge,
    pub(crate) chars: Vec<IdSpan>,
}

/// Resolves effective stretches for every participating rewrite (handling P3 bridging and P5
/// detached-stretch detection). Returns `(effective_by_text, has_detached_per_rewrite)`.
pub(crate) fn effective_stretches(
    source: &Source<'_>,
    is_joined: &impl Fn(SegmentId) -> bool,
) -> (FastMap<u64, Vec<EffectiveStretch>>, Vec<bool>) {
    let mut by_text: FastMap<u64, Vec<EffectiveStretch>> = FastMap::default();
    let mut detached = vec![false; source.rewrites.len()];
    let mut by_id: Option<FastMap<Id, usize>> = None;
    let mut own_texts: Option<FastSet<u64>> = None;

    for (r_ix, rewrite) in source.rewrites.iter().enumerate() {
        if !rewrite.participates {
            continue;
        }
        let needs_bridge = rewrite.stretches.iter().any(|s| {
            matches!(s.from, Edge::Segment(seg) if seg.cut > 0)
                || matches!(s.to, Edge::Segment(seg) if seg.cut > 0)
        });
        if !needs_bridge {
            for (k, (s, chars)) in rewrite
                .stretches
                .iter()
                .zip(&rewrite.stretch_chars)
                .enumerate()
            {
                if k >= 1 {
                    let texts = own_texts.get_or_insert_with(|| {
                        let mut set = fast_set_with_capacity(source.rewrites.len());
                        for rw in source.rewrites {
                            set.insert(rw.own_text);
                            for b in &rw.besides {
                                set.insert(text_of_entry(source.key, b.id));
                            }
                        }
                        set
                    });
                    if is_edge_detached(texts, s.from, is_joined) {
                        detached[r_ix] = true;
                        continue;
                    }
                }
                by_text.entry(s.text).or_default().push(EffectiveStretch {
                    rewrite: r_ix,
                    stretch_ix: k,
                    text: s.text,
                    from: s.from,
                    to: s.to,
                    chars: chars.clone(),
                });
            }
            continue;
        }
        let id_map = by_id.get_or_insert_with(|| {
            let mut m = fast_map_with_capacity(source.rewrites.len());
            for (ix, r) in source.rewrites.iter().enumerate() {
                m.insert(r.id, ix);
            }
            m
        });
        let resolved = bridge_stretches(source, rewrite, id_map);
        for (k, st) in resolved.into_iter().enumerate() {
            if k >= 1 {
                let texts = own_texts.get_or_insert_with(|| {
                    let mut set = fast_set_with_capacity(source.rewrites.len());
                    for rw in source.rewrites {
                        set.insert(rw.own_text);
                        for b in &rw.besides {
                            set.insert(text_of_entry(source.key, b.id));
                        }
                    }
                    set
                });
                if is_edge_detached(texts, st.from, is_joined) {
                    detached[r_ix] = true;
                    continue;
                }
            }
            by_text.entry(st.text).or_default().push(EffectiveStretch {
                rewrite: r_ix,
                stretch_ix: k,
                text: st.text,
                from: st.from,
                to: st.to,
                chars: st.chars,
            });
        }
    }
    (by_text, detached)
}

struct BridgedStretch {
    text: u64,
    from: Edge,
    to: Edge,
    chars: Vec<IdSpan>,
}

/// Bridges a rewrite's stretches over any inner rewrite that is NO LONGER participating (P3).
fn bridge_stretches(
    source: &Source<'_>,
    rewrite: &Rewrite,
    by_id: &FastMap<Id, usize>,
) -> Vec<BridgedStretch> {
    let mut raw: Vec<BridgedStretch> = rewrite
        .stretches
        .iter()
        .zip(&rewrite.stretch_chars)
        .map(|(s, c)| BridgedStretch {
            text: s.text,
            from: s.from,
            to: s.to,
            chars: c.clone(),
        })
        .collect();

    // Iteratively resolve references to non-participating rewrites (handles arbitrary nesting).
    for _ in 0..8 {
        let mut changed = false;
        let mut next: Vec<BridgedStretch> = Vec::with_capacity(raw.len());
        let mut i = 0;
        while i < raw.len() {
            let cur = &raw[i];
            // Case 1: `cur` ends at an entry cut (`cut % 2 == 1`) of a non-participating inner rewrite.
            if let Edge::Segment(seg) = cur.to
                && seg.cut > 0
                && seg.cut % 2 == 1
                && let Some(inner_id) = seg.separator
                && let Some(&inner_ix) = by_id.get(&inner_id)
                && !source.rewrites[inner_ix].participates
            {
                let inner_text = text_of_entry(source.key, inner_id);
                let exit_seg = SegmentId {
                    cut: seg.cut + 1,
                    ..seg
                };
                // Skip any intervening stretches inside `inner_text`.
                let mut j = i + 1;
                while j < raw.len() && raw[j].text == inner_text {
                    j += 1;
                }
                if j < raw.len() && raw[j].text == cur.text && raw[j].from == Edge::Segment(exit_seg)
                {
                    // Full bridge: merge `cur` + `inner_text` + `raw[j]` into one stretch on `cur.text`!
                    let mut chars = cur.chars.clone();
                    chars.extend(raw[j].chars.iter().copied());
                    next.push(BridgedStretch {
                        text: cur.text,
                        from: cur.from,
                        to: raw[j].to,
                        chars,
                    });
                    i = j + 1;
                    changed = true;
                    continue;
                }
                // Partial bridge entering `inner`: extend `cur.to` to `inner`'s corresponding `to`.
                let k = ((seg.cut - 1) / 2) as usize;
                if let Some(inner_st) = source.rewrites[inner_ix].stretches.get(k) {
                    next.push(BridgedStretch {
                        text: cur.text,
                        from: cur.from,
                        to: inner_st.to,
                        chars: cur.chars.clone(),
                    });
                    i = j;
                    changed = true;
                    continue;
                }
            }
            // Case 2: `cur` lies purely inside a non-participating inner rewrite and is followed by
            // exiting that inner rewrite onto the outer text.
            if let Some(&inner_ix) = by_id.values().find(|&&ix| {
                !source.rewrites[ix].participates
                    && text_of_entry(source.key, source.rewrites[ix].id) == cur.text
            }) {
                let inner_id = source.rewrites[inner_ix].id;
                if i + 1 < raw.len()
                    && let Edge::Segment(exit_seg) = raw[i + 1].from
                    && exit_seg.cut > 0
                    && exit_seg.cut % 2 == 0
                    && exit_seg.separator == Some(inner_id)
                {
                    let k = ((exit_seg.cut - 2) / 2) as usize;
                    if let Some(inner_st) = source.rewrites[inner_ix].stretches.get(k) {
                        next.push(BridgedStretch {
                            text: raw[i + 1].text,
                            from: inner_st.from,
                            to: raw[i + 1].to,
                            chars: raw[i + 1].chars.clone(),
                        });
                        i += 2;
                        changed = true;
                        continue;
                    }
                }
            }
            next.push(BridgedStretch {
                text: cur.text,
                from: cur.from,
                to: cur.to,
                chars: cur.chars.clone(),
            });
            i += 1;
        }
        raw = next;
        if !changed {
            break;
        }
    }
    raw
}

fn is_edge_detached(
    own_texts: &FastSet<u64>,
    from: Edge,
    is_joined: &impl Fn(SegmentId) -> bool,
) -> bool {
    let seg = match from {
        Edge::Segment(s) if s.cut == 0 => s,
        _ => return false,
    };
    if seg.separator.is_none() && own_texts.contains(&seg.text) {
        return false;
    }
    !is_joined(seg)
}

/// Segments that were given a place once and have none now: whoever split them off took it back.
pub(crate) fn unsplit(effects: &[Effect<'_>]) -> FastSet<SegmentId> {
    let puts = |is_on: bool| {
        let of = effects.iter().filter(move |effect| effect.is_on == is_on);
        of.filter_map(|effect| match effect.change {
            Change::Put { segment, .. } => Some(*segment),
            _ => None,
        })
    };
    let mut out: FastSet<SegmentId> = puts(false).collect();
    for segment in puts(true) {
        out.remove(&segment);
    }
    out
}

/// Where `text` is cut, in order, with P9 clamping between non-conflicting neighboring rewrites.
pub(crate) fn points(
    source: &Source<'_>,
    named: &[Id],
    text_stretches: &[EffectiveStretch],
    text: u64,
) -> Vec<Point> {
    let start = Point {
        key: (0, None, 0),
        ends: TextAnchor::START,
        begins: TextAnchor::START,
        bytes: 0..0,
        id: SegmentId::start(text),
        begin: Begin::Text,
    };
    let seq = source.text(text);
    let mut found = seq.occurrences(SEPARATOR);
    let named = named.iter().filter_map(|&id| seq.occurrence(id.into()));
    found.extend(named.filter(|o| o.bytes.is_empty()));
    found.sort_unstable_by_key(|o| o.position);
    found.dedup_by_key(|o| o.id);
    let mut points = vec![start];
    points.extend(found.into_iter().map(|o| Point {
        key: (1, Some(o.position), 1),
        ends: TextAnchor::before(o.id),
        begins: TextAnchor::after(o.id),
        bytes: o.bytes,
        id: SegmentId {
            separator: Some(o.id.into()),
            ..SegmentId::start(text)
        },
        begin: Begin::Separator,
    }));

    if text_stretches.is_empty() {
        return points;
    }

    // P9: if two non-conflicting non-empty rewrites sit side by side and something was typed
    // directly between them, their outer edges overlap (`rear.from < front.to`). Clamp `rear`'s
    // start to `Before(rear.first_named_char)` so the typed text belongs exclusively to `front`!
    let clamped_starts = p9_clamped_starts(source, seq, text, text_stretches);
    for (ix, st) in text_stretches.iter().enumerate() {
        let entry = source.rewrites[st.rewrite].id;
        cut(
            &mut points,
            seq,
            (st.rewrite, entry),
            st.stretch_ix,
            st,
            clamped_starts[ix],
        );
    }
    points
}

/// For each stretch in `stretches`, returns `Some(first_named_char)` when P9 requires clamping its
/// start cut to `Before(first_named_char)` because a preceding non-conflicting non-empty rewrite's
/// outer end edge reaches past its outer start edge (including a front rewrite settled via
/// `Choose(None)` whose `none_seen` explicitly absorbed the boundary chars).
fn p9_clamped_starts(
    source: &Source<'_>,
    seq: &TextSeq,
    text: u64,
    stretches: &[EffectiveStretch],
) -> Vec<Option<Id>> {
    let mut out = vec![None; stretches.len()];
    if stretches.is_empty() {
        return out;
    }
    struct SpanInfo {
        ix: Option<usize>,
        none_seen_rw: Option<usize>,
        from: Edge,
        from_pos: TextPosition,
        to_pos: TextPosition,
        first_pos: TextPosition,
        last_pos: TextPosition,
        first_char: Id,
    }
    let mut non_empty: Vec<SpanInfo> = Vec::new();
    let mut push_span_info =
        |ix: Option<usize>, none_seen_rw: Option<usize>, from: Edge, to: Edge, chars: &[IdSpan]| {
            let (Some(first_span), Some(last_span)) = (chars.first(), chars.last()) else {
                return;
            };
            let (Some(first_pos), Some(last_pos)) = (
                seq.position(first_span.id),
                seq.position(last_span.last()),
            ) else {
                return;
            };
            let from_pos = resolve_edge_pos(source, seq, &from, true).unwrap_or(first_pos);
            let to_pos = resolve_edge_pos(source, seq, &to, false).unwrap_or(TextPosition::END);
            non_empty.push(SpanInfo {
                ix,
                none_seen_rw,
                from,
                from_pos,
                to_pos,
                first_pos,
                last_pos,
                first_char: first_span.id.into(),
            });
        };
    for (ix, st) in stretches.iter().enumerate() {
        push_span_info(Some(ix), None, st.from, st.to, &st.chars);
    }
    for (r_ix, rw) in source.rewrites.iter().enumerate() {
        if rw.participates || rw.none_seen.is_empty() {
            continue;
        }
        for (st, chars) in rw.stretches.iter().zip(&rw.stretch_chars) {
            if st.text == text {
                push_span_info(None, Some(r_ix), st.from, st.to, chars);
            }
        }
    }
    if non_empty.len() < 2 {
        return out;
    }
    non_empty.sort_unstable_by_key(|s| (s.first_pos, s.last_pos));
    let mut by_last: Vec<usize> = (0..non_empty.len()).collect();
    by_last.sort_unstable_by_key(|&i| non_empty[i].last_pos);
    let mut cursor = 0usize;
    let mut best_active_to: Option<TextPosition> = None;
    let mut ended_settled: Vec<usize> = Vec::new();
    for s in &non_empty {
        while cursor < by_last.len() && non_empty[by_last[cursor]].last_pos < s.first_pos {
            let p_ix = by_last[cursor];
            let p = &non_empty[p_ix];
            if p.none_seen_rw.is_none() {
                best_active_to = Some(best_active_to.map_or(p.to_pos, |cur| cur.max(p.to_pos)));
            } else {
                ended_settled.push(p_ix);
            }
            cursor += 1;
        }
        let Some(ix) = s.ix else {
            continue;
        };
        if s.from_pos >= s.first_pos {
            continue;
        }
        if best_active_to.is_some_and(|front_to| s.from_pos < front_to) {
            out[ix] = Some(s.first_char);
            continue;
        }
        let clamped_by_settled = ended_settled.iter().any(|&p_ix| {
            let p = &non_empty[p_ix];
            let Some(r_ix) = p.none_seen_rw else {
                return false;
            };
            s.from_pos < p.to_pos
                && edge_anchor(&s.from, true).is_some_and(|from_anchor| {
                    let none_seen = &source.rewrites[r_ix].none_seen;
                    seq.chars_between(&from_anchor, &TextAnchor::before(s.first_char.into()))
                        .into_iter()
                        .any(|ch| none_seen.within(ch).next().is_some())
                })
        });
        if clamped_by_settled {
            out[ix] = Some(s.first_char);
        }
    }
    out
}

fn resolve_edge_pos(
    source: &Source<'_>,
    seq: &TextSeq,
    edge: &Edge,
    front: bool,
) -> Option<TextPosition> {
    let mut cur = *edge;
    let mut cur_front = front;
    for _ in 0..8 {
        match cur {
            Edge::Char(id) => {
                let anchor = if cur_front {
                    TextAnchor::after(id.into())
                } else {
                    TextAnchor::before(id.into())
                };
                return seq.anchor_position(&anchor);
            }
            Edge::Segment(seg) => match seg.separator {
                Some(sep) if seg.cut == 0 => {
                    let anchor = if cur_front {
                        TextAnchor::after(sep.into())
                    } else {
                        TextAnchor::before(sep.into())
                    };
                    return seq.anchor_position(&anchor);
                }
                None if seg.cut == 0 => return seq.anchor_position(&TextAnchor::START),
                Some(inner_id) if seg.cut > 0 => {
                    let rw = source.rewrites.iter().find(|r| r.id == inner_id)?;
                    let k = ((seg.cut - 1) / 2) as usize;
                    let inner_st = rw.stretches.get(k)?;
                    if seg.cut % 2 == 1 {
                        cur = inner_st.from;
                        cur_front = true;
                    } else {
                        cur = inner_st.to;
                        cur_front = false;
                    }
                }
                _ => return None,
            },
            Edge::End => return Some(TextPosition::END),
        }
    }
    None
}

/// Adds the points of one effective stretch of a replaced passage.
fn cut(
    points: &mut Vec<Point>,
    seq: &TextSeq,
    (r, entry): (usize, Id),
    k: usize,
    stretch: &EffectiveStretch,
    clamp_first_char: Option<Id>,
) {
    let place = |points: &[Point], edge: &Edge, front: bool| -> Option<(usize, Point)> {
        let named = |id: &SegmentId| points.iter().position(|p| p.id == *id);
        let at_char = |anchor: TextAnchor, side: u8| {
            let found = seq.occurrence(anchor.id)?;
            let key: Key = (1, Some(found.position), side);
            let byte = if side == 0 {
                found.bytes.start
            } else {
                found.bytes.end
            };
            let at = if side == 0 {
                points.partition_point(|p| p.key < key)
            } else {
                points.partition_point(|p| p.key <= key)
            };
            Some((at, key, anchor, byte))
        };
        let (at, key, anchor, byte) = match edge {
            Edge::Segment(id) if front => {
                let ix = named(id)?;
                let p = &points[ix];
                (ix + 1, p.key, p.begins, p.bytes.end)
            }
            Edge::Segment(id) => {
                let ix = named(id)?;
                let p = &points[ix];
                (ix, p.key, p.ends, p.bytes.start)
            }
            Edge::Char(id) if front => at_char(TextAnchor::after((*id).into()), 2)?,
            Edge::Char(id) => at_char(TextAnchor::before((*id).into()), 0)?,
            Edge::End => (points.len(), (2, None, 0), TextAnchor::END, seq.len()),
        };
        let point = Point {
            key,
            ends: anchor,
            begins: anchor,
            bytes: byte..byte,
            id: SegmentId {
                text: stretch.text,
                separator: Some(entry),
                cut: 2 * k as u32 + if front { 1 } else { 2 },
            },
            begin: if front {
                Begin::Passage(r, k)
            } else {
                Begin::Behind(r)
            },
        };
        Some((at, point))
    };

    let first = stretch.chars.first().map(|c| Edge::Char(c.id.into()));
    let last = stretch.chars.last().map(|c| Edge::Char(c.last().into()));
    let front = if let Some(clamped) = clamp_first_char {
        place(points, &Edge::Char(clamped), false).map(|(at, mut point)| {
            point.id.cut = 2 * k as u32 + 1;
            point.begin = Begin::Passage(r, k);
            (at, point)
        })
    } else {
        place(points, &stretch.from, true).or_else(|| {
            let (at, mut point) = place(points, &first?, false)?;
            point.id.cut = 2 * k as u32 + 1;
            point.begin = Begin::Passage(r, k);
            Some((at, point))
        })
    };
    let Some((at, point)) = front else {
        return;
    };
    points.insert(at, point.clone());
    let rear = place(points, &stretch.to, false).or_else(|| {
        let (at, mut point) = place(points, &last?, true)?;
        point.id.cut = 2 * k as u32 + 2;
        point.begin = Begin::Behind(r);
        Some((at, point))
    });
    let (end, rear) = match rear {
        Some((end, rear)) if end > at => (end, rear),
        _ => {
            let mut rear = point;
            rear.id.cut += 1;
            rear.begin = Begin::Behind(r);
            (at + 1, rear)
        }
    };
    points.insert(end, rear);
}
