//! Split `layout_hash` / `paint_hash` of a compiled paragraph: layout covers everything that
//! changes measurement, paint adds colors, decorations, run flags and the `text-overflow` mark.

use nativeview_abi::{NvParagraphSpan, NvTextRun, TextRunFlags, Xxh64Hasher, xxh64};

pub(super) fn compute_paragraph_hashes(
    span: &NvParagraphSpan,
    text_bytes: &[u8],
    families_slab: &[u8],
    runs: &[NvTextRun],
    var_hash: u64,
    paint_extra: u64,
) -> (u64, u64) {
    let mut lh = Xxh64Hasher::new(0x5041_5241_4C41_5931);
    lh.update_u64(var_hash);
    lh.update(&span.max_lines.to_le_bytes());
    lh.update(&[
        span.white_space,
        span.word_break,
        span.overflow_wrap,
        span.base_direction,
        span.text_wrap,
    ]);
    lh.update_u64(text_bytes.len() as u64);
    lh.update(text_bytes);
    lh.update_u64(runs.len() as u64);
    for r in runs {
        let fam_hash = if r.font_family_len.raw() == 0 {
            0u64
        } else {
            let start = r.font_family_off.as_usize();
            let end = start.saturating_add(r.font_family_len.as_usize());
            families_slab
                .get(start..end)
                .map_or(0, |b| xxh64(b, 0))
        };
        update_run_layout_hash(&mut lh, r, fam_hash);
    }
    let layout_hash = lh.digest();

    let mut ph = Xxh64Hasher::new(0x5041_5241_5041_494E);
    ph.update_u64(layout_hash);
    ph.update_u64(paint_extra);
    ph.update(&[span.text_align, span.flags]);
    for r in runs {
        ph.update(&r.node_id.raw().to_le_bytes());
        ph.update(&r.color.to_le_bytes());
        ph.update(&r.background.to_le_bytes());
        ph.update(&[r.text_decoration, r.text_decoration_style, r.text_decoration_set, r.run_flags.raw()]);
        ph.update_u32(r.text_decoration_color);
        ph.update_u32(r.text_decoration_thickness.to_bits());
        ph.update_u32(r.text_underline_offset.to_bits());
        ph.update(&r.baseline_shift.to_bits().to_le_bytes());
    }
    (layout_hash, ph.digest())
}

/// Folds every measurement-relevant scalar of `r` (its family hashed as `fam_hash`) into `lh`;
/// the font setting payloads are hashed by the caller.
pub(super) fn update_run_layout_hash(lh: &mut Xxh64Hasher, r: &NvTextRun, fam_hash: u64) {
    lh.update(&r.text_len.raw().to_le_bytes());
    lh.update(&r.font_size.to_bits().to_le_bytes());
    lh.update(&r.letter_spacing.to_bits().to_le_bytes());
    lh.update(&r.line_height.to_bits().to_le_bytes());
    lh.update_u64(fam_hash);
    lh.update(&r.font_weight.to_le_bytes());
    lh.update(&[
        r.line_height_unit,
        r.font_style,
        r.run_flags.raw() & (TextRunFlags::NOWRAP.raw() | TextRunFlags::PLACEHOLDER.raw()),
    ]);
    lh.update(&r.font_variations.to_le_bytes());
    lh.update(&r.font_features.to_le_bytes());
}
