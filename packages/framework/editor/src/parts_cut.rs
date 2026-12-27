//! Segment cut-point helpers split out of [`crate::parts`] to keep modules concise.

use core::ops::Range;
use std::collections::HashSet;

use nativeview_crdt::text::{IdSpan, TextAnchor, TextPosition, TextSeq};

use crate::SEPARATOR;
use crate::log::{Change, Edge, Effect, Id, SegmentId, Stretch};
use crate::parts::Source;

/// What a segment begins with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Begin {
    Text,
    Separator,
    /// The stretch `.1` of the replacement `.0`: the passage itself, or what follows it.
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

/// The delete operations that belong to the replacements `group`.
pub(crate) fn deletes_of(source: &Source<'_>, group: &[usize]) -> Vec<IdSpan> {
    let voices = group.iter().flat_map(|&r| &source.replacements[r].voices);
    voices.flat_map(|(_, ops)| ops.iter().copied()).collect()
}

/// Segments that were given a place once and have none now: whoever split them off took it back. A
/// separator that somebody merely deleted still separates.
pub(crate) fn unsplit(effects: &[Effect<'_>]) -> HashSet<SegmentId> {
    let puts = |is_on: bool| {
        let of = effects.iter().filter(move |effect| effect.is_on == is_on);
        of.filter_map(|effect| match effect.change {
            Change::Put { segment, .. } => Some(*segment),
            _ => None,
        })
    };
    let mut out: HashSet<SegmentId> = puts(false).collect();
    for segment in puts(true) {
        out.remove(&segment);
    }
    out
}

/// Where the text is cut, in order. A deleted separator still separates; an entry names it, because
/// what it was is not known to everybody any more.
pub(crate) fn points(
    source: &Source<'_>,
    named: &[Id],
    text_replacements: &[(usize, usize)],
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
    for &(r, k) in text_replacements {
        let replacement = &source.replacements[r];
        let stretch = &replacement.stretches[k];
        cut(&mut points, seq, (r, replacement.id), k, stretch);
    }
    points
}

/// Adds the points of one stretch of a replaced passage.
fn cut(
    points: &mut Vec<Point>,
    seq: &TextSeq,
    (r, entry): (usize, Id),
    k: usize,
    stretch: &Stretch,
) {
    let chars = stretch.chars();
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
    let first = chars.first().map(|c| Edge::Char(c.id.into()));
    let last = chars.last().map(|c| Edge::Char(c.last().into()));
    let front = place(points, &stretch.from, true).or_else(|| {
        let (at, mut point) = place(points, &first?, false)?;
        point.id.cut = 2 * k as u32 + 1;
        point.begin = Begin::Passage(r, k);
        Some((at, point))
    });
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
