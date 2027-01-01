//! CSS serialization for CSS Grid track lists, dynamic `repeat()`, `min()`/`max()`, `fit-content()`,
//! `subgrid`, line endpoints, and track placements.

use nativeview_abi::num::{finite_or_zero, write_f32, write_i64, write_u64};
use nativeview_store::{Length, NodeStore, ResourceId};
use nativeview_tables::layout_ext::{
    GridLine, GridSingleTrack, GridTrack, GridTrackPlacement, GridTrackUnit, RepeatCount,
};
use nativeview_tables::tables::{GridTrackView, GridTracks, GridTracksView};

use super::{write_pct, write_px, WriteCss};

fn write_fr(v: f32, out: &mut String) {
    write_f32(out, finite_or_zero(v).max(0.0));
    out.push_str("fr");
}

fn write_track_length(l: Length, out: &mut String) {
    if l.is_points() {
        write_px(l.value().max(0.0), out);
    } else if l.is_percent() {
        write_pct(l.value().max(0.0), out);
    } else if let Some(u) = l.viewport_unit() {
        write_f32(out, super::super::canonical_f32(l.value().max(0.0)));
        out.push_str(u.css_suffix());
    } else if let Some(u) = l.container_unit() {
        write_f32(out, super::super::canonical_f32(l.value().max(0.0)));
        out.push_str(u.css_suffix());
    } else {
        out.push('0');
    }
}

fn write_track_pair(fn_name: &str, a: Length, b: Length, out: &mut String) {
    out.push_str(fn_name);
    out.push('(');
    write_track_length(a, out);
    out.push(',');
    write_track_length(b, out);
    out.push(')');
}

fn write_minmax(min: GridTrackUnit, max: GridTrackUnit, out: &mut String) {
    out.push_str("minmax(");
    min.write_css(out);
    out.push(',');
    max.write_css(out);
    out.push(')');
}

fn write_repeat_count(count: RepeatCount, out: &mut String) {
    match count {
        RepeatCount::Fixed(n) => write_u64(out, u64::from(n.max(1))),
        RepeatCount::AutoFill => out.push_str("auto-fill"),
        RepeatCount::AutoFit => out.push_str("auto-fit"),
    }
}

impl WriteCss for GridTrackUnit {
    fn write_css(&self, out: &mut String) {
        match *self {
            Self::Auto => out.push_str("auto"),
            Self::Px(v) => write_px(v.max(0.0), out),
            Self::Percent(v) => write_pct(v.max(0.0), out),
            Self::Fr(v) => write_fr(v, out),
            Self::MinContent => out.push_str("min-content"),
            Self::MaxContent => out.push_str("max-content"),
            Self::Min(a, b) => write_track_pair("min", a, b, out),
            Self::Max(a, b) => write_track_pair("max", a, b, out),
        }
    }
}

impl WriteCss for GridSingleTrack {
    fn write_css(&self, out: &mut String) {
        match *self {
            Self::Auto => out.push_str("auto"),
            Self::Px(v) => write_px(v.max(0.0), out),
            Self::Percent(v) => write_pct(v.max(0.0), out),
            Self::Fr(v) => write_fr(v, out),
            Self::MinContent => out.push_str("min-content"),
            Self::MaxContent => out.push_str("max-content"),
            Self::FitContentPx(v) => {
                out.push_str("fit-content(");
                write_px(v.max(0.0), out);
                out.push(')');
            }
            Self::FitContentPercent(v) => {
                out.push_str("fit-content(");
                write_pct(v.max(0.0), out);
                out.push(')');
            }
            Self::Min(a, b) => write_track_pair("min", a, b, out),
            Self::Max(a, b) => write_track_pair("max", a, b, out),
            Self::MinMax(min, max) => write_minmax(min, max, out),
        }
    }
}

impl WriteCss for GridTrack {
    fn write_css(&self, out: &mut String) {
        match self {
            Self::Auto => out.push_str("auto"),
            Self::Px(v) => write_px(v.max(0.0), out),
            Self::Percent(v) => write_pct(v.max(0.0), out),
            Self::Fr(v) => write_fr(*v, out),
            Self::MinContent => out.push_str("min-content"),
            Self::MaxContent => out.push_str("max-content"),
            Self::FitContentPx(v) => {
                out.push_str("fit-content(");
                write_px(v.max(0.0), out);
                out.push(')');
            }
            Self::FitContentPercent(v) => {
                out.push_str("fit-content(");
                write_pct(v.max(0.0), out);
                out.push(')');
            }
            Self::Min(a, b) => write_track_pair("min", *a, *b, out),
            Self::Max(a, b) => write_track_pair("max", *a, *b, out),
            Self::MinMax(min, max) => write_minmax(*min, *max, out),
            Self::Repeat(count, tracks) => {
                out.push_str("repeat(");
                write_repeat_count(*count, out);
                out.push(',');
                for (i, track) in tracks.iter().enumerate() {
                    if i > 0 {
                        out.push(' ');
                    }
                    track.write_css(out);
                }
                out.push(')');
            }
        }
    }
}

/// Space-separated `grid-template-*` track list.
pub fn write_grid_tracks(tracks: impl IntoIterator<Item = GridTrack>, out: &mut String) {
    for (i, track) in tracks.into_iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        track.write_css(out);
    }
}

impl WriteCss for GridTracksView<'_> {
    fn write_css(&self, out: &mut String) {
        if self.is_subgrid() {
            out.push_str("subgrid");
            return;
        }
        for (i, comp) in self.iter().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            match comp {
                GridTrackView::Single(s) => s.write_css(out),
                GridTrackView::Repeat(r) => {
                    out.push_str("repeat(");
                    write_repeat_count(r.count(), out);
                    out.push(',');
                    for (j, s) in r.iter().enumerate() {
                        if j > 0 {
                            out.push(' ');
                        }
                        s.write_css(out);
                    }
                    out.push(')');
                }
            }
        }
    }
}

impl WriteCss for GridLine {
    fn write_css(&self, out: &mut String) {
        match *self {
            Self::Auto => out.push_str("auto"),
            Self::Line(n) => write_i64(out, i64::from(n)),
            Self::Span(n) => {
                out.push_str("span ");
                write_u64(out, u64::from(n.max(1)));
            }
        }
    }
}

impl WriteCss for GridTrackPlacement {
    fn write_css(&self, out: &mut String) {
        match (self.start, self.end) {
            (GridLine::Auto, GridLine::Auto) => out.push_str("auto"),
            (start, GridLine::Auto) => start.write_css(out),
            (start, end) => {
                start.write_css(out);
                out.push('/');
                end.write_css(out);
            }
        }
    }
}

/// `grid-template-*`, or what CSS starts from without tracks.
pub(crate) fn write_template_tracks_decl(property: &str, store: &NodeStore, id: ResourceId, out: &mut String) {
    write_tracks_decl(property, "none", true, store, id, out);
}

/// `grid-auto-*`, which cannot be a subgrid.
pub(crate) fn write_auto_tracks_decl(property: &str, store: &NodeStore, id: ResourceId, out: &mut String) {
    write_tracks_decl(property, "auto", false, store, id, out);
}

fn write_tracks_decl(
    property: &str,
    initial: &str,
    subgrid: bool,
    store: &NodeStore,
    id: ResourceId,
    out: &mut String,
) {
    out.push_str(property);
    let tracks = (!id.is_none()).then(|| store.resource::<GridTracks>(id)).flatten();
    match tracks.filter(|t| !t.is_empty() && (subgrid || !t.is_subgrid())) {
        Some(tracks) => tracks.write_css(out),
        None => out.push_str(initial),
    }
    out.push(';');
}

/// One line of an item, for a rule that leaves the other to the node and its other rules.
pub(crate) fn write_line_decl(property: &str, line: GridLine, out: &mut String) {
    out.push_str(property);
    line.write_css(out);
    out.push(';');
}

/// `grid-column` / `grid-row` from both lines of an item.
pub(crate) fn write_placement_decl(property: &str, start: GridLine, end: GridLine, out: &mut String) {
    out.push_str(property);
    start.write_css(out);
    if end != GridLine::Auto {
        out.push('/');
        end.write_css(out);
    }
    out.push(';');
}
