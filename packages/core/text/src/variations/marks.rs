//! Cluster tracking and logical-order AAT mark attachments for RTL text.
//!
//! The harfrust version used by cosmic-text 0.19 reverses every horizontal RTL
//! kerx lookup. Format 4 tables with the process-direction flag already reverse
//! that traversal. Their anchors must be read base first, even in an RTL word.

use cosmic_text::skrifa::raw::TableProvider;
use cosmic_text::skrifa::raw::tables::kerx::{Subtable4Actions, SubtableKind};
use cosmic_text::skrifa::{FontRef, GlyphId};
use cosmic_text::{AttrsList, FontSystem, ShapeGlyph};

/// cosmic-text and our variation shaper add tracking per glyph. Recover the
/// intrinsic advances before positioning marks, then track the cluster once.
pub(super) fn position(
    fs: &mut FontSystem,
    attrs: &AttrsList,
    cluster: &mut [ShapeGlyph],
    rtl: bool,
    paragraph_rtl: bool,
) {
    if cluster.len() < 2 {
        return;
    }
    let spacing = attrs
        .get_span(cluster[0].start)
        .letter_spacing_opt
        .map_or(0.0, |s| s.0);
    if spacing != 0.0 {
        for g in &mut *cluster {
            g.x_advance -= spacing;
        }
    }
    if rtl {
        attach(fs, cluster);
    }
    if spacing != 0.0 {
        extend_cluster(cluster, paragraph_rtl, spacing);
    }
}

/// Keep zero-advance marks at their ink origins when adding tracking or
/// extending a tab to the next stop. Storage order follows the paragraph pen.
fn extend_cluster(cluster: &mut [ShapeGlyph], paragraph_rtl: bool, extra: f32) {
    let advances = |g: &ShapeGlyph| g.x_advance > 0.0;
    let index = if paragraph_rtl {
        cluster.iter().position(advances)
    } else {
        cluster.iter().rposition(advances)
    };
    if let Some(i) = index {
        set_advance(cluster, i, paragraph_rtl, cluster[i].x_advance + extra);
    }
}

/// Adjust only marks attached to this glyph. An advancing follower and
/// its marks move with the pen to the far side of the gap.
pub(super) fn set_advance(cluster: &mut [ShapeGlyph], i: usize, paragraph_rtl: bool, advance: f32) {
    let extra = advance - cluster[i].x_advance;
    cluster[i].x_advance = advance;
    fn shift<'a>(marks: impl Iterator<Item = &'a mut ShapeGlyph>, extra: f32) {
        for mark in marks.take_while(|g| g.x_advance == 0.0) {
            mark.x_offset -= extra;
        }
    }
    if paragraph_rtl {
        shift(cluster[..i].iter_mut().rev(), extra);
    } else {
        shift(cluster[i + 1..].iter_mut(), extra);
    }
}

fn attach(fs: &mut FontSystem, cluster: &mut [ShapeGlyph]) {
    let mut bases = cluster.iter().filter(|g| g.x_advance > 0.0);
    let Some(base) = bases.next() else { return };
    if bases.next().is_some() {
        return;
    }
    if cluster
        .iter()
        .any(|g| g.font_id != base.font_id || g.font_weight != base.font_weight)
    {
        return;
    }
    let Some(face) = fs.db().face(base.font_id) else {
        return;
    };
    let index = face.index;
    let Some(font) = fs.get_font(base.font_id, base.font_weight) else {
        return;
    };
    let Ok(reference) = FontRef::from_index(font.data(), index) else {
        return;
    };
    let Ok(kerx) = reference.kerx() else { return };
    // Match the horizontal shaping plan. morx takes precedence over GSUB,
    // otherwise a GSUB + GPOS face uses OpenType even if it also has kerx.
    if reference.morx().is_err() && reference.gsub().is_ok() && reference.gpos().is_ok() {
        return;
    }
    let units = f32::from(font.metrics().units_per_em);
    if units <= 0.0 {
        return;
    }
    let id = GlyphId::new(u32::from(base.glyph_id));
    let origin = (base.x_offset, base.y_offset);
    for table in kerx.subtables().iter().flatten() {
        if !table.process_direction() || table.is_vertical() || table.is_variable() {
            continue;
        }
        let Ok(SubtableKind::Format4(pos)) = table.kind() else {
            continue;
        };
        let state = &pos.state_table;
        let Ok(start) = state.class(id).and_then(|class| state.entry(0, class)) else {
            continue;
        };
        const SET_MARK: u16 = 0x8000;
        if start.flags & SET_MARK == 0 {
            continue;
        }
        for mark in cluster.iter_mut().filter(|g| g.x_advance == 0.0) {
            let target = GlyphId::new(u32::from(mark.glyph_id));
            let Ok(entry) = state
                .class(target)
                .and_then(|class| state.entry(start.new_state, class))
            else {
                continue;
            };
            let action = entry.payload.get();
            if action != u16::MAX
                && let Some((x, y)) =
                    displacement(&reference, &pos.actions, id, target, usize::from(action))
            {
                mark.x_offset = origin.0 + x / units;
                mark.y_offset = origin.1 + y / units;
            }
        }
    }
}

fn displacement(
    font: &FontRef<'_>,
    actions: &Subtable4Actions<'_>,
    base: GlyphId,
    mark: GlyphId,
    index: usize,
) -> Option<(f32, f32)> {
    let (bx, by, mx, my) = match actions {
        Subtable4Actions::AnchorPoints(points) => {
            let anchors = font.ankr().ok()?;
            let at = |id, i: usize| {
                let slot = usize::from(points.get(i)?.get());
                anchors.anchor_points(id).ok()?.get(slot)
            };
            let b = at(base, index * 2)?;
            let m = at(mark, index * 2 + 1)?;
            (b.x(), b.y(), m.x(), m.y())
        }
        Subtable4Actions::ControlPointCoords(coords) => {
            let at = |i: usize| coords.get(index * 4 + i).map(|p| p.get());
            (at(0)?, at(1)?, at(2)?, at(3)?)
        }
        Subtable4Actions::ControlPoints(_) => return None,
    };
    Some((f32::from(bx) - f32::from(mx), f32::from(by) - f32::from(my)))
}
