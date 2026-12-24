//! Low-level wire encoding, validation, and decoding helpers for [`super::GridTracks`].

use nativeview_store::Length;

use crate::layout_ext::{GridSingleTrack, GridTrack, GridTrackUnit, RepeatCount};

use super::MAX_REPEAT_TRACKS;

pub(super) const TAG_AUTO: u32 = 0;
pub(super) const TAG_PX: u32 = 1;
pub(super) const TAG_PERCENT: u32 = 2;
pub(super) const TAG_FR: u32 = 3;
pub(super) const TAG_MIN_CONTENT: u32 = 4;
pub(super) const TAG_MAX_CONTENT: u32 = 5;
pub(super) const TAG_FIT_CONTENT_PX: u32 = 6;
pub(super) const TAG_FIT_CONTENT_PCT: u32 = 7;
pub(super) const TAG_MINMAX: u32 = 8;
pub(super) const TAG_MIN_PAIR: u32 = 9;
pub(super) const TAG_MAX_PAIR: u32 = 10;
pub(super) const TAG_REPEAT: u32 = 15;

const UNIT_AUTO: u32 = 0;
const UNIT_PX: u32 = 1;
const UNIT_PERCENT: u32 = 2;
const UNIT_FR: u32 = 3;
const UNIT_MIN_CONTENT: u32 = 4;
const UNIT_MAX_CONTENT: u32 = 5;
const UNIT_MIN_PAIR: u32 = 6;
const UNIT_MAX_PAIR: u32 = 7;

pub(super) const REPEAT_FIXED: u32 = 0;
pub(super) const REPEAT_AUTO_FILL: u32 = 1;
pub(super) const REPEAT_AUTO_FIT: u32 = 2;

#[inline]
pub(super) fn is_valid_breadth(v: f32) -> bool {
    v.is_finite() && v >= 0.0
}

#[inline]
pub(super) fn is_valid_track_length(l: Length) -> bool {
    (l.is_points() || l.is_percent() || l.viewport_unit().is_some() || l.container_unit().is_some())
        && is_valid_breadth(l.value())
}

#[inline]
fn unit_word_count(tag: u32) -> Option<usize> {
    match tag {
        UNIT_AUTO | UNIT_MIN_CONTENT | UNIT_MAX_CONTENT => Some(0),
        UNIT_PX | UNIT_PERCENT | UNIT_FR => Some(1),
        UNIT_MIN_PAIR | UNIT_MAX_PAIR => Some(2),
        _ => None,
    }
}

#[inline]
fn is_valid_track_unit(u: GridTrackUnit) -> bool {
    match u {
        GridTrackUnit::Auto | GridTrackUnit::MinContent | GridTrackUnit::MaxContent => true,
        GridTrackUnit::Px(v) | GridTrackUnit::Percent(v) | GridTrackUnit::Fr(v) => {
            is_valid_breadth(v)
        }
        GridTrackUnit::Min(a, b) | GridTrackUnit::Max(a, b) => {
            is_valid_track_length(a) && is_valid_track_length(b)
        }
    }
}

#[inline]
fn is_valid_single_track(s: GridSingleTrack) -> bool {
    match s {
        GridSingleTrack::Auto | GridSingleTrack::MinContent | GridSingleTrack::MaxContent => true,
        GridSingleTrack::Px(v)
        | GridSingleTrack::Percent(v)
        | GridSingleTrack::Fr(v)
        | GridSingleTrack::FitContentPx(v)
        | GridSingleTrack::FitContentPercent(v) => is_valid_breadth(v),
        GridSingleTrack::Min(a, b) | GridSingleTrack::Max(a, b) => {
            is_valid_track_length(a) && is_valid_track_length(b)
        }
        GridSingleTrack::MinMax(min, max) => is_valid_track_unit(min) && is_valid_track_unit(max),
    }
}

#[inline]
pub(super) fn is_valid_track(t: &GridTrack) -> bool {
    match t {
        GridTrack::Auto | GridTrack::MinContent | GridTrack::MaxContent => true,
        GridTrack::Px(v)
        | GridTrack::Percent(v)
        | GridTrack::Fr(v)
        | GridTrack::FitContentPx(v)
        | GridTrack::FitContentPercent(v) => is_valid_breadth(*v),
        GridTrack::Min(a, b) | GridTrack::Max(a, b) => {
            is_valid_track_length(*a) && is_valid_track_length(*b)
        }
        GridTrack::MinMax(min, max) => is_valid_track_unit(*min) && is_valid_track_unit(*max),
        GridTrack::Repeat(count, tracks) => {
            let count_ok = match *count {
                RepeatCount::Fixed(n) => n >= 1,
                RepeatCount::AutoFill | RepeatCount::AutoFit => true,
            };
            count_ok
                && !tracks.is_empty()
                && tracks.len() <= MAX_REPEAT_TRACKS
                && tracks.iter().copied().all(is_valid_single_track)
        }
    }
}

#[inline]
pub(super) fn unit_payload_len(u: GridTrackUnit) -> usize {
    match u {
        GridTrackUnit::Auto | GridTrackUnit::MinContent | GridTrackUnit::MaxContent => 0,
        GridTrackUnit::Px(_) | GridTrackUnit::Percent(_) | GridTrackUnit::Fr(_) => 1,
        GridTrackUnit::Min(_, _) | GridTrackUnit::Max(_, _) => 2,
    }
}

#[inline]
pub(super) fn single_word_len(s: GridSingleTrack) -> usize {
    match s {
        GridSingleTrack::Auto | GridSingleTrack::MinContent | GridSingleTrack::MaxContent => 1,
        GridSingleTrack::Px(_)
        | GridSingleTrack::Percent(_)
        | GridSingleTrack::Fr(_)
        | GridSingleTrack::FitContentPx(_)
        | GridSingleTrack::FitContentPercent(_) => 2,
        GridSingleTrack::Min(_, _) | GridSingleTrack::Max(_, _) => 3,
        GridSingleTrack::MinMax(min, max) => 1 + unit_payload_len(min) + unit_payload_len(max),
    }
}

#[inline]
fn unit_tag(u: GridTrackUnit) -> u32 {
    match u {
        GridTrackUnit::Auto => UNIT_AUTO,
        GridTrackUnit::Px(_) => UNIT_PX,
        GridTrackUnit::Percent(_) => UNIT_PERCENT,
        GridTrackUnit::Fr(_) => UNIT_FR,
        GridTrackUnit::MinContent => UNIT_MIN_CONTENT,
        GridTrackUnit::MaxContent => UNIT_MAX_CONTENT,
        GridTrackUnit::Min(_, _) => UNIT_MIN_PAIR,
        GridTrackUnit::Max(_, _) => UNIT_MAX_PAIR,
    }
}

#[inline]
fn write_unit_payload(u: GridTrackUnit, out: &mut Vec<u32>) {
    match u {
        GridTrackUnit::Auto | GridTrackUnit::MinContent | GridTrackUnit::MaxContent => {}
        GridTrackUnit::Px(v) | GridTrackUnit::Percent(v) | GridTrackUnit::Fr(v) => {
            out.push(v.to_bits());
        }
        GridTrackUnit::Min(a, b) | GridTrackUnit::Max(a, b) => {
            out.push(a.0);
            out.push(b.0);
        }
    }
}

#[inline]
pub(super) fn write_single(s: GridSingleTrack, out: &mut Vec<u32>) {
    match s {
        GridSingleTrack::Auto => out.push(TAG_AUTO),
        GridSingleTrack::Px(v) => out.extend_from_slice(&[TAG_PX, v.to_bits()]),
        GridSingleTrack::Percent(v) => out.extend_from_slice(&[TAG_PERCENT, v.to_bits()]),
        GridSingleTrack::Fr(v) => out.extend_from_slice(&[TAG_FR, v.to_bits()]),
        GridSingleTrack::MinContent => out.push(TAG_MIN_CONTENT),
        GridSingleTrack::MaxContent => out.push(TAG_MAX_CONTENT),
        GridSingleTrack::FitContentPx(v) => {
            out.extend_from_slice(&[TAG_FIT_CONTENT_PX, v.to_bits()]);
        }
        GridSingleTrack::FitContentPercent(v) => {
            out.extend_from_slice(&[TAG_FIT_CONTENT_PCT, v.to_bits()]);
        }
        GridSingleTrack::Min(a, b) => {
            out.extend_from_slice(&[TAG_MIN_PAIR, a.0, b.0]);
        }
        GridSingleTrack::Max(a, b) => {
            out.extend_from_slice(&[TAG_MAX_PAIR, a.0, b.0]);
        }
        GridSingleTrack::MinMax(min, max) => {
            out.push(TAG_MINMAX | (unit_tag(min) << 4) | (unit_tag(max) << 8));
            write_unit_payload(min, out);
            write_unit_payload(max, out);
        }
    }
}

#[inline]
fn validate_unit_words(tag: u32, words: &[u32], pos: &mut usize) -> bool {
    let Some(n) = unit_word_count(tag) else {
        return false;
    };
    let Some(end) = pos.checked_add(n) else {
        return false;
    };
    if end > words.len() {
        return false;
    }
    let ok = match tag {
        UNIT_AUTO | UNIT_MIN_CONTENT | UNIT_MAX_CONTENT => true,
        UNIT_PX | UNIT_PERCENT | UNIT_FR => is_valid_breadth(f32::from_bits(words[*pos])),
        UNIT_MIN_PAIR | UNIT_MAX_PAIR => {
            is_valid_track_length(Length(words[*pos]))
                && is_valid_track_length(Length(words[*pos + 1]))
        }
        _ => false,
    };
    *pos = end;
    ok
}

#[inline]
pub(super) fn validate_single_words(words: &[u32], pos: &mut usize) -> bool {
    let Some(&hdr) = words.get(*pos) else {
        return false;
    };
    let tag = hdr & 0xF;
    *pos += 1;
    match tag {
        TAG_AUTO | TAG_MIN_CONTENT | TAG_MAX_CONTENT => hdr == tag,
        TAG_PX | TAG_PERCENT | TAG_FR | TAG_FIT_CONTENT_PX | TAG_FIT_CONTENT_PCT => {
            if hdr != tag || *pos >= words.len() {
                return false;
            }
            let v = f32::from_bits(words[*pos]);
            *pos += 1;
            is_valid_breadth(v)
        }
        TAG_MIN_PAIR | TAG_MAX_PAIR => {
            if hdr != tag || *pos + 1 >= words.len() {
                return false;
            }
            let a = Length(words[*pos]);
            let b = Length(words[*pos + 1]);
            *pos += 2;
            is_valid_track_length(a) && is_valid_track_length(b)
        }
        TAG_MINMAX => {
            if (hdr & !0xFFF) != 0 {
                return false;
            }
            let u1 = (hdr >> 4) & 0xF;
            let u2 = (hdr >> 8) & 0xF;
            validate_unit_words(u1, words, pos) && validate_unit_words(u2, words, pos)
        }
        _ => false,
    }
}

#[inline]
fn decode_unit(tag: u32, words: &[u32], pos: &mut usize) -> GridTrackUnit {
    match tag {
        UNIT_PX => {
            let v = f32::from_bits(words[*pos]);
            *pos += 1;
            GridTrackUnit::Px(v)
        }
        UNIT_PERCENT => {
            let v = f32::from_bits(words[*pos]);
            *pos += 1;
            GridTrackUnit::Percent(v)
        }
        UNIT_FR => {
            let v = f32::from_bits(words[*pos]);
            *pos += 1;
            GridTrackUnit::Fr(v)
        }
        UNIT_MIN_CONTENT => GridTrackUnit::MinContent,
        UNIT_MAX_CONTENT => GridTrackUnit::MaxContent,
        UNIT_MIN_PAIR => {
            let a = Length(words[*pos]);
            let b = Length(words[*pos + 1]);
            *pos += 2;
            GridTrackUnit::Min(a, b)
        }
        UNIT_MAX_PAIR => {
            let a = Length(words[*pos]);
            let b = Length(words[*pos + 1]);
            *pos += 2;
            GridTrackUnit::Max(a, b)
        }
        _ => GridTrackUnit::Auto,
    }
}

#[inline]
pub(super) fn decode_single(words: &[u32], pos: &mut usize) -> GridSingleTrack {
    let hdr = words[*pos];
    *pos += 1;
    match hdr & 0xF {
        TAG_PX => {
            let v = f32::from_bits(words[*pos]);
            *pos += 1;
            GridSingleTrack::Px(v)
        }
        TAG_PERCENT => {
            let v = f32::from_bits(words[*pos]);
            *pos += 1;
            GridSingleTrack::Percent(v)
        }
        TAG_FR => {
            let v = f32::from_bits(words[*pos]);
            *pos += 1;
            GridSingleTrack::Fr(v)
        }
        TAG_MIN_CONTENT => GridSingleTrack::MinContent,
        TAG_MAX_CONTENT => GridSingleTrack::MaxContent,
        TAG_FIT_CONTENT_PX => {
            let v = f32::from_bits(words[*pos]);
            *pos += 1;
            GridSingleTrack::FitContentPx(v)
        }
        TAG_FIT_CONTENT_PCT => {
            let v = f32::from_bits(words[*pos]);
            *pos += 1;
            GridSingleTrack::FitContentPercent(v)
        }
        TAG_MIN_PAIR => {
            let a = Length(words[*pos]);
            let b = Length(words[*pos + 1]);
            *pos += 2;
            GridSingleTrack::Min(a, b)
        }
        TAG_MAX_PAIR => {
            let a = Length(words[*pos]);
            let b = Length(words[*pos + 1]);
            *pos += 2;
            GridSingleTrack::Max(a, b)
        }
        TAG_MINMAX => {
            let min = decode_unit((hdr >> 4) & 0xF, words, pos);
            let max = decode_unit((hdr >> 8) & 0xF, words, pos);
            GridSingleTrack::MinMax(min, max)
        }
        _ => GridSingleTrack::Auto,
    }
}

#[inline]
pub(super) fn single_uses_viewport(s: GridSingleTrack) -> bool {
    let unit_vp = |u: GridTrackUnit| match u {
        GridTrackUnit::Min(a, b) | GridTrackUnit::Max(a, b) => {
            a.viewport_unit().is_some() || b.viewport_unit().is_some()
        }
        _ => false,
    };
    match s {
        GridSingleTrack::Min(a, b) | GridSingleTrack::Max(a, b) => {
            a.viewport_unit().is_some() || b.viewport_unit().is_some()
        }
        GridSingleTrack::MinMax(min, max) => unit_vp(min) || unit_vp(max),
        _ => false,
    }
}

#[inline]
pub(super) fn single_uses_container(s: GridSingleTrack) -> bool {
    let unit_cq = |u: GridTrackUnit| match u {
        GridTrackUnit::Min(a, b) | GridTrackUnit::Max(a, b) => {
            a.container_unit().is_some() || b.container_unit().is_some()
        }
        _ => false,
    };
    match s {
        GridSingleTrack::Min(a, b) | GridSingleTrack::Max(a, b) => {
            a.container_unit().is_some() || b.container_unit().is_some()
        }
        GridSingleTrack::MinMax(min, max) => unit_cq(min) || unit_cq(max),
        _ => false,
    }
}
