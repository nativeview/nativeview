//! Logical-order AAT mark attachments for RTL text.
//!
//! The harfrust version used by cosmic-text 0.19 reverses every horizontal RTL
//! kerx lookup. Format 4 tables with the process-direction flag already reverse
//! that traversal. Their anchors must be read base first, even in an RTL word.

use cosmic_text::skrifa::raw::TableProvider;
use cosmic_text::skrifa::raw::tables::kerx::{Subtable4Actions, SubtableKind};
use cosmic_text::skrifa::{FontRef, GlyphId};
use cosmic_text::{AttrsList, FontSystem, ShapeGlyph};

/// Returns the tracking removed from nonspacing marks so later tab stops can
/// use the same advances as layout.
pub(super) fn attach(fs: &mut FontSystem, attrs: &AttrsList, glyphs: &mut [ShapeGlyph]) -> f32 {
    let mut removed = 0.0;
    for cluster in glyphs.chunk_by_mut(|a, b| {
        a.start == b.start && a.font_id == b.font_id && a.font_weight == b.font_weight
    }) {
        if cluster.len() < 2 {
            continue;
        }
        // cosmic-text adds tracking to every glyph, including zero-advance marks.
        // Compare with the exact spacing used for this cluster, in em units.
        let spacing = attrs
            .get_span(cluster[0].start)
            .letter_spacing_opt
            .map_or(0.0, |s| s.0);
        let mut bases = cluster.iter().filter(|g| g.x_advance > spacing);
        let Some(base) = bases.next() else { continue };
        if bases.next().is_some() {
            continue;
        }
        let Some(face) = fs.db().face(base.font_id) else {
            continue;
        };
        let index = face.index;
        let Some(font) = fs.get_font(base.font_id, base.font_weight) else {
            continue;
        };
        let Ok(reference) = FontRef::from_index(font.data(), index) else {
            continue;
        };
        let Ok(kerx) = reference.kerx() else { continue };
        // Match the horizontal shaping plan. morx takes precedence over GSUB,
        // otherwise a GSUB + GPOS face uses OpenType even if it also has kerx.
        if reference.morx().is_err() && reference.gsub().is_ok() && reference.gpos().is_ok() {
            continue;
        }
        let units = f32::from(font.metrics().units_per_em);
        if units <= 0.0 {
            continue;
        }
        let id = GlyphId::new(u32::from(base.glyph_id));
        let origin = (base.x_offset, base.y_offset);
        // Tracking belongs to the cluster, including when a particular mark
        // needs no positioning action (for instance a cantillation mark).
        for mark in cluster.iter_mut().filter(|g| g.x_advance == spacing) {
            removed += mark.x_advance;
            mark.x_advance = 0.0;
        }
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
    removed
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
